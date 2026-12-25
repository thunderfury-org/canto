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
