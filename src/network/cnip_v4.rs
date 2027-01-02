use std::net::Ipv4Addr;
use tracing::warn;

use crate::error::{CantoError, Result};

/// Parses, normalizes, merges, and canonically decomposes an IPv4 CIDR list (`cn_ip.txt`).
pub fn parse_cn_ip_text(text: &str) -> Result<Vec<String>> {
    let mut intervals: Vec<(u64, u64)> = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let token = trimmed.split_whitespace().next().unwrap_or(trimmed);
        match parse_ipv4_cidr_or_addr(token, idx + 1)? {
            Some((network, prefix)) => {
                let start = u64::from(network);
                let size = 1u64 << (32 - prefix);
                intervals.push((start, start + size - 1));
            }
            None => {
                warn!("Skipping invalid CN CIDR on line {}: {token}", idx + 1);
            }
        }
    }
    if intervals.is_empty() {
        return Err(CantoError::Config(
            "cn_ip.txt contains no valid IPv4 CIDRs".to_string(),
        ));
    }

    let merged = merge_intervals(intervals);
    if merged
        .iter()
        .any(|&(start, end)| start == 0 && end == u64::from(u32::MAX))
    {
        return Err(CantoError::Config(
            "cn_ip.txt covers the entire IPv4 space (0.0.0.0/0); refusing to bypass all traffic"
                .to_string(),
        ));
    }

    Ok(decompose_intervals(&merged))
}

fn parse_ipv4_cidr_or_addr(token: &str, line_no: usize) -> Result<Option<(u32, u8)>> {
    if token.contains(':') {
        return Ok(None);
    }
    let (ip_str, prefix) = match token.split_once('/') {
        Some((ip, prefix_str)) => {
            if !prefix_str.bytes().all(|b| b.is_ascii_digit()) || prefix_str.is_empty() {
                return Ok(None);
            }
            if prefix_str.len() > 1 && prefix_str.starts_with('0') {
                return Ok(None);
            }
            let Ok(prefix) = prefix_str.parse::<u8>() else {
                return Ok(None);
            };
            if prefix > 32 {
                return Ok(None);
            }
            (ip, prefix)
        }
        None => (token, 32),
    };

    let Some(ip) = parse_strict_ipv4_u32(ip_str) else {
        return Ok(None);
    };

    if prefix == 0 {
        return Err(CantoError::Config(format!(
            "cn_ip.txt line {line_no} contains forbidden /0 CIDR '{token}'; refusing to bypass all IPv4 traffic"
        )));
    }

    let mask = if prefix == 32 {
        u32::MAX
    } else {
        !0u32 << (32 - prefix)
    };
    let network = ip & mask;
    if network != ip {
        warn!(
            "Normalized non-canonical CN CIDR on line {line_no}: {token} -> {}/{prefix}",
            Ipv4Addr::from(network)
        );
    }
    Ok(Some((network, prefix)))
}

fn parse_strict_ipv4_u32(value: &str) -> Option<u32> {
    let mut parts = value.split('.');
    let mut octets = [0u8; 4];
    for octet in &mut octets {
        let raw = parts.next()?;
        if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if raw.len() > 1 && raw.starts_with('0') {
            return None;
        }
        *octet = raw.parse::<u8>().ok()?;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(u32::from(Ipv4Addr::from(octets)))
}

fn merge_intervals(mut intervals: Vec<(u64, u64)>) -> Vec<(u64, u64)> {
    intervals.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(intervals.len());
    for (start, end) in intervals {
        if let Some(last) = merged.last_mut()
            && start <= last.1.saturating_add(1)
        {
            if end > last.1 {
                last.1 = end;
            }
            continue;
        }
        merged.push((start, end));
    }
    merged
}

fn decompose_intervals(merged: &[(u64, u64)]) -> Vec<String> {
    let mut out = Vec::new();
    for &(start, end) in merged {
        let mut cursor = start;
        while cursor <= end {
            let align_shift = if cursor == 0 {
                31
            } else {
                cursor.trailing_zeros().min(31)
            };
            let remaining = end - cursor + 1;
            let max_block_shift = 63 - remaining.leading_zeros();
            let shift = align_shift.min(max_block_shift);
            let prefix = 32 - shift as u8;
            out.push(format!("{}/{prefix}", Ipv4Addr::from(cursor as u32)));
            cursor += 1u64 << shift;
        }
    }
    out
}
