use flate2::read::GzDecoder;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use tar::{Archive, EntryType};

use crate::error::{CantoError, Result};

/// Maximum decompressed size permitted for the extracted `sing-box` binary (256 MiB).
pub const MAX_EXTRACTED_BINARY_BYTES: u64 = 256 * 1024 * 1024;
/// Maximum size permitted for the optional `LICENSE` entry inside official archives (1 MiB).
const MAX_LICENSE_BYTES: u64 = 1024 * 1024;

/// RAII guard that removes a temporary or staging file unless disarmed after commit.
#[derive(Debug)]
pub struct TempFileGuard {
    path: PathBuf,
    active: bool,
}

impl TempFileGuard {
    pub fn new(path: PathBuf) -> Self {
        Self { path, active: true }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn disarm(&mut self) {
        self.active = false;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.active {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Safely extracts the single regular `sing-box` binary from a verified `.tar.gz` archive
/// directly into `staging_path` and returns an armed [`TempFileGuard`] so callers can cancel
/// across async boundaries without leaking `<binary>.next`.
///
/// Allows at most one single-component top-level directory and at most one regular `LICENSE`
/// file (skipped without writing to disk). Rejects path traversal, absolute paths, symlinks,
/// hard links, special files, extra files, duplicates, empty binaries, and entries exceeding
/// `max_binary_bytes`.
pub fn extract_sing_box_binary_guarded(
    archive_path: &Path,
    staging_path: &Path,
    max_binary_bytes: u64,
) -> Result<(u64, TempFileGuard)> {
    if let Some(parent) = staging_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let staging_guard = TempFileGuard::new(staging_path.to_path_buf());
    let file = File::open(archive_path)?;
    let decoder = GzDecoder::new(file);
    let mut archive = Archive::new(decoder);

    let mut top_dir: Option<String> = None;
    let mut layout_kind: Option<ArchiveLayout> = None;
    let mut seen_license = false;
    let mut extracted_bytes: Option<u64> = None;

    let entries = archive
        .entries()
        .map_err(|e| CantoError::Config(format!("failed to read sing-box tar.gz archive: {e}")))?;

    for entry_res in entries {
        let mut entry = entry_res.map_err(|e| {
            CantoError::Config(format!("corrupt entry in sing-box tar.gz archive: {e}"))
        })?;
        let entry_type = entry.header().entry_type();
        let raw_path = entry.path().map_err(|e| {
            CantoError::Config(format!("invalid path in sing-box tar.gz archive: {e}"))
        })?;
        let parts = validate_archive_path(&raw_path)?;

        match entry_type {
            EntryType::Directory => {
                if parts.len() != 1 {
                    return Err(CantoError::Config(format!(
                        "unexpected nested directory in sing-box archive: '{}'",
                        raw_path.display()
                    )));
                }
                ensure_layout(&mut layout_kind, ArchiveLayout::SingleTopDir)?;
                record_top_dir(&mut top_dir, &parts[0])?;
            }
            EntryType::Regular => {
                let filename = match parts.as_slice() {
                    [file] => {
                        ensure_layout(&mut layout_kind, ArchiveLayout::Flat)?;
                        file.as_str()
                    }
                    [dir, file] => {
                        ensure_layout(&mut layout_kind, ArchiveLayout::SingleTopDir)?;
                        record_top_dir(&mut top_dir, dir)?;
                        file.as_str()
                    }
                    _ => {
                        return Err(CantoError::Config(format!(
                            "unexpected file depth in sing-box archive: '{}'",
                            raw_path.display()
                        )));
                    }
                };

                match filename {
                    "LICENSE" => {
                        if seen_license {
                            return Err(CantoError::Config(
                                "duplicate LICENSE entry in sing-box archive".to_string(),
                            ));
                        }
                        if entry.size() > MAX_LICENSE_BYTES {
                            return Err(CantoError::Config(
                                "LICENSE entry in sing-box archive exceeds size limit".to_string(),
                            ));
                        }
                        // Drain bounded bytes so gzip corruption inside LICENSE is still caught.
                        let copied = io::copy(
                            &mut (&mut entry).take(MAX_LICENSE_BYTES + 1),
                            &mut io::sink(),
                        )
                        .map_err(|e| {
                            CantoError::Config(format!(
                                "failed reading LICENSE from sing-box archive: {e}"
                            ))
                        })?;
                        if copied > MAX_LICENSE_BYTES {
                            return Err(CantoError::Config(
                                "LICENSE entry in sing-box archive exceeds size limit".to_string(),
                            ));
                        }
                        seen_license = true;
                    }
                    "sing-box" => {
                        if extracted_bytes.is_some() {
                            return Err(CantoError::Config(
                                "duplicate sing-box binary entry in archive".to_string(),
                            ));
                        }
                        let header_size = entry.size();
                        if header_size > max_binary_bytes {
                            return Err(CantoError::Config(format!(
                                "sing-box binary in archive ({header_size} bytes) exceeds {max_binary_bytes}-byte limit"
                            )));
                        }
                        let written =
                            write_staging_binary(&mut entry, staging_path, max_binary_bytes)?;
                        if written == 0 {
                            return Err(CantoError::Config(
                                "extracted sing-box binary is empty".to_string(),
                            ));
                        }
                        extracted_bytes = Some(written);
                    }
                    other => {
                        return Err(CantoError::Config(format!(
                            "unexpected file '{other}' in sing-box archive (allowed: sing-box, optional LICENSE)"
                        )));
                    }
                }
            }
            other => {
                return Err(CantoError::Config(format!(
                    "disallowed tar entry type {other:?} in sing-box archive: '{}'",
                    raw_path.display()
                )));
            }
        }
    }

    let total = extracted_bytes.ok_or_else(|| {
        CantoError::Config("sing-box archive does not contain a 'sing-box' binary".to_string())
    })?;

    set_file_mode(staging_path, 0o755)?;
    Ok((total, staging_guard))
}

/// Convenience wrapper that extracts the binary and disarms the staging guard on success.
pub fn extract_sing_box_binary(
    archive_path: &Path,
    staging_path: &Path,
    max_binary_bytes: u64,
) -> Result<u64> {
    let (total, mut guard) =
        extract_sing_box_binary_guarded(archive_path, staging_path, max_binary_bytes)?;
    guard.disarm();
    Ok(total)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchiveLayout {
    Flat,
    SingleTopDir,
}

fn ensure_layout(slot: &mut Option<ArchiveLayout>, next: ArchiveLayout) -> Result<()> {
    match slot {
        None => {
            *slot = Some(next);
            Ok(())
        }
        Some(existing) if *existing == next => Ok(()),
        Some(_) => Err(CantoError::Config(
            "mixed root and nested entries in sing-box archive".to_string(),
        )),
    }
}

fn record_top_dir(slot: &mut Option<String>, name: &str) -> Result<()> {
    match slot {
        None => {
            *slot = Some(name.to_string());
            Ok(())
        }
        Some(existing) if existing == name => Ok(()),
        Some(existing) => Err(CantoError::Config(format!(
            "multiple top-level directories in sing-box archive: '{existing}' and '{name}'"
        ))),
    }
}

fn validate_archive_path(path: &Path) -> Result<Vec<String>> {
    let raw_str = path
        .to_str()
        .ok_or_else(|| CantoError::Config("non-UTF-8 path in sing-box archive".to_string()))?;
    if raw_str.is_empty() || raw_str.contains('\\') || raw_str.starts_with('/') {
        return Err(CantoError::Config(format!(
            "unsafe path in sing-box archive: '{raw_str}'"
        )));
    }

    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(seg) => {
                let s = seg.to_str().ok_or_else(|| {
                    CantoError::Config("non-UTF-8 path segment in sing-box archive".to_string())
                })?;
                if s.is_empty() || s == "." || s == ".." {
                    return Err(CantoError::Config(format!(
                        "unsafe path segment in sing-box archive: '{raw_str}'"
                    )));
                }
                parts.push(s.to_string());
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(CantoError::Config(format!(
                    "path traversal or absolute path in sing-box archive: '{raw_str}'"
                )));
            }
        }
    }

    if parts.is_empty() || parts.len() > 2 {
        return Err(CantoError::Config(format!(
            "unexpected path depth in sing-box archive: '{raw_str}'"
        )));
    }
    Ok(parts)
}

fn write_staging_binary<R: Read>(
    reader: &mut R,
    staging_path: &Path,
    max_binary_bytes: u64,
) -> Result<u64> {
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut out = opts.open(staging_path)?;
    set_file_mode(staging_path, 0o600)?;

    let mut limited = reader.take(max_binary_bytes.saturating_add(1));
    let copied = io::copy(&mut limited, &mut out)
        .map_err(|e| CantoError::Config(format!("failed extracting sing-box binary: {e}")))?;
    if copied > max_binary_bytes {
        return Err(CantoError::Config(format!(
            "extracted sing-box binary exceeds {max_binary_bytes}-byte limit"
        )));
    }
    out.flush()?;
    out.sync_all()?;
    drop(out);
    Ok(copied)
}

fn set_file_mode(path: &Path, mode: u32) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use tar::{Builder, Header};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "canto_archive_{name}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn build_tar_gz<F>(archive_path: &Path, build: F)
    where
        F: FnOnce(&mut Builder<GzEncoder<File>>),
    {
        let file = File::create(archive_path).unwrap();
        let encoder = GzEncoder::new(file, Compression::default());
        let mut builder = Builder::new(encoder);
        build(&mut builder);
        let encoder = builder.into_inner().unwrap();
        encoder.finish().unwrap();
    }

    fn add_dir(builder: &mut Builder<GzEncoder<File>>, path: &str) {
        let mut header = Header::new_gnu();
        header.set_entry_type(EntryType::Directory);
        header.set_mode(0o755);
        header.set_size(0);
        header.set_cksum();
        builder.append_data(&mut header, path, io::empty()).unwrap();
    }

    fn add_file(builder: &mut Builder<GzEncoder<File>>, path: &str, data: &[u8]) {
        let mut header = Header::new_gnu();
        header.set_entry_type(EntryType::Regular);
        header.set_mode(0o755);
        header.set_size(data.len() as u64);
        header.set_cksum();
        builder.append_data(&mut header, path, data).unwrap();
    }

    fn add_link(
        builder: &mut Builder<GzEncoder<File>>,
        path: &str,
        target: &str,
        entry_type: EntryType,
    ) {
        let mut header = Header::new_gnu();
        header.set_entry_type(entry_type);
        header.set_mode(0o777);
        header.set_size(0);
        header.set_cksum();
        builder.append_link(&mut header, path, target).unwrap();
    }

    #[test]
    fn test_extract_official_layout_and_flat_layout() {
        let dir = temp_dir("valid");
        let archive = dir.join("official.tar.gz");
        let staging = dir.join("sing-box.next");
        build_tar_gz(&archive, |b| {
            add_dir(b, "sing-box-1.14.9-linux-amd64-musl");
            add_file(b, "sing-box-1.14.9-linux-amd64-musl/LICENSE", b"GPLv3");
            add_file(
                b,
                "sing-box-1.14.9-linux-amd64-musl/sing-box",
                b"fake-elf-bytes",
            );
        });
        let size = extract_sing_box_binary(&archive, &staging, 1024).unwrap();
        assert_eq!(size, b"fake-elf-bytes".len() as u64);
        assert_eq!(fs::read(&staging).unwrap(), b"fake-elf-bytes");
        assert!(!dir.join("LICENSE").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&staging).unwrap().permissions().mode() & 0o777,
                0o755
            );
        }

        let flat = dir.join("flat.tar.gz");
        let flat_staging = dir.join("flat.next");
        build_tar_gz(&flat, |b| {
            add_file(b, "sing-box", b"flat-bin");
        });
        assert_eq!(
            extract_sing_box_binary(&flat, &flat_staging, 1024).unwrap(),
            b"flat-bin".len() as u64
        );
        assert_eq!(fs::read(&flat_staging).unwrap(), b"flat-bin");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_rejects_malicious_archives_and_cleans_staging() {
        let dir = temp_dir("reject");
        let staging = dir.join("sing-box.next");

        // Extra file (e.g., libcronet.so or unexpected script).
        let extra = dir.join("extra.tar.gz");
        build_tar_gz(&extra, |b| {
            add_file(b, "pkg/sing-box", b"ok");
            add_file(b, "pkg/libcronet.so", b"nope");
        });
        assert!(extract_sing_box_binary(&extra, &staging, 1024).is_err());
        assert!(!staging.exists());

        // Duplicate sing-box entry after a valid first one.
        let dup = dir.join("dup.tar.gz");
        build_tar_gz(&dup, |b| {
            add_file(b, "pkg/sing-box", b"first");
            add_file(b, "pkg/sing-box", b"second");
        });
        assert!(extract_sing_box_binary(&dup, &staging, 1024).is_err());
        assert!(!staging.exists());

        // Symlink and hardlink.
        let sym = dir.join("sym.tar.gz");
        build_tar_gz(&sym, |b| {
            add_link(b, "pkg/sing-box", "/bin/sh", EntryType::Symlink);
        });
        assert!(extract_sing_box_binary(&sym, &staging, 1024).is_err());
        assert!(!staging.exists());

        let hard = dir.join("hard.tar.gz");
        build_tar_gz(&hard, |b| {
            add_file(b, "pkg/sing-box", b"ok");
            add_link(b, "pkg/evil", "pkg/sing-box", EntryType::Link);
        });
        assert!(extract_sing_box_binary(&hard, &staging, 1024).is_err());
        assert!(!staging.exists());

        // Path traversal (write raw tar header with ..).
        let trav = dir.join("trav.tar.gz");
        build_tar_gz(&trav, |b| {
            let mut header = Header::new_gnu();
            header.set_entry_type(EntryType::Regular);
            header.set_mode(0o755);
            header.set_size(2);
            header.as_gnu_mut().unwrap().name[..11].copy_from_slice(b"../sing-box");
            header.set_cksum();
            b.append(&header, &b"ok"[..]).unwrap();
        });
        assert!(extract_sing_box_binary(&trav, &staging, 1024).is_err());
        assert!(!staging.exists());

        // Multiple top-level directories.
        let multi = dir.join("multi.tar.gz");
        build_tar_gz(&multi, |b| {
            add_dir(b, "dir-a");
            add_file(b, "dir-a/sing-box", b"ok");
            add_file(b, "dir-b/LICENSE", b"gpl");
        });
        assert!(extract_sing_box_binary(&multi, &staging, 1024).is_err());
        assert!(!staging.exists());

        // Exceeds max_binary_bytes.
        let big = dir.join("big.tar.gz");
        build_tar_gz(&big, |b| {
            add_file(b, "sing-box", &[b'x'; 200]);
        });
        assert!(extract_sing_box_binary(&big, &staging, 100).is_err());
        assert!(!staging.exists());

        // Empty binary and missing binary.
        let empty = dir.join("empty.tar.gz");
        build_tar_gz(&empty, |b| {
            add_file(b, "sing-box", b"");
        });
        assert!(extract_sing_box_binary(&empty, &staging, 1024).is_err());
        assert!(!staging.exists());

        let missing = dir.join("missing.tar.gz");
        build_tar_gz(&missing, |b| {
            add_file(b, "LICENSE", b"gpl");
        });
        assert!(extract_sing_box_binary(&missing, &staging, 1024).is_err());
        assert!(!staging.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
