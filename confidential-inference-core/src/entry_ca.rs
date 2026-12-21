//! 本地管理 HTTPS 推理入口所用的自定义 CA。
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use base64::{Engine, engine::general_purpose::STANDARD};
use rustls_pki_types::CertificateDer;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::certificates::{MAX_CERTIFICATE_BYTES, is_der_certificate};

const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
const END: &str = "-----END CERTIFICATE-----";

#[derive(Serialize)]
pub struct ImportedEntryCa {
    pub id: String,
    pub name: String,
}

pub fn import_entry_ca(app_data: &Path, source: &Path) -> Result<ImportedEntryCa, String> {
    let bytes = read_certificate_file(source)?;
    let pem = normalize_pem(&bytes)?;
    let id = fingerprint(&pem);
    let path = entry_ca_path(app_data, &id);
    let directory = app_data.join("entry-cas");
    fs::create_dir_all(&directory).map_err(|error| format!("创建入口 CA 目录失败: {error}"))?;

    let mut file = tempfile::NamedTempFile::new_in(&directory)
        .map_err(|error| format!("保存入口 CA 失败: {error}"))?;
    file.write_all(&pem)
        .and_then(|()| file.as_file().sync_all())
        .map_err(|error| format!("保存入口 CA 失败: {error}"))?;
    file.persist(&path)
        .map_err(|error| format!("保存入口 CA 失败: {}", error.error))?;

    let name = source
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "入口 CA.pem".to_string());
    Ok(ImportedEntryCa { id, name })
}

fn validate_entry_ca_id(id: &str) -> Result<(), String> {
    if id.len() != 64
        || !id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err("自定义入口 CA 引用无效，请重新选择证书".to_string());
    }
    Ok(())
}

/// 删除不再被引用的受管入口 CA 文件；ID 非法返回错误，文件不存在视为成功（幂等）。
pub fn remove_entry_ca(app_data: &Path, id: &str) -> Result<(), String> {
    validate_entry_ca_id(id)?;
    match fs::remove_file(entry_ca_path(app_data, id)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("删除入口 CA 失败: {error}")),
    }
}

pub(crate) fn resolve_entry_ca(app_data: &Path, id: &str) -> Result<PathBuf, String> {
    validate_entry_ca_id(id)?;
    let path = entry_ca_path(app_data, id);
    let pem = read_certificate_file(&path)
        .map_err(|error| format!("{error}，请为当前 HTTPS 入口重新选择证书"))?;
    if fingerprint(&pem) != id {
        return Err("自定义入口 CA 文件已变化，请重新选择证书".to_string());
    }
    Ok(path)
}

fn fingerprint(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn entry_ca_path(app_data: &Path, id: &str) -> PathBuf {
    app_data.join("entry-cas").join(format!("{id}.pem"))
}

pub(crate) fn read_certificate_file(source: &Path) -> Result<Vec<u8>, String> {
    if !source.is_file() {
        return Err("入口 CA 文件不存在或无法读取".to_string());
    }
    let mut bytes = Vec::new();
    File::open(source)
        .and_then(|file| {
            file.take(MAX_CERTIFICATE_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|error| format!("读取入口 CA 失败: {error}"))?;
    if bytes.is_empty() || bytes.len() > MAX_CERTIFICATE_BYTES {
        return Err("入口 CA 文件为空或超过 1 MiB".to_string());
    }
    Ok(bytes)
}

/// 按 X.509 解析校验。
///
/// 刻意直接调用解析器，而不是通过构建 TLS 客户端间接校验：后者的严格度取决于平台
/// 后端（macOS 走 Security.framework 会拒绝非法证书，Linux 走 `RootCertStore::add`
/// 却会接受结构非法的 DER），同一份代码在不同平台会得出不同结论。
fn validate_x509(der: &[u8]) -> bool {
    let der = CertificateDer::from(der);
    webpki::EndEntityCert::try_from(&der).is_ok()
}

fn normalize_pem(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let invalid = || "请选择 X.509 PEM 或 DER 公开证书文件".to_string();
    if is_der_certificate(bytes) {
        if !validate_x509(bytes) {
            return Err(invalid());
        }
        let encoded = STANDARD.encode(bytes);
        let mut pem = format!("{BEGIN}\n").into_bytes();
        for line in encoded.as_bytes().chunks(64) {
            pem.extend_from_slice(line);
            pem.push(b'\n');
        }
        pem.extend_from_slice(format!("{END}\n").as_bytes());
        if pem.len() > MAX_CERTIFICATE_BYTES {
            return Err("转换后的入口 CA 超过 1 MiB".to_string());
        }
        return Ok(pem);
    }

    // Require certificate blocks only. PEM bundles may contain multiple public certificates.
    let mut remaining = std::str::from_utf8(bytes).map_err(|_| invalid())?.trim();
    while !remaining.is_empty() {
        let (body, rest) = remaining
            .strip_prefix(BEGIN)
            .and_then(|content| content.split_once(END))
            .ok_or_else(invalid)?;
        let encoded: Vec<_> = body
            .bytes()
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect();
        let der = STANDARD.decode(encoded).map_err(|_| invalid())?;
        if !is_der_certificate(&der) || !validate_x509(&der) {
            return Err(invalid());
        }
        remaining = rest.trim_start();
    }
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Err(invalid());
    }
    Ok(bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID_PEM: &str = "-----BEGIN CERTIFICATE-----\n\
MIIDKzCCAhOgAwIBAgIULf45dE67cB9lGal03+tdDzppMIcwDQYJKoZIhvcNAQEL\n\
BQAwGDEWMBQGA1UEAwwNY29uZi1pbmZlci5haTAeFw0yNjExMjAwOTA0MTFaFw0y\n\
OTAyMjIwOTA0MTFaMBgxFjAUBgNVBAMMDWNvbmYtaW5mZXIuYWkwggEiMA0GCSqG\n\
SIb3DQEBAQUAA4IBDwAwggEKAoIBAQCckrijUBh9cfZF1BaUGzGPA2DNG5NrH7yr\n\
Hn+8G8nd8J2UYt5jaRKHfSDt7RynM7Zj+WjDFr5ASiiAwh8wrOqzaF3YU7hvYDbV\n\
9RTD1DoO1dYIKgUuw7+nTLMlkQYjAMmXKik+M1bGCckMG6Ljhfb6+m6uuez4ZLtl\n\
/4LK2oM4zdwg0pCYz9I9G7JW7e+fURKi/nY5d3bNW+VXRkjf6P3P/Wi+980DIuXY\n\
UB6c1uS2woK2U/WV9bOmwZeh+Xt+3C1I8jHS2cHpoxCFcwwpx2tPNQMs3DaXKq1H\n\
uwo0qSVql3rNF2PkYctTNTycuN5kjfIHv1BtmG03XyePsu5asN/XAgMBAAGjbTBr\n\
MB0GA1UdDgQWBBRtmme4z9M23UB+cqZyfn2z9ylXEjAfBgNVHSMEGDAWgBRtmme4\n\
z9M23UB+cqZyfn2z9ylXEjAPBgNVHRMBAf8EBTADAQH/MBgGA1UdEQQRMA+CDWNv\n\
bmYtaW5mZXIuYWkwDQYJKoZIhvcNAQELBQADggEBAJr2CeprxwQLc6PrjxDsXnms\n\
5+samZq+keUdgLknbZKrMkXpAdK7GrvGm6Ke782I8QQxMNEJa5VcswDb2IPgYXLl\n\
bZfDS/yvFBvlm560fUQPuEfa8XrwPXHgM1XAJdzZf3dvtntpBG/St2BoGZpBW336\n\
0b85xlMYe40nIHkWYf+qtV842Sgg5EVDVI3K+te0D5Qmz75ET/9y6/QWxJHSIfCd\n\
rF6pfBnvxllYGufpoQ9DaDgnppnIk/ywJ2rSz/pe1CXpQay5F9rzh5BhPiNrGjhp\n\
m00UQ8jmzHk35V03Pyu0SIIO6/v2dwcPkD6sYBJkKAYKc45Ggqe9eS6Kp7ByZeY=\n\
-----END CERTIFICATE-----\n";

    const STRUCTURAL_DER_ONLY: &[u8] = &[
        0x30, 0x18, 0x30, 0x0d, 0x02, 0x01, 0x01, 0x30, 0x00, 0x30, 0x00, 0x30, 0x00, 0x30, 0x00,
        0x30, 0x00, 0x30, 0x03, 0x06, 0x01, 0x2a, 0x03, 0x02, 0x00, 0x01,
    ];

    #[test]
    fn import_rejects_certificate_envelope_that_tls_client_cannot_parse() {
        let profile = tempfile::tempdir().unwrap();
        let source = profile.path().join("invalid.der");
        fs::write(&source, STRUCTURAL_DER_ONLY).unwrap();

        let error = match import_entry_ca(profile.path(), &source) {
            Ok(_) => panic!("invalid certificate should not be imported"),
            Err(error) => error,
        };

        assert!(error.contains("X.509"), "error={error}");
        assert!(!profile.path().join("entry-cas").exists());
    }

    /// PEM 分支同样要按 X.509 解析校验，不能只靠结构检查放行。
    #[test]
    fn import_rejects_structural_der_wrapped_in_pem() {
        let profile = tempfile::tempdir().unwrap();
        let source = profile.path().join("invalid.pem");
        let body = STANDARD.encode(STRUCTURAL_DER_ONLY);
        fs::write(
            &source,
            format!("-----BEGIN CERTIFICATE-----\n{body}\n-----END CERTIFICATE-----\n"),
        )
        .unwrap();

        let error = match import_entry_ca(profile.path(), &source) {
            Ok(_) => panic!("invalid certificate should not be imported"),
            Err(error) => error,
        };

        assert!(error.contains("X.509"), "error={error}");
        assert!(!profile.path().join("entry-cas").exists());
    }

    #[test]
    fn imports_pem_and_der_to_the_same_managed_pem() {
        let profile = tempfile::tempdir().unwrap();
        let pem_source = profile.path().join("entry.crt");
        fs::write(&pem_source, VALID_PEM).unwrap();
        let pem = import_entry_ca(profile.path(), &pem_source).unwrap();
        assert_eq!(pem.name, "entry.crt");
        assert_eq!(
            resolve_entry_ca(profile.path(), &pem.id).unwrap(),
            entry_ca_path(profile.path(), &pem.id)
        );

        let payload: Vec<u8> = VALID_PEM
            .lines()
            .filter(|line| !line.starts_with("-----"))
            .flat_map(str::bytes)
            .collect();
        let der = STANDARD.decode(payload).unwrap();
        let der_source = profile.path().join("entry.der");
        fs::write(&der_source, der).unwrap();
        let imported_der = import_entry_ca(profile.path(), &der_source).unwrap();

        assert_eq!(imported_der.id, pem.id);
        assert_eq!(
            fs::read(entry_ca_path(profile.path(), &pem.id)).unwrap(),
            VALID_PEM.as_bytes()
        );
    }

    #[test]
    fn removes_managed_entry_ca_file_idempotently() {
        let profile = tempfile::tempdir().unwrap();
        let source = profile.path().join("entry.pem");
        fs::write(&source, VALID_PEM).unwrap();
        let imported = import_entry_ca(profile.path(), &source).unwrap();
        let path = entry_ca_path(profile.path(), &imported.id);
        assert!(path.exists());

        remove_entry_ca(profile.path(), &imported.id).unwrap();
        assert!(!path.exists());
        remove_entry_ca(profile.path(), &imported.id).unwrap();
    }

    #[test]
    fn remove_entry_ca_rejects_invalid_ids_without_touching_files() {
        let profile = tempfile::tempdir().unwrap();
        let source = profile.path().join("entry.pem");
        fs::write(&source, VALID_PEM).unwrap();
        let imported = import_entry_ca(profile.path(), &source).unwrap();
        let path = entry_ca_path(profile.path(), &imported.id);
        let uppercase = "A".repeat(64);
        let short = "a".repeat(63);
        for bad in ["../bad", "", uppercase.as_str(), short.as_str()] {
            assert!(remove_entry_ca(profile.path(), bad).is_err(), "id={bad}");
        }
        assert!(path.exists());
    }

    #[test]
    fn remove_entry_ca_reports_io_failure() {
        let profile = tempfile::tempdir().unwrap();
        let id = "a".repeat(64);
        let path = entry_ca_path(profile.path(), &id);
        fs::create_dir_all(&path).unwrap();
        let error = remove_entry_ca(profile.path(), &id).unwrap_err();
        assert!(error.contains("删除入口 CA 失败"), "error={error}");
    }

    #[test]
    fn resolve_rejects_invalid_missing_and_changed_references() {
        let profile = tempfile::tempdir().unwrap();
        assert!(resolve_entry_ca(profile.path(), "../bad").is_err());
        assert!(
            resolve_entry_ca(profile.path(), &"a".repeat(64))
                .unwrap_err()
                .contains("重新选择")
        );

        let source = profile.path().join("entry.pem");
        fs::write(&source, VALID_PEM).unwrap();
        let imported = import_entry_ca(profile.path(), &source).unwrap();
        fs::write(entry_ca_path(profile.path(), &imported.id), b"changed").unwrap();
        assert!(
            resolve_entry_ca(profile.path(), &imported.id)
                .unwrap_err()
                .contains("变化")
        );
    }
}
