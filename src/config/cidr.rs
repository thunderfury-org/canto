use std::net::Ipv6Addr;

use crate::error::{CantoError, Result};

pub fn is_ipv4_cidr(value: &str) -> bool {
    let Some((ip, prefix)) = value.split_once('/') else {
        return false;
    };
    let Ok(prefix) = prefix.parse::<u8>() else {
        return false;
    };
    if prefix > 32 {
        return false;
    }
    let octets: Vec<&str> = ip.split('.').collect();
    if octets.len() != 4 {
        return false;
    }
    octets.iter().all(|octet| {
        octet
            .parse::<u8>()
            .is_ok_and(|n| *octet == "0" || !octet.starts_with('0') || n == 0 && octet.len() == 1)
    })
}

pub fn is_ipv6_cidr(value: &str) -> bool {
    let Some((ip, prefix)) = value.split_once('/') else {
        return false;
    };
    let Ok(prefix) = prefix.parse::<u8>() else {
        return false;
    };
    prefix <= 128 && ip.parse::<Ipv6Addr>().is_ok()
}

/// Validates an IPv6 CIDR string, zeroes any host bits, and formats it in RFC 5952 canonical form.
pub fn normalize_ipv6_cidr(value: &str) -> Option<String> {
    let (ip, prefix) = value.trim().split_once('/')?;
    let prefix = prefix.parse::<u8>().ok()?;
    if prefix > 128 {
        return None;
    }
    let addr = ip.parse::<Ipv6Addr>().ok()?;
    let bits = u128::from(addr);
    let mask = if prefix == 0 {
        0u128
    } else {
        !0u128 << (128 - prefix)
    };
    let network = Ipv6Addr::from(bits & mask);
    Some(format!("{network}/{prefix}"))
}

pub fn validate_cidrs(
    cidrs: &[String],
    field_name: &str,
    family: &str,
    pred: fn(&str) -> bool,
) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for cidr in cidrs {
        let trimmed = cidr.trim();
        if !pred(trimmed) {
            return Err(CantoError::Config(format!(
                "invalid {family} CIDR in {field_name}: {trimmed}"
            )));
        }
        if !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    if out.is_empty() {
        return Err(CantoError::Config(format!(
            "{field_name} is empty after validation"
        )));
    }
    Ok(out)
}

pub fn validate_ipv4_cidrs(cidrs: &[String], field_name: &str) -> Result<Vec<String>> {
    validate_cidrs(cidrs, field_name, "IPv4", is_ipv4_cidr)
}

pub fn validate_ipv6_cidrs(cidrs: &[String], field_name: &str) -> Result<Vec<String>> {
    validate_cidrs(cidrs, field_name, "IPv6", is_ipv6_cidr)
}
