use std::path::Path;
use tokio::time::Instant;

use crate::config::{RefreshStatus, SourceFetcher};
use crate::control::protocol::{
    CnIpRefreshTriggerResponse, CnIpv6ObservabilitySnapshot, RefreshTrigger,
};
use crate::control::state::{
    CnIpInflightGuard, CnIpRefreshOutcomeRecord, GatewayControlHandle, execute_cn_ip_sighup_reload,
};
use crate::error::Result;
use crate::network::cnip::{
    CN_IP_CANDIDATE_TIMEOUT, CN_IPV4_SPEC, CnIpRefreshReport, StagedCnIpRefresh,
    matched_cn_ip_source_url, read_cn_ip_file, stage_cn_ip_refresh,
};
use crate::network::cnip_v6::{CN_IPV6_SPEC, matched_cn_ipv6_source_url, read_cn_ipv6_file};
use crate::time::{format_unix_utc, now_unix_secs};

#[derive(Debug, Clone, Default)]
pub struct InitialCnIpv6StatusConfig {
    pub enabled: bool,
    pub disabled_reason: Option<String>,
    pub configured_sources: Vec<String>,
    pub active_source_url: Option<String>,
    pub cidr_count: usize,
    pub updated_at_unix: Option<u64>,
    pub startup_note: Option<String>,
}

impl InitialCnIpv6StatusConfig {
    pub fn disabled(configured_sources: Vec<String>, reason: impl Into<String>) -> Self {
        Self {
            enabled: false,
            disabled_reason: Some(reason.into()),
            configured_sources,
            active_source_url: None,
            cidr_count: 0,
            updated_at_unix: None,
            startup_note: None,
        }
    }

    pub(crate) fn into_snapshot(self) -> CnIpv6ObservabilitySnapshot {
        if self.enabled {
            CnIpv6ObservabilitySnapshot {
                enabled: true,
                cidr_count: self.cidr_count,
                configured_sources: self.configured_sources,
                active_source_url: self.active_source_url,
                last_outcome: None,
                last_reason: self.startup_note,
                last_applied_at: self.updated_at_unix.map(format_unix_utc),
            }
        } else {
            CnIpv6ObservabilitySnapshot {
                enabled: false,
                cidr_count: 0,
                configured_sources: self.configured_sources,
                active_source_url: None,
                last_outcome: None,
                last_reason: self.disabled_reason,
                last_applied_at: None,
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct CnIpv6RefreshOutcomeRecord {
    pub status: RefreshStatus,
    pub reason: String,
    pub cidr_count: usize,
    pub active_source_url: Option<String>,
    pub update_active_source: bool,
}

pub struct DualCnIpRefreshRequest<'a> {
    pub work_dir: &'a Path,
    pub configured_v4_urls: &'a [String],
    pub current_v4_cidrs: &'a [String],
    pub cn_ipv6_enabled: bool,
    pub configured_v6_urls: &'a [String],
    pub current_v6_cidrs: &'a [String],
}

/// Shared dual-stack CN IP refresh orchestrator: stages IPv4 and (when active) IPv6 lists,
/// commits any changes via a single atomic `on_before_commit` (`nft -f -`), and preserves
/// one family's successful update if the other fails while reporting an overall `Failed` status.
pub async fn execute_cn_ip_dual_refresh<F, H>(
    trigger: RefreshTrigger,
    force: bool,
    guard: CnIpInflightGuard,
    req: DualCnIpRefreshRequest<'_>,
    fetcher: &F,
    control_handle: &GatewayControlHandle,
    on_before_commit: H,
) where
    F: SourceFetcher,
    H: FnOnce(Option<&[String]>, Option<&[String]>) -> Result<()>,
{
    let staged_v4 = stage_cn_ip_refresh(
        &CN_IPV4_SPEC,
        req.work_dir,
        req.configured_v4_urls,
        Some(req.current_v4_cidrs),
        force,
        fetcher,
        CN_IP_CANDIDATE_TIMEOUT,
    )
    .await;

    if !req.cn_ipv6_enabled {
        let report = match staged_v4 {
            StagedCnIpRefresh::Done(r) => r,
            StagedCnIpRefresh::Ready(pending) => {
                if let Err(err) = on_before_commit(Some(pending.cidrs()), None) {
                    pending.fail_nft(&err)
                } else {
                    pending.commit(true)
                }
            }
        };
        if report.status.is_success() {
            tracing::info!("{}", report.message);
        } else {
            tracing::warn!("{}", report.message);
        }
        let record = CnIpRefreshOutcomeRecord {
            status: report.status,
            ipv4_status: report.status,
            reason: report.message.clone(),
            cidr_count: report.cidr_count,
            active_source_url: report.active_source_url.clone(),
            update_active_source: report.status.is_success(),
            ipv6: None,
        };
        control_handle.record_cn_ip_outcome(trigger, &record, Instant::now(), now_unix_secs());
        guard.complete(Ok(CnIpRefreshTriggerResponse {
            status: report.status,
            message: report.message,
            updated_nft: report.updated_nft,
            cidr_count: report.cidr_count,
            active_source_url: report.active_source_url,
            ipv6_cidr_count: None,
            ipv6_active_source_url: None,
            ipv6_status: None,
        }));
        return;
    }

    let staged_v6 = stage_cn_ip_refresh(
        &CN_IPV6_SPEC,
        req.work_dir,
        req.configured_v6_urls,
        Some(req.current_v6_cidrs),
        force,
        fetcher,
        CN_IP_CANDIDATE_TIMEOUT,
    )
    .await;

    let (v4_report, v6_report) = commit_dual_staged(staged_v4, staged_v6, on_before_commit);
    let combined_status = combine_dual_status(v4_report.status, v6_report.status);
    let combined_message = format!("IPv4: {}; IPv6: {}", v4_report.message, v6_report.message);
    let updated_nft = v4_report.updated_nft || v6_report.updated_nft;

    if combined_status.is_success() {
        tracing::info!("{combined_message}");
    } else {
        tracing::warn!("{combined_message}");
    }

    let record = CnIpRefreshOutcomeRecord {
        status: combined_status,
        ipv4_status: v4_report.status,
        reason: combined_message.clone(),
        cidr_count: v4_report.cidr_count,
        active_source_url: v4_report.active_source_url.clone(),
        update_active_source: v4_report.status.is_success(),
        ipv6: Some(CnIpv6RefreshOutcomeRecord {
            status: v6_report.status,
            reason: v6_report.message.clone(),
            cidr_count: v6_report.cidr_count,
            active_source_url: v6_report.active_source_url.clone(),
            update_active_source: v6_report.status.is_success(),
        }),
    };
    control_handle.record_cn_ip_outcome(trigger, &record, Instant::now(), now_unix_secs());
    guard.complete(Ok(CnIpRefreshTriggerResponse {
        status: combined_status,
        message: combined_message,
        updated_nft,
        cidr_count: v4_report.cidr_count,
        active_source_url: v4_report.active_source_url,
        ipv6_cidr_count: Some(v6_report.cidr_count),
        ipv6_active_source_url: v6_report.active_source_url,
        ipv6_status: Some(v6_report.status),
    }));
}

fn commit_dual_staged<H>(
    staged_v4: StagedCnIpRefresh,
    staged_v6: StagedCnIpRefresh,
    on_before_commit: H,
) -> (CnIpRefreshReport, CnIpRefreshReport)
where
    H: FnOnce(Option<&[String]>, Option<&[String]>) -> Result<()>,
{
    let next_v4 = match &staged_v4 {
        StagedCnIpRefresh::Ready(p) => Some(p.cidrs()),
        StagedCnIpRefresh::Done(_) => None,
    };
    let next_v6 = match &staged_v6 {
        StagedCnIpRefresh::Ready(p) => Some(p.cidrs()),
        StagedCnIpRefresh::Done(_) => None,
    };

    let nft_err = if next_v4.is_some() || next_v6.is_some() {
        on_before_commit(next_v4, next_v6).err()
    } else {
        None
    };

    let finalize = |staged: StagedCnIpRefresh| match staged {
        StagedCnIpRefresh::Done(r) => r,
        StagedCnIpRefresh::Ready(pending) => match &nft_err {
            Some(err) => pending.fail_nft(err),
            None => pending.commit(true),
        },
    };

    (finalize(staged_v4), finalize(staged_v6))
}

pub fn combine_dual_status(v4: RefreshStatus, v6: RefreshStatus) -> RefreshStatus {
    if v4 == RefreshStatus::Failed || v6 == RefreshStatus::Failed {
        RefreshStatus::Failed
    } else if v4 == RefreshStatus::Applied || v6 == RefreshStatus::Applied {
        RefreshStatus::Applied
    } else if v4 == RefreshStatus::NotModified && v6 == RefreshStatus::NotModified {
        RefreshStatus::NotModified
    } else {
        RefreshStatus::Unchanged
    }
}

/// Reloads `cn_ip.txt` and (when active) `cn_ipv6.txt` from disk on `SIGHUP`,
/// applying both in a single atomic `nft -f -` transaction without network requests or disk writes.
pub fn execute_cn_ip_sighup_dual_reload<H>(
    work_dir: &Path,
    cn_ipv6_enabled: bool,
    current_v4_cidrs: &[String],
    current_v6_cidrs: &[String],
    control_handle: &GatewayControlHandle,
    on_apply: H,
) where
    H: FnOnce(Option<Vec<String>>, Option<Vec<String>>) -> Result<bool>,
{
    if !cn_ipv6_enabled {
        execute_cn_ip_sighup_reload(work_dir, control_handle, |next| on_apply(Some(next), None));
        return;
    }

    let snap = control_handle.snapshot();
    let current_v4_count = snap.cn_ip.cidr_count;
    let current_v6_count = snap.cn_ip.ipv6.cidr_count;

    let (v4_candidate, v4_err) = match read_cn_ip_file(work_dir) {
        Ok(Some(cidrs)) => (Some(cidrs), None),
        Ok(None) => (
            None,
            Some("cn_ip.txt is missing; keeping current @cnip".to_string()),
        ),
        Err(e) => (
            None,
            Some(format!("cn_ip.txt is invalid: {e}; keeping current @cnip")),
        ),
    };
    let (v6_candidate, v6_err) = match read_cn_ipv6_file(work_dir) {
        Ok(Some(cidrs)) => (Some(cidrs), None),
        Ok(None) => (
            None,
            Some("cn_ipv6.txt is missing; keeping current @cnip_ipv6".to_string()),
        ),
        Err(e) => (
            None,
            Some(format!(
                "cn_ipv6.txt is invalid: {e}; keeping current @cnip_ipv6"
            )),
        ),
    };

    let v4_changed = v4_candidate
        .as_ref()
        .is_some_and(|c| c.as_slice() != current_v4_cidrs);
    let v6_changed = v6_candidate
        .as_ref()
        .is_some_and(|c| c.as_slice() != current_v6_cidrs);

    let v4_source = v4_candidate
        .as_deref()
        .and_then(|c| matched_cn_ip_source_url(work_dir, c));
    let v6_source = v6_candidate
        .as_deref()
        .and_then(|c| matched_cn_ipv6_source_url(work_dir, c));

    let v4_next_count = v4_candidate.as_ref().map(Vec::len);
    let v6_next_count = v6_candidate.as_ref().map(Vec::len);

    let apply_res = if v4_candidate.is_some() || v6_candidate.is_some() {
        on_apply(v4_candidate, v6_candidate)
    } else {
        Ok(false)
    };

    let (v4_status, v4_reason, v4_count, v4_upd_src) = match (&v4_err, &apply_res) {
        (Some(err), _) => (RefreshStatus::Failed, err.clone(), current_v4_count, false),
        (None, Err(e)) => (
            RefreshStatus::Failed,
            format!("Failed to apply cn_ip.txt on SIGHUP: {e}"),
            current_v4_count,
            false,
        ),
        (None, Ok(_)) => {
            let n = v4_next_count.unwrap_or(current_v4_count);
            if v4_changed {
                (
                    RefreshStatus::Applied,
                    format!("Reloaded {n} CN CIDRs from cn_ip.txt on SIGHUP"),
                    n,
                    true,
                )
            } else {
                (
                    RefreshStatus::Unchanged,
                    format!("cn_ip.txt unchanged ({n} CIDRs) on SIGHUP"),
                    n,
                    false,
                )
            }
        }
    };

    let (v6_status, v6_reason, v6_count, v6_upd_src) = match (&v6_err, &apply_res) {
        (Some(err), _) => (RefreshStatus::Failed, err.clone(), current_v6_count, false),
        (None, Err(e)) => (
            RefreshStatus::Failed,
            format!("Failed to apply cn_ipv6.txt on SIGHUP: {e}"),
            current_v6_count,
            false,
        ),
        (None, Ok(_)) => {
            let n = v6_next_count.unwrap_or(current_v6_count);
            if v6_changed {
                (
                    RefreshStatus::Applied,
                    format!("Reloaded {n} CN IPv6 CIDRs from cn_ipv6.txt on SIGHUP"),
                    n,
                    true,
                )
            } else {
                (
                    RefreshStatus::Unchanged,
                    format!("cn_ipv6.txt unchanged ({n} CIDRs) on SIGHUP"),
                    n,
                    false,
                )
            }
        }
    };

    let combined_status = combine_dual_status(v4_status, v6_status);
    let combined_reason = format!("IPv4: {v4_reason}; IPv6: {v6_reason}");
    let record = CnIpRefreshOutcomeRecord {
        status: combined_status,
        ipv4_status: v4_status,
        reason: combined_reason,
        cidr_count: v4_count,
        active_source_url: v4_source,
        update_active_source: v4_upd_src,
        ipv6: Some(CnIpv6RefreshOutcomeRecord {
            status: v6_status,
            reason: v6_reason,
            cidr_count: v6_count,
            active_source_url: v6_source,
            update_active_source: v6_upd_src,
        }),
    };
    control_handle.record_cn_ip_outcome(
        RefreshTrigger::Sighup,
        &record,
        Instant::now(),
        now_unix_secs(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{
        ConditionalFetchResult, FetchCondition, HttpValidators, SourceLocator, StartupLoadSource,
    };
    use crate::control::singbox::InitialSingBoxStatusConfig;
    use crate::control::state::{GatewayCommand, InitialCnIpStatusConfig, InitialStatusConfig};
    use crate::error::CantoError;
    use crate::network::cnip::cn_ip_path;
    use crate::network::cnip_v6::cn_ipv6_path;
    use std::collections::HashMap;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[derive(Clone)]
    enum Resp {
        Ok(String),
        Err(String),
    }

    struct MapFetcher {
        map: HashMap<String, Resp>,
    }

    impl SourceFetcher for MapFetcher {
        async fn fetch(&self, url: &str) -> Result<String> {
            match self.map.get(url) {
                Some(Resp::Ok(b)) => Ok(b.clone()),
                Some(Resp::Err(e)) => Err(CantoError::Config(e.clone())),
                None => Err(CantoError::Config(format!("unexpected {url}"))),
            }
        }

        async fn fetch_conditional(
            &self,
            url: &str,
            _condition: &FetchCondition,
        ) -> Result<ConditionalFetchResult> {
            let body = self.fetch(url).await?;
            Ok(ConditionalFetchResult::Modified {
                body,
                validators: HttpValidators::default(),
            })
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "canto_dual_cnip_{name}_{}_{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_handle() -> (
        GatewayControlHandle,
        tokio::sync::mpsc::Receiver<GatewayCommand>,
    ) {
        GatewayControlHandle::new(InitialStatusConfig {
            locator: SourceLocator::File(PathBuf::from("/tmp/source.json")),
            startup_source: StartupLoadSource::File,
            startup_fallback_error: None,
            source_interval: None,
            cn_ip: InitialCnIpStatusConfig {
                enabled: true,
                disabled_reason: None,
                configured_sources: vec!["https://m.example/v4.txt".to_string()],
                active_source_url: None,
                cidr_count: 1,
                updated_at_unix: None,
                downloaded_on_startup: false,
                startup_note: None,
                interval: None,
                ipv6: InitialCnIpv6StatusConfig {
                    enabled: true,
                    disabled_reason: None,
                    configured_sources: vec!["https://m.example/v6.txt".to_string()],
                    active_source_url: None,
                    cidr_count: 1,
                    updated_at_unix: None,
                    startup_note: None,
                },
            },
            sing_box: InitialSingBoxStatusConfig::default(),
        })
    }

    #[tokio::test]
    async fn test_dual_refresh_commits_once_and_preserves_partial_success() {
        let dir = temp_dir("dual");
        let (handle, mut cmd_rx) = make_handle();

        // 1. Both IPv4 and IPv6 updated -> single nft commit callback!
        let v4_url = "https://m.example/v4.txt".to_string();
        let v6_url = "https://m.example/v6.txt".to_string();
        let mut map = HashMap::new();
        map.insert(
            v4_url.clone(),
            Resp::Ok("1.1.8.0/24\n2.2.2.0/24\n".to_string()),
        );
        map.insert(
            v6_url.clone(),
            Resp::Ok("2408:800::/32\n2400:3200::/32\n".to_string()),
        );
        let fetcher = MapFetcher { map };

        let nft_calls = Arc::new(AtomicUsize::new(0));
        let handle_bg = handle.clone();
        let dir_bg = dir.clone();
        let v4_u = v4_url.clone();
        let v6_u = v6_url.clone();
        let nft_calls_bg = Arc::clone(&nft_calls);
        let worker = tokio::spawn(async move {
            if let Some(GatewayCommand::RefreshCnIp { force, guard }) = cmd_rx.recv().await {
                execute_cn_ip_dual_refresh(
                    RefreshTrigger::Manual,
                    force,
                    guard,
                    DualCnIpRefreshRequest {
                        work_dir: &dir_bg,
                        configured_v4_urls: std::slice::from_ref(&v4_u),
                        current_v4_cidrs: &["1.1.8.0/24".to_string()],
                        cn_ipv6_enabled: true,
                        configured_v6_urls: std::slice::from_ref(&v6_u),
                        current_v6_cidrs: &["2408:800::/32".to_string()],
                    },
                    &fetcher,
                    &handle_bg,
                    |next_v4, next_v6| {
                        nft_calls_bg.fetch_add(1, Ordering::SeqCst);
                        assert!(next_v4.is_some());
                        assert!(next_v6.is_some());
                        Ok(())
                    },
                )
                .await;
            }
            cmd_rx
        });
        let resp = handle.refresh_cn_ip(false).await.unwrap();
        let mut cmd_rx = worker.await.unwrap();
        assert_eq!(resp.status, RefreshStatus::Applied, "{resp:?}");
        assert!(resp.updated_nft, "{resp:?}");
        assert_eq!(resp.cidr_count, 2, "{resp:?}");
        assert_eq!(resp.ipv6_cidr_count, Some(2), "{resp:?}");
        assert_eq!(resp.ipv6_status, Some(RefreshStatus::Applied), "{resp:?}");
        assert_eq!(nft_calls.load(Ordering::SeqCst), 1);

        let snap = handle.snapshot();
        assert_eq!(snap.cn_ip.cidr_count, 2);
        assert_eq!(snap.cn_ip.ipv6.cidr_count, 2);
        assert_eq!(snap.cn_ip.ipv6.last_outcome, Some(RefreshStatus::Applied));
        assert!(snap.cn_ip.ipv6.last_applied_at.is_some());

        // 2. Partial failure: IPv4 succeeds, IPv6 fails -> overall Failed, IPv4 committed & persisted, IPv6 old list kept
        let mut map2 = HashMap::new();
        map2.insert(v4_url.clone(), Resp::Ok("9.9.9.0/24\n".to_string()));
        map2.insert(v6_url.clone(), Resp::Err("upstream 503".to_string()));
        let fetcher2 = MapFetcher { map: map2 };
        let applied_v4 = Arc::new(Mutex::new(None::<Vec<String>>));
        let applied_v6 = Arc::new(Mutex::new(None::<Vec<String>>));
        let handle_bg = handle.clone();
        let dir_bg = dir.clone();
        let applied_v4_bg = Arc::clone(&applied_v4);
        let applied_v6_bg = Arc::clone(&applied_v6);
        let worker2 = tokio::spawn(async move {
            if let Some(GatewayCommand::RefreshCnIp { force, guard }) = cmd_rx.recv().await {
                execute_cn_ip_dual_refresh(
                    RefreshTrigger::Manual,
                    force,
                    guard,
                    DualCnIpRefreshRequest {
                        work_dir: &dir_bg,
                        configured_v4_urls: std::slice::from_ref(&v4_url),
                        current_v4_cidrs: &["1.1.8.0/24".to_string(), "2.2.2.0/24".to_string()],
                        cn_ipv6_enabled: true,
                        configured_v6_urls: std::slice::from_ref(&v6_url),
                        current_v6_cidrs: &[
                            "2400:3200::/32".to_string(),
                            "2408:800::/32".to_string(),
                        ],
                    },
                    &fetcher2,
                    &handle_bg,
                    |next_v4, next_v6| {
                        *applied_v4_bg.lock().unwrap() = next_v4.map(|s| s.to_vec());
                        *applied_v6_bg.lock().unwrap() = next_v6.map(|s| s.to_vec());
                        Ok(())
                    },
                )
                .await;
            }
        });
        let resp2 = handle.refresh_cn_ip(false).await.unwrap();
        worker2.await.unwrap();
        assert_eq!(resp2.status, RefreshStatus::Failed, "{resp2:?}");
        assert!(resp2.updated_nft, "{resp2:?}");
        assert_eq!(resp2.cidr_count, 1, "{resp2:?}");
        assert_eq!(resp2.ipv6_cidr_count, Some(2), "{resp2:?}");
        assert_eq!(resp2.ipv6_status, Some(RefreshStatus::Failed), "{resp2:?}");
        assert_eq!(
            *applied_v4.lock().unwrap(),
            Some(vec!["9.9.9.0/24".to_string()])
        );
        assert_eq!(*applied_v6.lock().unwrap(), None);
        assert_eq!(read_cn_ip_file(&dir).unwrap().unwrap(), vec!["9.9.9.0/24"]);
        assert_eq!(
            read_cn_ipv6_file(&dir).unwrap().unwrap(),
            vec!["2400:3200::/32", "2408:800::/32"]
        );

        let snap2 = handle.snapshot();
        assert_eq!(snap2.cn_ip.last_outcome, Some(RefreshStatus::Failed));
        assert_eq!(snap2.cn_ip.cidr_count, 1);
        assert_eq!(snap2.cn_ip.ipv6.last_outcome, Some(RefreshStatus::Failed));
        assert_eq!(snap2.cn_ip.ipv6.cidr_count, 2);

        // 3. SIGHUP dual reload: valid cn_ipv6.txt applied even if cn_ip.txt is invalid
        fs::write(cn_ip_path(&dir), "0.0.0.0/0\n").unwrap();
        fs::write(cn_ipv6_path(&dir), "240e::/20\n").unwrap();
        let mut hup_v4 = None;
        let mut hup_v6 = None;
        execute_cn_ip_sighup_dual_reload(
            &dir,
            true,
            &["9.9.9.0/24".to_string()],
            &["2400:3200::/32".to_string(), "2408:800::/32".to_string()],
            &handle,
            |v4, v6| {
                hup_v4 = v4;
                hup_v6 = v6;
                Ok(true)
            },
        );
        assert!(hup_v4.is_none());
        assert_eq!(hup_v6, Some(vec!["240e::/20".to_string()]));
        let snap3 = handle.snapshot();
        assert_eq!(snap3.cn_ip.last_outcome, Some(RefreshStatus::Failed));
        assert_eq!(snap3.cn_ip.ipv6.last_outcome, Some(RefreshStatus::Applied));
        assert_eq!(snap3.cn_ip.ipv6.cidr_count, 1);

        fs::remove_dir_all(&dir).ok();
    }
}
