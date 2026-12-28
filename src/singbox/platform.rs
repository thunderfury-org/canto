use crate::error::{CantoError, Result};
use crate::singbox::version::SingBoxVersion;

/// Validates an explicit `[singbox.update].target` asset suffix (e.g., `linux-amd64-musl`).
pub fn validate_target_override(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CantoError::Config(
            "singbox.update.target must not be empty when set".to_string(),
        ));
    }
    if trimmed.contains("..")
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
    {
        return Err(CantoError::Config(format!(
            "invalid singbox.update.target '{trimmed}': expected only ASCII letters, digits, '-', '_', or '.' without '..'"
        )));
    }
    Ok(trimmed.to_string())
}

/// Returns ordered release asset target suffixes for the current host or explicit override.
pub fn detect_asset_targets(override_target: Option<&str>) -> Result<Vec<String>> {
    if let Some(raw) = override_target {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return Ok(vec![validate_target_override(trimmed)?]);
        }
    }
    let arm_machine = if std::env::consts::OS == "linux" && std::env::consts::ARCH == "arm" {
        detect_linux_arm_machine()
    } else {
        None
    };
    targets_for_platform(
        std::env::consts::OS,
        std::env::consts::ARCH,
        arm_machine.as_deref(),
    )
}

/// Returns the primary display target suffix for observability snapshots without failing.
pub fn resolve_display_target(override_target: Option<&str>) -> String {
    detect_asset_targets(override_target)
        .ok()
        .and_then(|targets| targets.into_iter().next())
        .unwrap_or_else(|| "unknown".to_string())
}

/// Maps `(os, arch, arm_machine)` to ordered `SagerNet/sing-box` asset target suffixes.
///
/// On Linux, statically linked `-musl` variants are preferred when published so a single
/// binary works across both glibc and OpenWrt musl systems without `libcronet.so`.
pub fn targets_for_platform(
    os: &str,
    arch: &str,
    arm_machine: Option<&str>,
) -> Result<Vec<String>> {
    let candidates: &[&str] = match (os, arch) {
        ("linux", "x86_64" | "amd64") => &["linux-amd64-musl", "linux-amd64"],
        ("linux", "aarch64" | "arm64") => &["linux-arm64-musl", "linux-arm64"],
        ("linux", "x86" | "i386" | "i686") => &["linux-386-musl", "linux-386"],
        ("linux", "arm") => match arm_machine
            .map(|m| m.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some(m) if m.starts_with("armv6") => &["linux-armv6"],
            Some(m) if m.starts_with("armv5") => &["linux-armv5"],
            Some(m) if m.starts_with("armv7") || m.starts_with("armv8") => {
                &["linux-armv7-musl", "linux-armv7"]
            }
            _ if cfg!(target_feature = "v7") => &["linux-armv7-musl", "linux-armv7"],
            _ => &["linux-armv7-musl", "linux-armv7"],
        },
        ("linux", "mipsel" | "mipsle") => {
            &["linux-mipsle-softfloat-musl", "linux-mipsle-softfloat"]
        }
        ("linux", "riscv64") => &["linux-riscv64-musl", "linux-riscv64"],
        ("linux", "loongarch64" | "loong64") => &["linux-loong64-musl", "linux-loong64"],
        ("linux", "mips") => &["linux-mips-softfloat"],
        ("linux", "mips64") => &["linux-mips64-softfloat"],
        ("linux", "mips64el" | "mips64le") => &["linux-mips64le"],
        ("linux", "powerpc64" | "powerpc64le" | "ppc64le") => &["linux-ppc64le"],
        ("linux", "s390x") => &["linux-s390x"],
        ("macos" | "darwin", "x86_64" | "amd64") => &["darwin-amd64"],
        ("macos" | "darwin", "aarch64" | "arm64") => &["darwin-arm64"],
        _ => {
            return Err(CantoError::Config(format!(
                "unsupported platform '{os}/{arch}' for automatic sing-box binary download; set [singbox.update].target explicitly"
            )));
        }
    };
    Ok(candidates.iter().map(|s| (*s).to_string()).collect())
}

pub fn expected_asset_name(version: &SingBoxVersion, target: &str) -> String {
    format!("sing-box-{version}-{target}.tar.gz")
}

fn detect_linux_arm_machine() -> Option<String> {
    let output = std::process::Command::new("uname")
        .arg("-m")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let machine = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!machine.is_empty()).then_some(machine)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_linux_musl_preferred_and_pure_go_fallbacks() {
        assert_eq!(
            targets_for_platform("linux", "x86_64", None).unwrap(),
            vec!["linux-amd64-musl", "linux-amd64"]
        );
        assert_eq!(
            targets_for_platform("linux", "aarch64", None).unwrap(),
            vec!["linux-arm64-musl", "linux-arm64"]
        );
        assert_eq!(
            targets_for_platform("linux", "x86", None).unwrap(),
            vec!["linux-386-musl", "linux-386"]
        );
        assert_eq!(
            targets_for_platform("linux", "arm", Some("armv7l")).unwrap(),
            vec!["linux-armv7-musl", "linux-armv7"]
        );
        assert_eq!(
            targets_for_platform("linux", "arm", Some("armv6l")).unwrap(),
            vec!["linux-armv6"]
        );
        assert_eq!(
            targets_for_platform("linux", "arm", Some("armv5tejl")).unwrap(),
            vec!["linux-armv5"]
        );
        assert_eq!(
            targets_for_platform("linux", "mipsel", None).unwrap(),
            vec!["linux-mipsle-softfloat-musl", "linux-mipsle-softfloat"]
        );
        assert_eq!(
            targets_for_platform("linux", "riscv64", None).unwrap(),
            vec!["linux-riscv64-musl", "linux-riscv64"]
        );
        assert_eq!(
            targets_for_platform("linux", "loongarch64", None).unwrap(),
            vec!["linux-loong64-musl", "linux-loong64"]
        );
        assert_eq!(
            targets_for_platform("linux", "mips", None).unwrap(),
            vec!["linux-mips-softfloat"]
        );
        assert_eq!(
            targets_for_platform("linux", "mips64", None).unwrap(),
            vec!["linux-mips64-softfloat"]
        );
        assert_eq!(
            targets_for_platform("linux", "mips64el", None).unwrap(),
            vec!["linux-mips64le"]
        );
        assert_eq!(
            targets_for_platform("linux", "powerpc64le", None).unwrap(),
            vec!["linux-ppc64le"]
        );
        assert_eq!(
            targets_for_platform("linux", "s390x", None).unwrap(),
            vec!["linux-s390x"]
        );
    }

    #[test]
    fn test_macos_and_override_validation() {
        assert_eq!(
            targets_for_platform("macos", "x86_64", None).unwrap(),
            vec!["darwin-amd64"]
        );
        assert_eq!(
            targets_for_platform("macos", "aarch64", None).unwrap(),
            vec!["darwin-arm64"]
        );
        assert!(targets_for_platform("windows", "x86_64", None).is_err());

        assert_eq!(
            detect_asset_targets(Some("linux-armv7")).unwrap(),
            vec!["linux-armv7"]
        );
        for bad in [
            "",
            "   ",
            "linux/amd64",
            "linux\\amd64",
            "..",
            "linux amd64",
        ] {
            assert!(
                validate_target_override(bad).is_err(),
                "expected target {bad:?} to fail validation"
            );
        }
        assert_eq!(
            expected_asset_name(
                &SingBoxVersion::parse("1.14.9").unwrap(),
                "linux-amd64-musl"
            ),
            "sing-box-1.14.9-linux-amd64-musl.tar.gz"
        );
    }
}
