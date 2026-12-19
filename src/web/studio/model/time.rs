use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{CantoError, Result};

pub fn new_template_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("tpl_{nanos:x}")
}

pub fn new_profile_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("prof_{nanos:x}")
}

pub fn new_profile_token() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|err| CantoError::Web(format!("failed to generate profile token: {err}")))?;
    Ok(format!("tok_{}", hex_encode(&bytes)))
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0xf) as usize] as char);
    }
    out
}

pub fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub fn new_source_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("src_{nanos:x}")
}

pub fn now_rfc3339() -> String {
    let secs = now_unix_secs();
    format_unix_utc(secs)
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Parses an RFC 3339 UTC/offset timestamp (`YYYY-MM-DDTHH:MM:SS[...](Z|+HH:MM|-HH:MM)`) into Unix seconds.
pub fn parse_rfc3339_unix_secs(raw: &str) -> Option<u64> {
    let s = raw.trim();
    let t_pos = s.find(['T', 't'])?;
    let date_part = &s[..t_pos];
    let time_and_tz = &s[t_pos + 1..];

    let mut date_parts = date_part.split('-');
    let year: i64 = date_parts.next()?.parse().ok()?;
    let month: u32 = date_parts.next()?.parse().ok()?;
    let day: u32 = date_parts.next()?.parse().ok()?;
    if date_parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    let (time_part, tz_offset_secs): (&str, i64) =
        if let Some(stripped) = time_and_tz.strip_suffix(['Z', 'z']) {
            (stripped, 0)
        } else {
            let pos = time_and_tz.rfind(['+', '-'])?;
            let tz = &time_and_tz[pos..];
            let sign: i64 = if tz.starts_with('+') { 1 } else { -1 };
            let tz_digits = &tz[1..];
            let (hh_str, mm_str) = tz_digits.split_once(':')?;
            let hh: i64 = hh_str.parse().ok()?;
            let mm: i64 = mm_str.parse().ok()?;
            if !(0..=23).contains(&hh) || !(0..=59).contains(&mm) {
                return None;
            }
            (&time_and_tz[..pos], sign * (hh * 3600 + mm * 60))
        };

    let base_time = time_part.split('.').next()?;
    let mut time_parts = base_time.split(':');
    let hour: u64 = time_parts.next()?.parse().ok()?;
    let min: u64 = time_parts.next()?.parse().ok()?;
    let sec: u64 = time_parts.next()?.parse().ok()?;
    if time_parts.next().is_some() || hour > 23 || min > 59 || sec > 59 {
        return None;
    }

    let days = days_from_civil(year, month, day);
    let unix =
        days * 86400 + (hour as i64) * 3600 + (min as i64) * 60 + (sec as i64) - tz_offset_secs;
    u64::try_from(unix).ok()
}

/// Inverse of `civil_from_days`. Howard Hinnant's algorithm.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let d = day as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + (doe as i64) - 719468
}

pub(crate) fn format_unix_utc(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}Z")
}

/// Unix epoch day 0 = 1970-01-01. Algorithm by Howard Hinnant.
fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y as i32, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_formats_unix_epoch() {
        assert_eq!(format_unix_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix_utc(1_704_067_200), "2024-01-01T00:00:00Z");
        assert_eq!(format_unix_utc(1_704_067_261), "2024-01-01T00:01:01Z");
        assert_eq!(
            parse_rfc3339_unix_secs("2024-01-01T00:01:01Z"),
            Some(1_704_067_261)
        );
        assert_eq!(
            parse_rfc3339_unix_secs("2024-01-01T08:01:01+08:00"),
            Some(1_704_067_261)
        );
        assert_eq!(
            parse_rfc3339_unix_secs("2024-01-01T00:01:01.123Z"),
            Some(1_704_067_261)
        );
    }
}
