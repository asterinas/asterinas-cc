use std::borrow::Cow;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const MAX_CERTIFICATE_BYTES: usize = 1024 * 1024;
const ORIGINAL: &str = "original";
const RECORD: &str = "record.json";
const PEM_BEGIN: &str = "-----BEGIN CERTIFICATE-----";
const PEM_END: &str = "-----END CERTIFICATE-----";
const BAD_RECORD: &str = "证书导入记录不完整，请重新导入。";
const MISSING_ORIGINAL: &str = "证书文件缺失或不可读取，请重新导入。";
const CHANGED_ORIGINAL: &str = "证书内容已变更，请重新导入。";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CertificateRecord {
    pub id: String,
    pub name: String,
    pub format: String,
    pub imported_at: i64,
}

#[derive(Debug, Serialize)]
pub struct CertificatePreview {
    pub encoding: &'static str,
    pub text: String,
}

#[derive(Debug)]
pub enum CertificateError {
    Invalid(&'static str),
    Damaged(&'static str),
    Duplicate,
    Storage(io::Error),
}

impl CertificateError {
    pub fn is_duplicate(&self) -> bool {
        matches!(self, Self::Duplicate)
    }

    pub fn is_damaged(&self) -> bool {
        matches!(self, Self::Damaged(_))
    }
}

impl From<io::Error> for CertificateError {
    fn from(error: io::Error) -> Self {
        Self::Storage(error)
    }
}

impl std::fmt::Display for CertificateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message) | Self::Damaged(message) => f.write_str(message),
            Self::Duplicate => f.write_str("该证书已导入。"),
            Self::Storage(error) => write!(f, "无法访问本地证书存储（{error}）。"),
        }
    }
}

impl std::error::Error for CertificateError {}

pub struct CertificateStore {
    root: PathBuf,
}

impl CertificateStore {
    pub fn new(app_data: &Path) -> Self {
        Self {
            root: app_data.join("certificates"),
        }
    }

    fn slot(&self) -> PathBuf {
        self.root.join("cfca")
    }

    fn lock(&self) -> io::Result<File> {
        fs::create_dir_all(&self.root)?;
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join(".write.lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    fn current(&self) -> Result<Option<(CertificateRecord, Vec<u8>)>, CertificateError> {
        let slot = self.slot();
        match fs::symlink_metadata(&slot) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => return Err(CertificateError::Damaged(BAD_RECORD)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        }
        let original = read_slot_file(
            &slot.join(ORIGINAL),
            MAX_CERTIFICATE_BYTES,
            MISSING_ORIGINAL,
            CHANGED_ORIGINAL,
        )?;
        let metadata = read_slot_file(&slot.join(RECORD), 64 * 1024, BAD_RECORD, BAD_RECORD)?;
        let record: CertificateRecord =
            serde_json::from_slice(&metadata).map_err(|_| CertificateError::Damaged(BAD_RECORD))?;
        if !is_certificate_id(&record.id)
            || record.format.trim().is_empty()
            || record.name.trim().is_empty()
            || record.imported_at < 0
        {
            return Err(CertificateError::Damaged(BAD_RECORD));
        }
        if original.is_empty() || fingerprint(&original) != record.id {
            return Err(CertificateError::Damaged(CHANGED_ORIGINAL));
        }
        Ok(Some((record, original)))
    }

    pub fn list(&self) -> Result<Vec<CertificateRecord>, CertificateError> {
        let _lock = self.lock()?;
        Ok(self
            .current()?
            .map(|(record, _)| record)
            .into_iter()
            .collect())
    }

    pub fn save(&self, name: &str, bytes: &[u8]) -> Result<CertificateRecord, CertificateError> {
        if name.trim().is_empty() || name.len() > 1024 {
            return Err(CertificateError::Invalid("证书文件名无效，请重新选择。"));
        }
        let format = inspect_certificate(name, bytes)?;
        let _lock = self.lock()?;
        let damaged = match self.current() {
            Ok(Some((_, existing))) if certificate_id(&existing) == certificate_id(bytes) => {
                return Err(CertificateError::Duplicate);
            }
            Ok(Some(_)) => {
                return Err(CertificateError::Invalid(
                    "本机已导入证书，请先移除当前证书。",
                ));
            }
            Ok(None) => false,
            Err(error) if error.is_damaged() => true,
            Err(error) => return Err(error),
        };
        let record = CertificateRecord {
            id: fingerprint(bytes),
            name: name.to_owned(),
            format,
            imported_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64,
        };

        let staged = tempfile::Builder::new()
            .prefix(".incoming-")
            .tempdir_in(&self.root)?;
        write_synced(&staged.path().join(ORIGINAL), bytes)?;
        let metadata = serde_json::to_vec(&record).map_err(io::Error::other)?;
        write_synced(&staged.path().join(RECORD), &metadata)?;
        sync_directory(staged.path())?;

        let slot = self.slot();
        if damaged {
            let retired = tempfile::Builder::new()
                .prefix(".retired-")
                .tempdir_in(&self.root)?;
            let previous = retired.path().join("cfca");
            fs::rename(&slot, &previous)?;
            if let Err(error) = fs::rename(staged.path(), &slot) {
                if let Err(restore) = fs::rename(&previous, &slot) {
                    let _ = retired.keep();
                    return Err(io::Error::other(format!(
                        "发布证书失败（{error}），恢复旧记录失败（{restore}）"
                    ))
                    .into());
                }
                return Err(error.into());
            }
        } else {
            fs::rename(staged.path(), &slot)?;
        }
        let _ = staged.keep();
        sync_directory(&self.root)?;
        Ok(record)
    }

    pub fn remove(&self, id: &str) -> Result<(), CertificateError> {
        let _lock = self.lock()?;
        self.selected(id)?;
        let retired = tempfile::Builder::new()
            .prefix(".retired-")
            .tempdir_in(&self.root)?;
        fs::rename(self.slot(), retired.path().join("cfca"))?;
        sync_directory(&self.root)?;
        Ok(())
    }

    pub fn original_path(&self) -> Result<Option<PathBuf>, CertificateError> {
        let _lock = self.lock()?;
        if self.current()?.is_none() {
            return Ok(None);
        }
        Ok(Some(self.slot().join(ORIGINAL).canonicalize()?))
    }

    pub fn preview(&self, id: &str) -> Result<CertificatePreview, CertificateError> {
        let _lock = self.lock()?;
        let bytes = self.selected(id)?;
        if is_der_certificate(&bytes) {
            let mut pem = Vec::new();
            append_pem(&mut pem, &bytes);
            return Ok(CertificatePreview {
                encoding: "pem",
                text: String::from_utf8(pem).expect("PEM is ASCII"),
            });
        }
        Ok(match decode_text(&bytes) {
            Some(text) => CertificatePreview {
                encoding: "text",
                text: text.into_owned(),
            },
            None => CertificatePreview {
                encoding: "base64",
                text: STANDARD.encode(bytes),
            },
        })
    }

    fn selected(&self, id: &str) -> Result<Vec<u8>, CertificateError> {
        self.current()?
            .filter(|(record, _)| record.id == id)
            .map(|(_, pem)| pem)
            .ok_or(CertificateError::Invalid(
                "当前证书记录已变化，请重新打开页面。",
            ))
    }
}

fn read_slot_file(
    path: &Path,
    limit: usize,
    missing: &'static str,
    damaged: &'static str,
) -> Result<Vec<u8>, CertificateError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(CertificateError::Damaged(damaged)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Err(CertificateError::Damaged(missing));
        }
        Err(error) => return Err(error.into()),
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(CertificateError::Damaged(damaged));
    }
    Ok(bytes)
}

fn is_certificate_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn fingerprint(pem: &[u8]) -> String {
    format!("{:x}", Sha256::digest(pem))
}

fn certificate_id(bytes: &[u8]) -> String {
    let canonical = decode_text(bytes).as_deref().and_then(der_from_pem);
    fingerprint(canonical.as_deref().unwrap_or(bytes))
}

fn validate_size(bytes: &[u8]) -> Result<(), CertificateError> {
    if bytes.is_empty() {
        return Err(CertificateError::Invalid("文件为空，请重新选择。"));
    }
    if bytes.len() > MAX_CERTIFICATE_BYTES {
        return Err(CertificateError::Invalid(
            "单个文件不能超过 1 MiB，请重新选择。",
        ));
    }
    Ok(())
}

pub fn inspect_certificate(name: &str, bytes: &[u8]) -> Result<String, CertificateError> {
    validate_size(bytes)?;
    if is_der_certificate(bytes) {
        return Ok("DER".to_owned());
    }
    let text = decode_text(bytes);
    if text.as_deref().is_some_and(is_pem_text) {
        return Ok("PEM".to_owned());
    }
    let extension = name
        .rsplit_once('.')
        .map(|(_, extension)| extension)
        .filter(|extension| {
            (1..=12).contains(&extension.len())
                && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
        });
    Ok(match extension {
        Some(extension) => extension.to_ascii_uppercase(),
        None if text.is_some() => "文本".to_owned(),
        None => "二进制".to_owned(),
    })
}

fn decode_text(bytes: &[u8]) -> Option<Cow<'_, str>> {
    let text = match bytes {
        [0xff, 0xfe, ..] if bytes.len().is_multiple_of(2) => Cow::Owned(
            String::from_utf16(
                &bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_le_bytes(*pair))
                    .collect::<Vec<_>>(),
            )
            .ok()?,
        ),
        [0xfe, 0xff, ..] if bytes.len().is_multiple_of(2) => Cow::Owned(
            String::from_utf16(
                &bytes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_be_bytes(*pair))
                    .collect::<Vec<_>>(),
            )
            .ok()?,
        ),
        _ => Cow::Borrowed(std::str::from_utf8(bytes).ok()?),
    };
    (!text
        .bytes()
        .any(|byte| matches!(byte, 0..=8 | 14..=31 | 127)))
    .then_some(text)
}

fn is_pem_text(text: &str) -> bool {
    text.match_indices("-----BEGIN ")
        .find_map(|(start, marker)| {
            let rest = &text[start + marker.len()..];
            let (label, after_label) = rest.split_once("-----")?;
            let valid_label = (1..=64).contains(&label.len())
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b' ');
            valid_label.then_some((label, after_label))
        })
        .is_some_and(|(label, rest)| rest.contains(&format!("-----END {label}-----")))
}

fn der_from_pem(text: &str) -> Option<Vec<u8>> {
    let trimmed =
        text.trim_matches(|character: char| character.is_whitespace() || character == '\u{feff}');
    let payload = trimmed.strip_prefix(PEM_BEGIN)?.strip_suffix(PEM_END)?;
    let joined: String = payload
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    let decoded = STANDARD
        .decode(&joined)
        .or_else(|_| STANDARD_NO_PAD.decode(&joined))
        .ok()?;
    is_der_certificate(&decoded).then_some(decoded)
}

fn append_pem(pem: &mut Vec<u8>, der: &[u8]) {
    pem.extend_from_slice(PEM_BEGIN.as_bytes());
    pem.push(b'\n');
    for line in STANDARD.encode(der).as_bytes().chunks(64) {
        pem.extend_from_slice(line);
        pem.push(b'\n');
    }
    pem.extend_from_slice(PEM_END.as_bytes());
    pem.push(b'\n');
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

#[cfg(not(unix))]
fn sync_directory(_path: &Path) -> io::Result<()> {
    Ok(())
}

fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

// This identifies the same X.509 envelope as the previous UI. Trust validation belongs to TNG.
pub(crate) fn is_der_certificate(bytes: &[u8]) -> bool {
    let Some((0x30, envelope, end)) = field(bytes, 0, bytes.len()) else {
        return false;
    };
    if end != bytes.len() {
        return false;
    }
    let Some((0x30, mut offset, tbs_end)) = field(bytes, envelope, end) else {
        return false;
    };
    let Some((0x30, algorithm, algorithm_end)) = field(bytes, tbs_end, end) else {
        return false;
    };
    if !matches!(field(bytes, algorithm, algorithm_end), Some((0x06, _, _))) {
        return false;
    }
    let Some((0x03, signature, signature_end)) = field(bytes, algorithm_end, end) else {
        return false;
    };
    if signature == signature_end || signature_end != end {
        return false;
    }
    if let Some((0xa0, _, next)) = field(bytes, offset, tbs_end) {
        offset = next;
    }
    for tag in [0x02, 0x30, 0x30, 0x30, 0x30, 0x30] {
        match field(bytes, offset, tbs_end) {
            Some((actual, _, next)) if actual == tag => offset = next,
            _ => return false,
        }
    }
    true
}

fn field(bytes: &[u8], offset: usize, limit: usize) -> Option<(u8, usize, usize)> {
    let tag = *bytes.get(offset)?;
    let encoded = *bytes.get(offset + 1)?;
    let mut start = offset + 2;
    let length = if encoded < 0x80 {
        encoded as usize
    } else {
        let size = (encoded & 0x7f) as usize;
        if !(1..=4).contains(&size) || start + size > limit || *bytes.get(start)? == 0 {
            return None;
        }
        let mut length = 0usize;
        for byte in &bytes[start..start + size] {
            length = (length << 8) | usize::from(*byte);
        }
        if length < 0x80 {
            return None;
        }
        start += size;
        length
    };
    let end = start.checked_add(length)?;
    (end <= limit).then_some((tag, start, end))
}
