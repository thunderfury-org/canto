use std::cmp::Ordering;
use std::fmt;

use crate::error::{CantoError, Result};

/// Minimum sing-box version managed (downloaded, installed, or switched) by canto.
pub const MIN_SINGBOX_VERSION: SingBoxVersion = SingBoxVersion {
    major: 1,
    minor: 14,
    patch: 0,
    prerelease: None,
};

/// Parsed SemVer version for a sing-box binary or GitHub release tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SingBoxVersion {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub prerelease: Option<String>,
}

impl SingBoxVersion {
    pub fn is_prerelease(&self) -> bool {
        self.prerelease.is_some()
    }

    /// Parses a version string with an optional leading `'v'`/`'V'`, ignoring
    /// SemVer build metadata (`+...`) during comparison.
    pub fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(CantoError::InvalidInput(
                "sing-box version string must not be empty".to_string(),
            ));
        }
        if trimmed.chars().any(char::is_whitespace)
            || trimmed.contains('/')
            || trimmed.contains('\\')
        {
            return Err(CantoError::InvalidInput(format!(
                "invalid sing-box version string: '{trimmed}'"
            )));
        }

        let without_v = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);

        let without_build = match without_v.split_once('+') {
            Some((core, build)) => {
                if build.is_empty()
                    || !build
                        .split('.')
                        .all(|id| !id.is_empty() && id.bytes().all(is_ident_char))
                {
                    return Err(CantoError::InvalidInput(format!(
                        "invalid build metadata in sing-box version '{trimmed}'"
                    )));
                }
                core
            }
            None => without_v,
        };

        let (core, prerelease) = match without_build.split_once('-') {
            Some((core, pre)) => {
                if pre.is_empty()
                    || !pre
                        .split('.')
                        .all(|id| !id.is_empty() && id.bytes().all(is_ident_char))
                {
                    return Err(CantoError::InvalidInput(format!(
                        "invalid prerelease identifier in sing-box version '{trimmed}'"
                    )));
                }
                (core, Some(pre.to_string()))
            }
            None => (without_build, None),
        };

        let mut parts = core.split('.');
        let major = parse_num_part(parts.next(), trimmed)?;
        let minor = parse_num_part(parts.next(), trimmed)?;
        let patch = parse_num_part(parts.next(), trimmed)?;
        if parts.next().is_some() {
            return Err(CantoError::InvalidInput(format!(
                "invalid sing-box version '{trimmed}': expected MAJOR.MINOR.PATCH"
            )));
        }

        Ok(Self {
            major,
            minor,
            patch,
            prerelease,
        })
    }

    pub fn ensure_min_supported(&self) -> Result<()> {
        if self < &MIN_SINGBOX_VERSION {
            return Err(CantoError::InvalidInput(format!(
                "sing-box version {self} is below the minimum required version {MIN_SINGBOX_VERSION}"
            )));
        }
        Ok(())
    }
}

impl fmt::Display for SingBoxVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.prerelease {
            Some(pre) => write!(f, "{}.{}.{}-{pre}", self.major, self.minor, self.patch),
            None => write!(f, "{}.{}.{}", self.major, self.minor, self.patch),
        }
    }
}

impl PartialOrd for SingBoxVersion {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SingBoxVersion {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| {
                compare_prerelease(self.prerelease.as_deref(), other.prerelease.as_deref())
            })
    }
}

/// SemVer 2.0.0 prerelease precedence: no prerelease > prerelease.
fn compare_prerelease(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(pa), Some(pb)) => {
            let mut ia = pa.split('.');
            let mut ib = pb.split('.');
            loop {
                match (ia.next(), ib.next()) {
                    (None, None) => return Ordering::Equal,
                    (None, Some(_)) => return Ordering::Less,
                    (Some(_), None) => return Ordering::Greater,
                    (Some(sa), Some(sb)) => {
                        let ord = compare_pre_identifier(sa, sb);
                        if ord != Ordering::Equal {
                            return ord;
                        }
                    }
                }
            }
        }
    }
}

fn compare_pre_identifier(a: &str, b: &str) -> Ordering {
    let a_num = a.bytes().all(|c| c.is_ascii_digit());
    let b_num = b.bytes().all(|c| c.is_ascii_digit());
    match (a_num, b_num) {
        (true, true) => match (a.parse::<u128>(), b.parse::<u128>()) {
            (Ok(na), Ok(nb)) => na.cmp(&nb),
            _ => a.len().cmp(&b.len()).then_with(|| a.cmp(b)),
        },
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => a.cmp(b),
    }
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-'
}

fn parse_num_part(part: Option<&str>, full: &str) -> Result<u64> {
    let Some(s) = part else {
        return Err(CantoError::InvalidInput(format!(
            "invalid sing-box version '{full}': expected MAJOR.MINOR.PATCH"
        )));
    };
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return Err(CantoError::InvalidInput(format!(
            "invalid numeric component '{s}' in sing-box version '{full}'"
        )));
    }
    s.parse::<u64>().map_err(|_| {
        CantoError::InvalidInput(format!(
            "numeric component '{s}' out of range in sing-box version '{full}'"
        ))
    })
}

/// Configured version constraint for `[singbox.update].version` or `--version`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VersionSpec {
    /// Tracks the latest stable release `>= 1.14.0`.
    Latest,
    /// Tracks the latest stable patch release within a `MAJOR.MINOR` channel (`>= 1.14`).
    MinorChannel { major: u64, minor: u64 },
    /// Pins an exact release (prerelease allowed only when explicitly named and `>= 1.14.0`).
    Exact(SingBoxVersion),
}

impl VersionSpec {
    pub fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(CantoError::Config(
                "singbox.update.version must not be empty".to_string(),
            ));
        }
        if trimmed.chars().any(char::is_whitespace)
            || trimmed.contains('/')
            || trimmed.contains('\\')
        {
            return Err(CantoError::Config(format!(
                "invalid singbox.update.version '{trimmed}'"
            )));
        }
        if trimmed.eq_ignore_ascii_case("latest") {
            return Ok(Self::Latest);
        }

        let without_v = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);

        let dot_count = without_v.chars().filter(|&c| c == '.').count();
        if dot_count == 1 && !without_v.contains('-') && !without_v.contains('+') {
            let mut parts = without_v.split('.');
            let major = parse_num_part(parts.next(), trimmed).map_err(|_| {
                CantoError::Config(format!("invalid singbox.update.version '{trimmed}'"))
            })?;
            let minor = parse_num_part(parts.next(), trimmed).map_err(|_| {
                CantoError::Config(format!("invalid singbox.update.version '{trimmed}'"))
            })?;
            if (major, minor) < (MIN_SINGBOX_VERSION.major, MIN_SINGBOX_VERSION.minor) {
                return Err(CantoError::Config(format!(
                    "singbox.update.version '{trimmed}' is below the minimum supported channel 1.14"
                )));
            }
            return Ok(Self::MinorChannel { major, minor });
        }

        let version =
            SingBoxVersion::parse(trimmed).map_err(|e| CantoError::Config(e.to_string()))?;
        version
            .ensure_min_supported()
            .map_err(|e| CantoError::Config(e.to_string()))?;
        Ok(Self::Exact(version))
    }

    pub fn matches_release(&self, version: &SingBoxVersion, is_prerelease_flag: bool) -> bool {
        if version < &MIN_SINGBOX_VERSION {
            return false;
        }
        match self {
            Self::Latest => !is_prerelease_flag && !version.is_prerelease(),
            Self::MinorChannel { major, minor } => {
                !is_prerelease_flag
                    && !version.is_prerelease()
                    && version.major == *major
                    && version.minor == *minor
            }
            Self::Exact(expected) => version == expected,
        }
    }
}

impl fmt::Display for VersionSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Latest => write!(f, "latest"),
            Self::MinorChannel { major, minor } => write!(f, "{major}.{minor}"),
            Self::Exact(v) => write!(f, "{v}"),
        }
    }
}

/// Output captured from running `<binary> version`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryProbe {
    pub first_line: String,
    pub parsed_version: Option<SingBoxVersion>,
}

/// Extracts the first output line and parses an optional SemVer version from `sing-box version`.
pub fn parse_version_output(stdout: &str) -> BinaryProbe {
    let first_line = stdout
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("sing-box")
        .to_string();

    let parsed_version = first_line
        .strip_prefix("sing-box version ")
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|tok| SingBoxVersion::parse(tok).ok());

    BinaryProbe {
        first_line,
        parsed_version,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_parse_and_ordering() {
        let v_beta_1 = SingBoxVersion::parse("1.14.0-beta.1").unwrap();
        let v_beta_2 = SingBoxVersion::parse("v1.14.0-beta.2").unwrap();
        let v_beta_10 = SingBoxVersion::parse("1.14.0-beta.10").unwrap();
        let v_alpha = SingBoxVersion::parse("1.14.0-alpha.99").unwrap();
        let v_rel = SingBoxVersion::parse("1.14.0").unwrap();
        let v_patch = SingBoxVersion::parse("1.14.9+build.123").unwrap();
        let v_next = SingBoxVersion::parse("1.15.0-beta.6").unwrap();

        assert!(v_alpha < v_beta_1);
        assert!(v_beta_1 < v_beta_2);
        assert!(v_beta_2 < v_beta_10);
        assert!(v_beta_10 < v_rel);
        assert!(v_rel < v_patch);
        assert!(v_patch < v_next);
        assert_eq!(v_patch.to_string(), "1.14.9");
        assert!(v_beta_1 < MIN_SINGBOX_VERSION);
        assert!(v_beta_1.ensure_min_supported().is_err());
        assert!(v_rel.ensure_min_supported().is_ok());
    }

    #[test]
    fn test_version_spec_validation_and_matching() {
        let ch = VersionSpec::parse("1.14").unwrap();
        assert_eq!(
            ch,
            VersionSpec::MinorChannel {
                major: 1,
                minor: 14
            }
        );
        assert!(ch.matches_release(&SingBoxVersion::parse("1.14.9").unwrap(), false));
        assert!(!ch.matches_release(&SingBoxVersion::parse("1.14.10-beta.1").unwrap(), true));
        assert!(!ch.matches_release(&SingBoxVersion::parse("1.14.10").unwrap(), true));
        assert!(!ch.matches_release(&SingBoxVersion::parse("1.15.0-beta.6").unwrap(), true));
        assert!(!ch.matches_release(&SingBoxVersion::parse("1.15.0").unwrap(), false));

        let latest = VersionSpec::parse("LATEST").unwrap();
        assert_eq!(latest, VersionSpec::Latest);
        assert!(latest.matches_release(&SingBoxVersion::parse("1.15.0").unwrap(), false));
        assert!(!latest.matches_release(&SingBoxVersion::parse("1.15.0-beta.6").unwrap(), true));
        assert!(!latest.matches_release(&SingBoxVersion::parse("1.13.9").unwrap(), false));

        let exact_pre = VersionSpec::parse("v1.15.0-beta.6").unwrap();
        assert!(exact_pre.matches_release(&SingBoxVersion::parse("1.15.0-beta.6").unwrap(), true));
        assert!(!exact_pre.matches_release(&SingBoxVersion::parse("1.15.0-beta.5").unwrap(), true));

        for bad in [
            "",
            "   ",
            "1.13",
            "1.13.9",
            "1.14.0-beta.1",
            "1.14.x",
            "1.14/../../x",
            "1.14 9",
            "foo",
        ] {
            assert!(
                VersionSpec::parse(bad).is_err(),
                "expected VersionSpec::parse({bad:?}) to fail"
            );
        }
    }

    #[test]
    fn test_parse_version_output_variants() {
        let std_out = "sing-box version 1.14.9\n\nEnvironment: go1.24.1 linux/amd64\n";
        let probe = parse_version_output(std_out);
        assert_eq!(probe.first_line, "sing-box version 1.14.9");
        assert_eq!(
            probe.parsed_version,
            Some(SingBoxVersion::parse("1.14.9").unwrap())
        );

        let pre = parse_version_output("sing-box version 1.15.0-beta.6+abc\n");
        assert_eq!(
            pre.parsed_version,
            Some(SingBoxVersion::parse("1.15.0-beta.6").unwrap())
        );

        let legacy = parse_version_output("sing-box version 1.13.2\n");
        assert_eq!(
            legacy.parsed_version,
            Some(SingBoxVersion::parse("1.13.2").unwrap())
        );

        let custom = parse_version_output("sing-box version dev-custom\n");
        assert_eq!(custom.first_line, "sing-box version dev-custom");
        assert_eq!(custom.parsed_version, None);

        let stub = parse_version_output("fake stub\n");
        assert_eq!(stub.first_line, "fake stub");
        assert_eq!(stub.parsed_version, None);
    }
}
