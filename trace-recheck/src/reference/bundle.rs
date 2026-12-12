//! Reading reference value documents from a local archive or directory.

use std::fs::File;
use std::io::Read;
use std::path::{Component, Path};

use crate::error::Error;

/// Maximum total uncompressed bytes accepted from one archive.
pub const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum uncompressed bytes accepted from one archive entry.
pub const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum number of archive entries inspected.
pub const MAX_ENTRIES: usize = 4096;

const DOCUMENT_EXTENSIONS: [&str; 2] = ["cose", "corim"];

/// Reads reference value documents from an archive.
///
/// Only `corims/*.cose` entries are taken. Symbolic links, hard links and
/// device entries are rejected, and both the total and per-entry size are
/// bounded.
///
/// # Errors
///
/// Returns [`Error::InvalidBundle`] when the archive is malformed, contains a
/// disallowed entry, or exceeds a limit.
pub fn read(path: &Path) -> Result<Vec<(String, Vec<u8>)>, Error> {
    let file = File::open(path)?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    archive.set_overwrite(false);

    let mut documents = Vec::new();
    let mut total = 0_u64;
    let mut inspected = 0_usize;

    for entry in archive
        .entries()
        .map_err(|error| Error::InvalidBundle(format!("archive is unreadable: {error}")))?
    {
        let mut entry = entry.map_err(|error| {
            Error::InvalidBundle(format!("archive entry is unreadable: {error}"))
        })?;
        inspected += 1;
        if inspected > MAX_ENTRIES {
            return Err(Error::InvalidBundle(
                "archive has too many entries".to_string(),
            ));
        }

        let kind = entry.header().entry_type();
        if !kind.is_file() {
            return Err(Error::InvalidBundle(
                "archive contains a non-regular entry".to_string(),
            ));
        }

        let entry_path = entry
            .path()
            .map_err(|error| Error::InvalidBundle(format!("entry path is unreadable: {error}")))?
            .into_owned();
        if !is_safe_relative(&entry_path) {
            return Err(Error::InvalidBundle(
                "archive contains an unsafe path".to_string(),
            ));
        }

        let Some(id) = archive_document_id(&entry_path) else {
            continue;
        };
        let size = entry.size();
        if size > MAX_ENTRY_BYTES {
            return Err(Error::InvalidBundle(
                "archive entry exceeds the size limit".to_string(),
            ));
        }
        total = total.saturating_add(size);
        if total > MAX_TOTAL_BYTES {
            return Err(Error::InvalidBundle(
                "archive exceeds the total size limit".to_string(),
            ));
        }

        let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
        entry
            .read_to_end(&mut bytes)
            .map_err(|error| Error::InvalidBundle(format!("entry is unreadable: {error}")))?;
        documents.push((id, bytes));
    }

    if documents.is_empty() {
        return Err(Error::InvalidBundle(
            "archive contains no reference value document".to_string(),
        ));
    }
    documents.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(documents)
}

/// Reads reference value documents from a directory.
///
/// # Errors
///
/// Returns [`Error::InvalidBundle`] when the directory has no document or a
/// document cannot be read.
pub fn read_dir(dir: &Path) -> Result<Vec<(String, Vec<u8>)>, Error> {
    let mut documents = Vec::new();
    let entries = std::fs::read_dir(dir)?;
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        let Some(id) = document_id(&path) else {
            continue;
        };
        let metadata = entry.metadata()?;
        if metadata.len() > MAX_ENTRY_BYTES {
            return Err(Error::InvalidBundle(format!(
                "{} exceeds the size limit",
                path.display()
            )));
        }
        documents.push((id, std::fs::read(&path)?));
    }
    if documents.is_empty() {
        return Err(Error::InvalidBundle(
            "directory contains no reference value document".to_string(),
        ));
    }
    documents.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(documents)
}

/// Returns the identifier of a document file, ignoring its location.
fn document_id(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    if !DOCUMENT_EXTENSIONS.contains(&extension.as_str()) {
        return None;
    }
    path.file_stem()
        .and_then(|stem| stem.to_str())
        .map(str::to_string)
}

/// Returns the identifier of an archive entry that lives under `corims/`.
///
/// The directory form does not use this check: the caller already named the
/// directory to read, so any document file inside it counts.
fn archive_document_id(path: &Path) -> Option<String> {
    let id = document_id(path)?;
    let segments: Vec<&std::ffi::OsStr> = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect();
    if segments.len() > 1 && segments[segments.len() - 2] != std::ffi::OsStr::new("corims") {
        return None;
    }
    Some(id)
}

fn is_safe_relative(path: &Path) -> bool {
    if path.is_absolute() {
        return false;
    }
    path.components()
        .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive_with(entries: Vec<(&str, Vec<u8>)>) -> tempdir::TempPath {
        let path = tempdir::temp_path("bundle");
        let file = File::create(&*path).expect("create");
        let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        for (name, bytes) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder
                .append_data(&mut header, name, bytes.as_slice())
                .expect("append");
        }
        builder.finish().expect("finish");
        path
    }

    #[test]
    fn reads_corims_directory() {
        let path = archive_with(vec![("corims/c1.cose", vec![1, 2, 3])]);
        let documents = read(&path).expect("read");
        assert_eq!(documents, vec![("c1".to_string(), vec![1, 2, 3])]);
    }

    #[test]
    fn reads_any_directory_name() {
        // The directory form takes whatever directory the caller names; only
        // archive entries are constrained to `corims/`.
        let dir = tempdir::temp_dir("reference-values");
        std::fs::write(dir.join("c1.corim"), [1_u8]).expect("write");
        std::fs::write(dir.join("c2.cose"), [2_u8]).expect("write");
        std::fs::write(dir.join("index.json"), b"{}").expect("write");

        let documents = read_dir(&dir).expect("read dir");
        assert_eq!(
            documents,
            vec![
                ("c1".to_string(), vec![1_u8]),
                ("c2".to_string(), vec![2_u8])
            ]
        );
    }

    #[test]
    fn ignores_unrelated_entries() {
        let path = archive_with(vec![
            ("manifest.json", b"{}".to_vec()),
            ("corims/c1.cose", vec![1]),
        ]);
        let documents = read(&path).expect("read");
        assert_eq!(documents.len(), 1);
    }

    #[test]
    fn rejects_path_traversal() {
        assert!(!is_safe_relative(Path::new("../../evil.cose")));
        assert!(!is_safe_relative(Path::new("/etc/passwd")));
        assert!(is_safe_relative(Path::new("corims/c1.cose")));

        // The archive writer refuses traversal paths, so the header is built by
        // hand to exercise the reader's guard.
        let path = tempdir::temp_path("traversal");
        let file = File::create(&*path).expect("create");
        let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(1);
        header.set_mode(0o644);
        header.set_entry_type(tar::EntryType::Regular);
        if let Some(gnu) = header.as_gnu_mut() {
            let name = b"../../evil.cose";
            gnu.name[..name.len()].copy_from_slice(name);
        }
        header.set_cksum();
        builder.append(&header, &[1_u8][..]).expect("append");
        builder.finish().expect("finish");

        let error = read(&path).expect_err("traversal");
        assert!(matches!(error, Error::InvalidBundle(_)));
    }

    #[test]
    fn rejects_symlink_entry() {
        let path = tempdir::temp_path("symlink");
        let file = File::create(&*path).expect("create");
        let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(0);
        header.set_mode(0o777);
        header.set_entry_type(tar::EntryType::Symlink);
        if let Some(gnu) = header.as_gnu_mut() {
            let name = b"corims/c1.cose";
            gnu.name[..name.len()].copy_from_slice(name);
        }
        header.set_cksum();
        builder.append(&header, &[][..]).expect("append");
        builder.finish().expect("finish");

        let error = read(&path).expect_err("symlink");
        assert!(matches!(error, Error::InvalidBundle(_)));
    }

    #[test]
    fn rejects_oversized_entry() {
        let path = archive_with(vec![(
            "corims/big.cose",
            vec![0_u8; usize::try_from(MAX_ENTRY_BYTES).unwrap() + 1],
        )]);
        let error = read(&path).expect_err("oversized");
        assert!(matches!(error, Error::InvalidBundle(_)));
    }

    #[test]
    fn rejects_empty_archive() {
        let path = archive_with(vec![]);
        let error = read(&path).expect_err("empty");
        assert!(matches!(error, Error::InvalidBundle(_)));
    }

    mod tempdir {
        use std::path::{Path, PathBuf};
        use std::sync::atomic::{AtomicUsize, Ordering};

        static COUNTER: AtomicUsize = AtomicUsize::new(0);

        pub struct TempPath(PathBuf);

        impl std::ops::Deref for TempPath {
            type Target = Path;
            fn deref(&self) -> &Path {
                &self.0
            }
        }

        impl Drop for TempPath {
            fn drop(&mut self) {
                let _ = std::fs::remove_file(&self.0);
            }
        }

        pub fn temp_path(prefix: &str) -> TempPath {
            let index = COUNTER.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir()
                .join(format!("{prefix}-{}-{index}.tar.gz", std::process::id()));
            let _ = std::fs::remove_file(&path);
            TempPath(path)
        }

        pub struct TempDir(PathBuf);

        impl std::ops::Deref for TempDir {
            type Target = Path;
            fn deref(&self) -> &Path {
                &self.0
            }
        }

        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        pub fn temp_dir(prefix: &str) -> TempDir {
            let index = COUNTER.fetch_add(1, Ordering::SeqCst);
            let path =
                std::env::temp_dir().join(format!("{prefix}-{}-{index}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create dir");
            TempDir(path)
        }
    }
}
