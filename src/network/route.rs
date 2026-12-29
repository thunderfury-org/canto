#[cfg(target_os = "linux")]
use tracing::info;

#[cfg(target_os = "linux")]
use crate::error::CantoError;
use crate::error::Result;

pub const ROUTING_TABLE_ID: u32 = 167;
#[cfg(target_os = "linux")]
const MAX_RULE_DELETE_ATTEMPTS: usize = 16;

#[cfg(target_os = "linux")]
fn run_ip_command(args: &[&str]) -> Result<()> {
    let out = std::process::Command::new("ip")
        .args(args)
        .output()
        .map_err(|e| {
            CantoError::Network(format!("Failed to execute 'ip {}': {e}", args.join(" ")))
        })?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(CantoError::CommandFailed {
            command: format!("ip {}", args.join(" ")),
            code: out.status.code().unwrap_or(-1),
            stderr: stderr.to_string(),
        });
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn delete_ip_rules(args: &[&str]) {
    for _ in 0..MAX_RULE_DELETE_ATTEMPTS {
        let out = std::process::Command::new("ip").args(args).output();
        match out {
            Ok(output) if output.status.success() => continue,
            _ => break,
        }
    }
}

pub(crate) fn setup_policy_routing(fwmark: u32, priority: u32) -> Result<()> {
    let mark_hex = format!("{fwmark:#x}");
    let suppress_pref = priority.saturating_sub(1).to_string();
    let pref = priority.to_string();
    let table = ROUTING_TABLE_ID.to_string();

    #[cfg(target_os = "linux")]
    {
        info!(
            "Configuring policy routing: fwmark {mark_hex} pref {suppress_pref} main suppress_prefixlength 0, pref {pref} -> table {table}"
        );
        // Remove any prior rules for this specific fwmark without flushing table 167,
        // so live traffic on an old fwmark keeps routing during atomic reconfigure.
        remove_policy_rules(fwmark);

        run_ip_command(&[
            "rule",
            "add",
            "fwmark",
            &mark_hex,
            "pref",
            &suppress_pref,
            "lookup",
            "main",
            "suppress_prefixlength",
            "0",
        ])?;

        if let Err(e) = run_ip_command(&[
            "rule", "add", "fwmark", &mark_hex, "pref", &pref, "table", &table,
        ]) {
            remove_policy_rules(fwmark);
            return Err(e);
        }

        if let Err(e) = run_ip_command(&[
            "route", "replace", "local", "default", "dev", "lo", "table", &table,
        ]) {
            remove_policy_rules(fwmark);
            return Err(e);
        }

        info!("Policy routing configured successfully");
        Ok(())
    }

    #[cfg(not(target_os = "linux"))]
    {
        tracing::debug!(
            "Skipping policy routing configuration (mark {mark_hex}, suppress_pref {suppress_pref}, pref {pref}, table {table}) on non-Linux OS"
        );
        Ok(())
    }
}

/// Removes only the `ip rule` entries matching `fwmark`, leaving `table 167` intact.
/// Used during online `fwmark` transitions and rollbacks so active traffic is not blackholed.
pub(crate) fn remove_policy_rules(fwmark: u32) {
    let mark_hex = format!("{fwmark:#x}");
    let table = ROUTING_TABLE_ID.to_string();

    #[cfg(target_os = "linux")]
    {
        tracing::debug!("Removing policy routing rules for fwmark {mark_hex}");
        delete_ip_rules(&[
            "rule",
            "del",
            "fwmark",
            &mark_hex,
            "lookup",
            "main",
            "suppress_prefixlength",
            "0",
        ]);
        delete_ip_rules(&["rule", "del", "fwmark", &mark_hex, "table", &table]);
    }

    #[cfg(not(target_os = "linux"))]
    {
        tracing::debug!(
            "Skipping policy rule removal (mark {mark_hex}, table {table}) on non-Linux OS"
        );
    }
}

pub(crate) fn teardown_policy_routing(fwmark: u32) -> Result<()> {
    let table = ROUTING_TABLE_ID.to_string();

    #[cfg(target_os = "linux")]
    {
        tracing::debug!("Removing policy routing rules and flushing table {table}");

        let _ = std::process::Command::new("ip")
            .args(["route", "flush", "table", &table])
            .output();

        remove_policy_rules(fwmark);

        Ok(())
    }

    #[cfg(not(target_os = "linux"))]
    {
        tracing::debug!(
            "Skipping policy routing teardown (mark {fwmark:#x}, table {table}) on non-Linux OS"
        );
        Ok(())
    }
}
