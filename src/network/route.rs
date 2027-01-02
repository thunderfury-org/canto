#[cfg(target_os = "linux")]
use tracing::info;

#[cfg(target_os = "linux")]
use crate::error::CantoError;
use crate::error::Result;

pub const ROUTING_TABLE_ID: u32 = 167;
#[cfg(target_os = "linux")]
const MAX_RULE_DELETE_ATTEMPTS: usize = 16;

#[cfg(target_os = "linux")]
fn run_ip_command_output(args: &[&str]) -> Result<String> {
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
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(target_os = "linux")]
fn run_ip_command(args: &[&str]) -> Result<()> {
    let _ = run_ip_command_output(args)?;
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

#[cfg(target_os = "linux")]
fn setup_family_policy_routing(family: &str, fwmark: u32, priority: u32) -> Result<()> {
    let mark_hex = format!("{fwmark:#x}");
    let suppress_pref = priority.saturating_sub(1).to_string();
    let pref = priority.to_string();
    let table = ROUTING_TABLE_ID.to_string();

    // Remove any prior rules for this family + fwmark without flushing table 167,
    // so live traffic on an old fwmark keeps routing during atomic reconfigure.
    remove_family_policy_rules(family, fwmark);

    run_ip_command(&[
        family,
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
        family, "rule", "add", "fwmark", &mark_hex, "pref", &pref, "table", &table,
    ]) {
        remove_family_policy_rules(family, fwmark);
        return Err(e);
    }

    if let Err(e) = run_ip_command(&[
        family, "route", "replace", "local", "default", "dev", "lo", "table", &table,
    ]) {
        remove_family_policy_rules(family, fwmark);
        return Err(e);
    }

    Ok(())
}

/// Installs only the IPv6 `table 167` policy rules and loopback route for `fwmark`.
/// On error, rolls back only IPv6 rules so live IPv4 policy routing stays intact.
pub(crate) fn setup_ipv6_policy_routing(fwmark: u32, priority: u32) -> Result<()> {
    let mark_hex = format!("{fwmark:#x}");
    let suppress_pref = priority.saturating_sub(1).to_string();
    let pref = priority.to_string();
    let table = ROUTING_TABLE_ID.to_string();

    #[cfg(target_os = "linux")]
    {
        info!(
            "Configuring IPv6 policy routing: fwmark {mark_hex} pref {suppress_pref} main suppress_prefixlength 0, pref {pref} -> table {table}"
        );
        setup_family_policy_routing("-6", fwmark, priority)?;
        info!("IPv6 policy routing configured successfully");
        Ok(())
    }

    #[cfg(not(target_os = "linux"))]
    {
        tracing::debug!(
            "Skipping IPv6 policy routing configuration (mark {mark_hex}, suppress_pref {suppress_pref}, pref {pref}, table {table}) on non-Linux OS"
        );
        Ok(())
    }
}

pub(crate) fn setup_policy_routing(fwmark: u32, priority: u32, ipv6_tproxy: bool) -> Result<()> {
    let mark_hex = format!("{fwmark:#x}");
    let suppress_pref = priority.saturating_sub(1).to_string();
    let pref = priority.to_string();
    let table = ROUTING_TABLE_ID.to_string();

    #[cfg(target_os = "linux")]
    {
        info!(
            "Configuring policy routing (ipv6_tproxy={ipv6_tproxy}): fwmark {mark_hex} pref {suppress_pref} main suppress_prefixlength 0, pref {pref} -> table {table}"
        );
        setup_family_policy_routing("-4", fwmark, priority)?;

        if ipv6_tproxy && let Err(e) = setup_family_policy_routing("-6", fwmark, priority) {
            remove_family_policy_rules("-4", fwmark);
            return Err(e);
        }

        info!("Policy routing configured successfully");
        Ok(())
    }

    #[cfg(not(target_os = "linux"))]
    {
        tracing::debug!(
            "Skipping policy routing configuration (mark {mark_hex}, suppress_pref {suppress_pref}, pref {pref}, table {table}, ipv6_tproxy={ipv6_tproxy}) on non-Linux OS"
        );
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn remove_family_policy_rules(family: &str, fwmark: u32) {
    let mark_hex = format!("{fwmark:#x}");
    let table = ROUTING_TABLE_ID.to_string();
    delete_ip_rules(&[
        family,
        "rule",
        "del",
        "fwmark",
        &mark_hex,
        "lookup",
        "main",
        "suppress_prefixlength",
        "0",
    ]);
    delete_ip_rules(&[family, "rule", "del", "fwmark", &mark_hex, "table", &table]);
}

pub(crate) fn remove_ipv6_policy_rules(fwmark: u32) {
    let mark_hex = format!("{fwmark:#x}");

    #[cfg(target_os = "linux")]
    {
        tracing::debug!("Removing IPv6 policy routing rules for fwmark {mark_hex}");
        remove_family_policy_rules("-6", fwmark);
    }

    #[cfg(not(target_os = "linux"))]
    {
        tracing::debug!(
            "Skipping IPv6 policy rule removal (mark {mark_hex}, table {ROUTING_TABLE_ID}) on non-Linux OS"
        );
    }
}

/// Removes IPv6 `table 167` route and rules for `fwmark` (used when leaving `ipv6 = tproxy`).
pub(crate) fn teardown_ipv6_policy_routing(fwmark: u32) {
    let table = ROUTING_TABLE_ID.to_string();

    #[cfg(target_os = "linux")]
    {
        tracing::debug!("Removing IPv6 policy routing rules and flushing IPv6 table {table}");
        let _ = std::process::Command::new("ip")
            .args(["-6", "route", "flush", "table", &table])
            .output();
        remove_ipv6_policy_rules(fwmark);
    }

    #[cfg(not(target_os = "linux"))]
    {
        tracing::debug!(
            "Skipping IPv6 policy routing teardown (mark {fwmark:#x}, table {table}) on non-Linux OS"
        );
    }
}

/// Removes IPv4 and IPv6 `ip rule` entries matching `fwmark`, leaving `table 167` intact.
/// Used during online `fwmark` transitions and rollbacks so active traffic is not blackholed.
pub(crate) fn remove_policy_rules(fwmark: u32) {
    #[cfg(target_os = "linux")]
    {
        tracing::debug!("Removing policy routing rules for fwmark {fwmark:#x}");
        remove_family_policy_rules("-4", fwmark);
        remove_family_policy_rules("-6", fwmark);
    }

    #[cfg(not(target_os = "linux"))]
    {
        tracing::debug!(
            "Skipping policy rule removal (mark {fwmark:#x}, table {ROUTING_TABLE_ID}) on non-Linux OS"
        );
    }
}

pub(crate) fn teardown_policy_routing(fwmark: u32) -> Result<()> {
    let table = ROUTING_TABLE_ID.to_string();

    #[cfg(target_os = "linux")]
    {
        tracing::debug!("Removing IPv4/IPv6 policy routing rules and flushing table {table}");

        let _ = std::process::Command::new("ip")
            .args(["-4", "route", "flush", "table", &table])
            .output();
        let _ = std::process::Command::new("ip")
            .args(["-6", "route", "flush", "table", &table])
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

/// Parses an `ip rule show` fwmark token (hex, decimal, or `value/mask`).
/// Returns `Some((value, mask))` when valid.
pub fn parse_fwmark_token(token: &str) -> Option<(u32, Option<u32>)> {
    let parse_num = |s: &str| -> Option<u32> {
        let trimmed = s.trim();
        if let Some(hex) = trimmed
            .strip_prefix("0x")
            .or_else(|| trimmed.strip_prefix("0X"))
        {
            u32::from_str_radix(hex, 16).ok()
        } else {
            trimmed.parse::<u32>().ok()
        }
    };
    if let Some((val_str, mask_str)) = token.split_once('/') {
        Some((parse_num(val_str)?, Some(parse_num(mask_str)?)))
    } else {
        Some((parse_num(token)?, None))
    }
}

fn rule_line_matches_fwmark(tokens: &[&str], expected_fwmark: u32) -> bool {
    let Some(pos) = tokens.windows(2).position(|pair| pair[0] == "fwmark") else {
        return false;
    };
    if pos > 0 && tokens[pos - 1] == "not" {
        return false;
    }
    let Some((val, mask)) = parse_fwmark_token(tokens[pos + 1]) else {
        return false;
    };
    match mask {
        None | Some(u32::MAX) => val == expected_fwmark,
        Some(_) => false,
    }
}

fn rule_line_priority(tokens: &[&str]) -> Option<u32> {
    let first = tokens.first()?;
    first.strip_suffix(':')?.parse::<u32>().ok()
}

fn rule_line_lookup_target<'a>(tokens: &'a [&'a str]) -> Option<&'a str> {
    tokens
        .windows(2)
        .find(|pair| pair[0] == "lookup" || pair[0] == "table")
        .map(|pair| pair[1])
}

/// Checks whether `ip -4 rule show` contains both required canto policy rules:
/// 1. `pref (priority - 1)` `fwmark <mark>` `lookup main suppress_prefixlength 0`
/// 2. `pref priority` `fwmark <mark>` `lookup 167`
pub fn policy_rules_intact(rule_show_output: &str, fwmark: u32, priority: u32) -> bool {
    let suppress_pref = priority.saturating_sub(1);
    let table_str = ROUTING_TABLE_ID.to_string();
    let mut has_suppress = false;
    let mut has_table = false;

    for line in rule_show_output.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let Some(pref) = rule_line_priority(&tokens) else {
            continue;
        };
        if !rule_line_matches_fwmark(&tokens, fwmark) {
            continue;
        }
        let target = rule_line_lookup_target(&tokens);
        if pref == suppress_pref
            && target == Some("main")
            && tokens
                .windows(2)
                .any(|pair| pair[0] == "suppress_prefixlength" && pair[1] == "0")
        {
            has_suppress = true;
        }
        if pref == priority && target == Some(table_str.as_str()) {
            has_table = true;
        }
    }

    has_suppress && has_table
}

fn policy_route_table_intact_for_default(route_show_output: &str, default_cidr: &str) -> bool {
    route_show_output.lines().any(|line| {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        tokens.len() >= 4
            && tokens[0] == "local"
            && (tokens[1] == "default" || tokens[1] == default_cidr)
            && tokens
                .windows(2)
                .any(|pair| pair[0] == "dev" && pair[1] == "lo")
    })
}

/// Checks whether `ip -4 route show table 167` contains `local default dev lo`
/// or `local 0.0.0.0/0 dev lo`.
pub fn policy_route_table_intact(route_show_output: &str) -> bool {
    policy_route_table_intact_for_default(route_show_output, "0.0.0.0/0")
}

/// Checks whether `ip -6 route show table 167` contains `local default dev lo`
/// or `local ::/0 dev lo`.
pub fn policy_route_table_ipv6_intact(route_show_output: &str) -> bool {
    policy_route_table_intact_for_default(route_show_output, "::/0")
}

/// Read-only check verifying `table 167` policy rules and local loopback route
/// for IPv4, and additionally for IPv6 when `ipv6_tproxy` is `true`.
pub fn check_policy_routing(fwmark: u32, priority: u32, ipv6_tproxy: bool) -> Result<bool> {
    #[cfg(target_os = "linux")]
    {
        let rules_stdout = run_ip_command_output(&["-4", "rule", "show"])?;
        if !policy_rules_intact(&rules_stdout, fwmark, priority) {
            return Ok(false);
        }

        let table_str = ROUTING_TABLE_ID.to_string();
        let route_stdout = run_ip_command_output(&["-4", "route", "show", "table", &table_str])?;
        if !policy_route_table_intact(&route_stdout) {
            return Ok(false);
        }

        if ipv6_tproxy {
            let v6_rules_stdout = run_ip_command_output(&["-6", "rule", "show"])?;
            if !policy_rules_intact(&v6_rules_stdout, fwmark, priority) {
                return Ok(false);
            }
            let v6_route_stdout =
                run_ip_command_output(&["-6", "route", "show", "table", &table_str])?;
            if !policy_route_table_ipv6_intact(&v6_route_stdout) {
                return Ok(false);
            }
        }

        Ok(true)
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = (fwmark, priority, ipv6_tproxy);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_fwmark_token_hex_decimal_and_masked() {
        assert_eq!(parse_fwmark_token("0x67891"), Some((0x67891, None)));
        assert_eq!(parse_fwmark_token("0X67891"), Some((0x67891, None)));
        assert_eq!(parse_fwmark_token("424081"), Some((424081, None)));
        assert_eq!(
            parse_fwmark_token("0x67891/0xffffffff"),
            Some((0x67891, Some(u32::MAX)))
        );
        assert_eq!(
            parse_fwmark_token("0x67891/0xff0000"),
            Some((0x67891, Some(0xff0000)))
        );
        assert_eq!(parse_fwmark_token("invalid"), None);
    }

    #[test]
    fn test_policy_rules_intact_across_formats_and_drift() {
        let hex_rules = "\
0:\tfrom all lookup local
999:\tfrom all fwmark 0x67891 lookup main suppress_prefixlength 0
1000:\tfrom all fwmark 0x67891 lookup 167
32766:\tfrom all lookup main
";
        assert!(policy_rules_intact(hex_rules, 0x67891, 1000));

        let dec_masked_rules = "\
999:\tfrom all fwmark 424081 lookup main suppress_prefixlength 0
1000:\tfrom all fwmark 0x67891/0xffffffff table 167
";
        assert!(policy_rules_intact(dec_masked_rules, 0x67891, 1000));

        let missing_suppress = "\
1000:\tfrom all fwmark 0x67891 lookup 167
";
        assert!(!policy_rules_intact(missing_suppress, 0x67891, 1000));

        let missing_table_rule = "\
999:\tfrom all fwmark 0x67891 lookup main suppress_prefixlength 0
";
        assert!(!policy_rules_intact(missing_table_rule, 0x67891, 1000));

        let wrong_mark = "\
999:\tfrom all fwmark 0x12345 lookup main suppress_prefixlength 0
1000:\tfrom all fwmark 0x12345 lookup 167
";
        assert!(!policy_rules_intact(wrong_mark, 0x67891, 1000));

        let partial_mask = "\
999:\tfrom all fwmark 0x67891/0xff0000 lookup main suppress_prefixlength 0
1000:\tfrom all fwmark 0x67891 lookup 167
";
        assert!(!policy_rules_intact(partial_mask, 0x67891, 1000));

        let negated_rule = "\
999:\tfrom all not fwmark 0x67891 lookup main suppress_prefixlength 0
1000:\tfrom all not fwmark 0x67891 lookup 167
";
        assert!(!policy_rules_intact(negated_rule, 0x67891, 1000));
    }

    #[test]
    fn test_policy_route_table_intact() {
        assert!(policy_route_table_intact(
            "local default dev lo scope host\n"
        ));
        assert!(policy_route_table_intact(
            "local 0.0.0.0/0 dev lo proto kernel scope host\n"
        ));
        assert!(!policy_route_table_intact(""));
        assert!(!policy_route_table_intact(
            "default via 192.168.1.1 dev eth0\n"
        ));
        assert!(!policy_route_table_intact(
            "local default dev eth0 scope host\n"
        ));
    }

    #[test]
    fn test_ipv6_policy_rules_and_route_table_intact() {
        let v6_rules = "\
0:\tfrom all lookup local
999:\tfrom all fwmark 0x67891 lookup main suppress_prefixlength 0
1000:\tfrom all fwmark 0x67891 lookup 167
32766:\tfrom all lookup main
";
        assert!(policy_rules_intact(v6_rules, 0x67891, 1000));
        assert!(!policy_rules_intact(
            "0:\tfrom all lookup local\n32766:\tfrom all lookup main\n",
            0x67891,
            1000
        ));

        assert!(policy_route_table_ipv6_intact(
            "local default dev lo proto kernel metric 1024 pref medium\n"
        ));
        assert!(policy_route_table_ipv6_intact(
            "local ::/0 dev lo proto kernel metric 1024 pref medium\n"
        ));
        assert!(!policy_route_table_ipv6_intact(""));
        assert!(!policy_route_table_ipv6_intact(
            "local 0.0.0.0/0 dev lo scope host\n"
        ));
        assert!(!policy_route_table_ipv6_intact(
            "local default dev eth0 proto kernel metric 1024\n"
        ));
    }
}
