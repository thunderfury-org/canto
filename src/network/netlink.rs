use std::time::Duration;
use tokio::time::Instant;

/// Trailing debounce delay applied to bursty Linux Netlink events (e.g., PPPoE reconnects).
pub const NETLINK_DEBOUNCE_DELAY: Duration = Duration::from_secs(2);

/// Maximum wait time from the first pending Netlink event before forcing reconciliation.
pub const NETLINK_MAX_WAIT: Duration = Duration::from_secs(10);

/// Cooldown window after a self-generated policy-route repair or network reconfigure
/// to suppress self-triggered Netlink events and avoid feedback loops.
pub const NETLINK_SUPPRESS_COOLDOWN: Duration = Duration::from_secs(2);

/// Pure trailing-debounce + max-wait coalescer with self-event suppression.
#[derive(Debug, Clone)]
pub struct NetlinkDebouncer {
    debounce_delay: Duration,
    max_wait: Duration,
    suppress_cooldown: Duration,
    first_pending_at: Option<Instant>,
    last_event_at: Option<Instant>,
    suppressed_until: Option<Instant>,
}

impl Default for NetlinkDebouncer {
    fn default() -> Self {
        Self::new(
            NETLINK_DEBOUNCE_DELAY,
            NETLINK_MAX_WAIT,
            NETLINK_SUPPRESS_COOLDOWN,
        )
    }
}

impl NetlinkDebouncer {
    pub fn new(debounce_delay: Duration, max_wait: Duration, suppress_cooldown: Duration) -> Self {
        Self {
            debounce_delay,
            max_wait,
            suppress_cooldown,
            first_pending_at: None,
            last_event_at: None,
            suppressed_until: None,
        }
    }

    pub fn is_suppressed(&self, now: Instant) -> bool {
        self.suppressed_until.is_some_and(|until| now < until)
    }

    /// Records an incoming Netlink event unless currently inside a suppression window.
    pub fn on_event(&mut self, now: Instant) {
        if self.is_suppressed(now) {
            return;
        }
        if self.first_pending_at.is_none() {
            self.first_pending_at = Some(now);
        }
        self.last_event_at = Some(now);
    }

    /// Returns the next reconciliation deadline (`min(last_event + debounce, first_pending + max_wait)`).
    pub fn next_deadline(&self) -> Option<Instant> {
        let first = self.first_pending_at?;
        let last = self.last_event_at?;
        let trailing = last + self.debounce_delay;
        let cap = first + self.max_wait;
        Some(trailing.min(cap))
    }

    /// Consumes the pending burst if its deadline has elapsed.
    pub fn take_if_due(&mut self, now: Instant) -> bool {
        if self.is_suppressed(now) {
            return false;
        }
        let Some(deadline) = self.next_deadline() else {
            return false;
        };
        if now >= deadline {
            self.first_pending_at = None;
            self.last_event_at = None;
            true
        } else {
            false
        }
    }

    /// Clears pending events and ignores incoming Netlink events until `now + suppress_cooldown`.
    pub fn suppress_from(&mut self, now: Instant) {
        self.suppress_until(now + self.suppress_cooldown);
    }

    /// Clears pending events and ignores incoming Netlink events until `until`.
    fn suppress_until(&mut self, until: Instant) {
        self.first_pending_at = None;
        self.last_event_at = None;
        self.suppressed_until = Some(
            self.suppressed_until
                .map_or(until, |existing| existing.max(until)),
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetlinkRecvError {
    /// Kernel socket receive buffer overflowed (`ENOBUFS`); caller should reconcile.
    Overflow,
    /// Fatal or unexpected socket error.
    Fatal,
}

#[cfg(target_os = "linux")]
mod linux {
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use tokio::io::unix::AsyncFd;

    use super::NetlinkRecvError;
    use crate::error::{CantoError, Result};

    /// Bitmask for Linux `RTNLGRP_IPV6_RULE` (group 19 -> `1 << (19 - 1) = 0x40000`),
    /// which `libc` does not expose as a `RTMGRP_IPV6_RULE` constant.
    const RTMGRP_IPV6_RULE: u32 = 1 << (19 - 1);

    const SUBSCRIBE_GROUPS: u32 = (libc::RTMGRP_IPV4_IFADDR
        | libc::RTMGRP_IPV6_IFADDR
        | libc::RTMGRP_IPV4_ROUTE
        | libc::RTMGRP_IPV6_ROUTE
        | libc::RTMGRP_IPV4_RULE) as u32
        | RTMGRP_IPV6_RULE;

    /// Lightweight async Linux `AF_NETLINK` (`NETLINK_ROUTE`) multicast listener.
    pub struct NetlinkWatcher {
        fd: AsyncFd<OwnedFd>,
    }

    impl NetlinkWatcher {
        pub fn bind() -> Result<Self> {
            // SAFETY: Standard POSIX/Linux socket() syscall with validated constants.
            let raw_fd = unsafe {
                libc::socket(
                    libc::AF_NETLINK,
                    libc::SOCK_RAW | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
                    libc::NETLINK_ROUTE,
                )
            };
            if raw_fd < 0 {
                let err = io::Error::last_os_error();
                return Err(CantoError::Network(format!(
                    "Failed to open AF_NETLINK socket: {err}"
                )));
            }
            // SAFETY: `raw_fd` is newly created and exclusively owned here.
            let owned = unsafe { OwnedFd::from_raw_fd(raw_fd) };

            // SAFETY: `sockaddr_nl` is a POD C struct; zero-initialization is valid.
            let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
            addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
            addr.nl_pid = 0;
            addr.nl_groups = SUBSCRIBE_GROUPS;

            // SAFETY: Valid fd and properly initialized sockaddr_nl with exact size.
            let bind_rc = unsafe {
                libc::bind(
                    owned.as_raw_fd(),
                    (&addr as *const libc::sockaddr_nl).cast::<libc::sockaddr>(),
                    std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
                )
            };
            if bind_rc < 0 {
                let err = io::Error::last_os_error();
                return Err(CantoError::Network(format!(
                    "Failed to bind AF_NETLINK socket: {err}"
                )));
            }

            // SAFETY: `owned` is a freshly created, exclusively owned non-blocking
            // AF_NETLINK socket fd that will remain valid for the lifetime of `AsyncFd`.
            let fd = unsafe { AsyncFd::register(owned) }.map_err(|e| {
                CantoError::Network(format!("Failed to register AF_NETLINK fd with Tokio: {e}"))
            })?;
            Ok(Self { fd })
        }

        /// Waits until at least one Netlink route/address/rule event arrives (or `ENOBUFS`).
        pub async fn recv_event(&self) -> std::result::Result<(), NetlinkRecvError> {
            let mut buf = [0u8; 8192];
            loop {
                let mut guard = self
                    .fd
                    .readable()
                    .await
                    .map_err(|_| NetlinkRecvError::Fatal)?;
                match guard.try_io(|inner| recv_nonblocking(inner.get_ref().as_raw_fd(), &mut buf))
                {
                    Ok(Ok(_)) => return Ok(()),
                    Ok(Err(err)) if err.raw_os_error() == Some(libc::ENOBUFS) => {
                        return Err(NetlinkRecvError::Overflow);
                    }
                    Ok(Err(err)) if err.kind() == io::ErrorKind::Interrupted => continue,
                    Ok(Err(err)) => {
                        tracing::warn!("Netlink socket recv failed: {err}");
                        return Err(NetlinkRecvError::Fatal);
                    }
                    Err(_would_block) => continue,
                }
            }
        }

        /// Drains any currently buffered Netlink messages without blocking.
        pub fn drain_pending(&self) {
            let mut buf = [0u8; 8192];
            let raw_fd = self.fd.get_ref().as_raw_fd();
            for _ in 0..128 {
                match recv_nonblocking(raw_fd, &mut buf) {
                    Ok(_) => continue,
                    Err(err) if err.raw_os_error() == Some(libc::ENOBUFS) => continue,
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
        }
    }

    fn recv_nonblocking(raw_fd: libc::c_int, buf: &mut [u8]) -> io::Result<usize> {
        // SAFETY: Valid non-blocking fd and writable buffer of exact length.
        let n = unsafe {
            libc::recv(
                raw_fd,
                buf.as_mut_ptr().cast::<libc::c_void>(),
                buf.len(),
                libc::MSG_DONTWAIT,
            )
        };
        if n < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(n as usize)
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod stub {
    use super::NetlinkRecvError;
    use crate::error::{CantoError, Result};

    pub struct NetlinkWatcher;

    impl NetlinkWatcher {
        pub fn bind() -> Result<Self> {
            Err(CantoError::Network(
                "Linux Netlink watcher is only available on Linux".to_string(),
            ))
        }

        pub async fn recv_event(&self) -> std::result::Result<(), NetlinkRecvError> {
            std::future::pending().await
        }

        pub fn drain_pending(&self) {}
    }
}

#[cfg(target_os = "linux")]
pub use linux::NetlinkWatcher;
#[cfg(not(target_os = "linux"))]
pub use stub::NetlinkWatcher;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_debouncer_trailing_debounce_and_max_wait_cap() {
        let t0 = Instant::now();
        let mut debouncer = NetlinkDebouncer::new(
            Duration::from_secs(2),
            Duration::from_secs(10),
            Duration::from_secs(2),
        );
        assert!(debouncer.next_deadline().is_none());

        debouncer.on_event(t0);
        assert_eq!(debouncer.next_deadline(), Some(t0 + Duration::from_secs(2)));
        assert!(!debouncer.take_if_due(t0 + Duration::from_millis(1999)));

        // Event at t+1s pushes trailing deadline to t+3s.
        debouncer.on_event(t0 + Duration::from_secs(1));
        assert_eq!(debouncer.next_deadline(), Some(t0 + Duration::from_secs(3)));

        // Bursting every 1s still fires at max_wait = t+10s.
        for sec in 2..=10 {
            debouncer.on_event(t0 + Duration::from_secs(sec));
        }
        assert_eq!(
            debouncer.next_deadline(),
            Some(t0 + Duration::from_secs(10))
        );
        assert!(!debouncer.take_if_due(t0 + Duration::from_secs(9)));
        assert!(debouncer.take_if_due(t0 + Duration::from_secs(10)));
        assert!(debouncer.next_deadline().is_none());
    }

    #[test]
    fn test_debouncer_suppression_clears_pending_and_ignores_self_events() {
        let t0 = Instant::now();
        let mut debouncer = NetlinkDebouncer::new(
            Duration::from_secs(2),
            Duration::from_secs(10),
            Duration::from_secs(2),
        );

        debouncer.on_event(t0);
        assert!(debouncer.next_deadline().is_some());

        debouncer.suppress_from(t0 + Duration::from_millis(500));
        assert!(debouncer.next_deadline().is_none());
        assert!(debouncer.is_suppressed(t0 + Duration::from_secs(2)));

        // Self-generated event during cooldown is ignored.
        debouncer.on_event(t0 + Duration::from_secs(1));
        assert!(debouncer.next_deadline().is_none());

        // Event after cooldown starts a fresh cycle.
        let after = t0 + Duration::from_millis(2600);
        assert!(!debouncer.is_suppressed(after));
        debouncer.on_event(after);
        assert_eq!(
            debouncer.next_deadline(),
            Some(after + Duration::from_secs(2))
        );
    }
}
