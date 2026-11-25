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
    Duplicate,
    Storage(io::Error),
}

impl CertificateError {
    pub fn is_duplicate(&self) -> bool {
        matches!(self, Self::Duplicate)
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
            Self::Invalid(message) => f.write_str(message),
            Self::Duplicate => f.write_str("该证书已导入。"),
            Self::Storage(error) if error.kind() == io::ErrorKind::NotFound => {
                f.write_str("本地证书文件或记录不存在。")
            }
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

    pub fn list(&self) -> Result<Vec<CertificateRecord>, CertificateError> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut records = Vec::new();
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let Some(id) = name.to_str().filter(|id| valid_id(id)) else {
                continue;
            };
            if entry.file_type()?.is_dir() {
                records.push(read_record(&entry.path(), id)?);
            }
        }
        records.sort_by(|a, b| b.imported_at.cmp(&a.imported_at).then(a.id.cmp(&b.id)));
        Ok(records)
    }

    pub fn save(
        &self,
        name: &str,
        bytes: &[u8],
        imported_at: Option<i64>,
    ) -> Result<CertificateRecord, CertificateError> {
        let format = inspect_certificate(name, bytes)?;
        let id = certificate_id(bytes);
        let destination = self.root.join(&id);
        fs::create_dir_all(&self.root)?;
        let write_lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join(".write.lock"))?;
        write_lock.lock()?;

        if destination.is_dir() {
            return self.existing_record(&id);
        }
        // Legacy migration supplies the original timestamp to preserve existing records.
        if imported_at.is_none() && !self.list()?.is_empty() {
            return Err(CertificateError::Invalid("本机已导入证书，只能导入一份。"));
        }

        let mut staging = tempfile::Builder::new();
        staging.prefix(".incoming-");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            staging.permissions(fs::Permissions::from_mode(0o700));
        }
        let staged = staging.tempdir_in(&self.root)?;
        let record = CertificateRecord {
            id,
            name: name.to_owned(),
            format,
            imported_at: imported_at.unwrap_or_else(|| {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as i64
            }),
        };
        write_synced(&staged.path().join(ORIGINAL), bytes)?;
        let metadata = serde_json::to_vec(&record)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        write_synced(&staged.path().join(RECORD), &metadata)?;
        sync_directory(staged.path())?;
        // Publishing the populated directory commits both files. A concurrent copy of the
        // same content cannot replace a populated destination.
        match fs::rename(staged.path(), &destination) {
            Ok(()) => {
                let _ = staged.keep();
                self.sync_root()?;
                Ok(record)
            }
            Err(_) if destination.is_dir() => self.existing_record(&record.id),
            Err(error) => Err(error.into()),
        }
    }

    fn existing_record(&self, id: &str) -> Result<CertificateRecord, CertificateError> {
        read_record(&self.root.join(id), id)?;
        if certificate_id(&self.read(id)?) != id {
            return Err(CertificateError::Invalid("本地证书内容与记录不一致。"));
        }
        self.sync_root()?;
        Err(CertificateError::Duplicate)
    }

    fn sync_root(&self) -> io::Result<()> {
        sync_directory(&self.root)?;
        if let Some(parent) = self
            .root
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
        {
            sync_directory(parent)?;
        }
        Ok(())
    }

    pub fn read(&self, id: &str) -> Result<Vec<u8>, CertificateError> {
        if !valid_id(id) {
            return Err(CertificateError::Invalid("证书记录标识无效。"));
        }
        let entry = self.root.join(id);
        let original = entry.join(ORIGINAL);
        if !fs::symlink_metadata(&entry)?.is_dir() || !fs::symlink_metadata(&original)?.is_file() {
            return Err(CertificateError::Invalid("证书文件路径无效。"));
        }
        let mut bytes = Vec::new();
        File::open(original)?
            .take(MAX_CERTIFICATE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        validate_size(&bytes)?;
        Ok(bytes)
    }

    pub fn preview(&self, id: &str) -> Result<CertificatePreview, CertificateError> {
        let bytes = self.read(id)?;
        if is_der_certificate(&bytes) {
            let encoded = STANDARD.encode(&bytes);
            let mut text = format!("{PEM_BEGIN}\n");
            for line in encoded.as_bytes().chunks(64) {
                text.push_str(std::str::from_utf8(line).expect("base64 is ASCII"));
                text.push('\n');
            }
            text.push_str(PEM_END);
            text.push('\n');
            return Ok(CertificatePreview {
                encoding: "pem",
                text,
            });
        }
        Ok(match decode_text(&bytes) {
            Some(text) => CertificatePreview {
                encoding: "text",
                text: text.into_owned(),
            },
            None => CertificatePreview {
                encoding: "base64",
                text: STANDARD.encode(&bytes),
            },
        })
    }
}

fn read_record(directory: &Path, id: &str) -> Result<CertificateRecord, CertificateError> {
    let path = directory.join(RECORD);
    if !fs::symlink_metadata(&path)?.is_file() {
        return Err(CertificateError::Invalid("证书记录路径无效。"));
    }
    let record: CertificateRecord = serde_json::from_reader(File::open(path)?)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if record.id != id {
        return Err(CertificateError::Invalid("本地证书记录标识不一致。"));
    }
    Ok(record)
}

fn certificate_id(bytes: &[u8]) -> String {
    let canonical = decode_text(bytes).as_deref().and_then(der_from_pem);
    format!(
        "{:x}",
        Sha256::digest(canonical.as_deref().unwrap_or(bytes))
    )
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

fn valid_id(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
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
        [0xff, 0xfe, ..] if bytes.len() % 2 == 0 => Cow::Owned(
            String::from_utf16(
                &bytes
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect::<Vec<_>>(),
            )
            .ok()?,
        ),
        [0xfe, 0xff, ..] if bytes.len() % 2 == 0 => Cow::Owned(
            String::from_utf16(
                &bytes
                    .chunks_exact(2)
                    .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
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
