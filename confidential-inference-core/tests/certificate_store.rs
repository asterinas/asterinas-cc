use std::fs;
use std::thread;

use confidential_inference_core::certificates::CertificateStore;

const DER: &[u8] = &[
    0x30, 0x18, 0x30, 0x0d, 0x02, 0x01, 0x01, 0x30, 0x00, 0x30, 0x00, 0x30, 0x00, 0x30, 0x00, 0x30,
    0x00, 0x30, 0x03, 0x06, 0x01, 0x2a, 0x03, 0x02, 0x00, 0x01,
];
const PEM: &str = "-----BEGIN CERTIFICATE-----\r\nMBgwDQIBATAAMAAwADAAMAAwAwYBKgMCAAE=\r\n-----END CERTIFICATE-----\r\n";

#[test]
fn saves_the_original_and_metadata_and_previews_der_as_pem() {
    let profile = tempfile::tempdir().unwrap();
    let store = CertificateStore::new(profile.path());
    assert_eq!(store.original_path().unwrap(), None);
    let record = store.save("example.cer", DER).unwrap();
    let slot = profile.path().join("certificates/cfca");
    assert!(slot.join("record.json").is_file());
    let path = store.original_path().unwrap().unwrap();
    assert!(path.is_absolute());
    assert_eq!(path, slot.join("original").canonicalize().unwrap());
    assert_eq!(fs::read(&path).unwrap(), DER);
    assert_eq!(fs::read_dir(&slot).unwrap().count(), 2);
    assert_eq!(record.format, "DER");
    assert_eq!(
        store.preview(&record.id).unwrap().text,
        PEM.replace("\r\n", "\n")
    );
    assert_eq!(
        CertificateStore::new(profile.path()).list().unwrap(),
        std::slice::from_ref(&record)
    );
    fs::write(&path, b"modified").unwrap();
    assert!(store.original_path().unwrap_err().is_damaged());
}

#[test]
fn a_plain_text_file_can_be_saved_and_previewed() {
    let profile = tempfile::tempdir().unwrap();
    let store = CertificateStore::new(profile.path());
    let text = "plain text\r\n<script>literal</script>";
    let record = store.save("document.txt", text.as_bytes()).unwrap();
    assert_eq!(record.format, "TXT");
    assert_eq!(store.preview(&record.id).unwrap().text, text);
    assert_eq!(store.list().unwrap(), std::slice::from_ref(&record));
    store.remove(&record.id).unwrap();
    assert_eq!(store.original_path().unwrap(), None);
}

#[test]
fn recognizes_pem_content_in_a_txt_file() {
    let profile = tempfile::tempdir().unwrap();
    let store = CertificateStore::new(profile.path());
    let record = store.save("ca.txt", PEM.as_bytes()).unwrap();
    assert_eq!(record.format, "PEM");
    assert_eq!(store.preview(&record.id).unwrap().text, PEM);
}

#[test]
fn rejects_empty_and_over_one_mib_without_occupying_slot() {
    let profile = tempfile::tempdir().unwrap();
    let store = CertificateStore::new(profile.path());
    assert!(store.save("empty", b"").is_err());
    assert!(store.save("oversized", &vec![0; 1024 * 1024 + 1]).is_err());
    assert!(store.list().unwrap().is_empty());
}

#[test]
fn an_unrecognized_binary_is_imported_and_previewed_as_base64() {
    let profile = tempfile::tempdir().unwrap();
    let store = CertificateStore::new(profile.path());
    let record = store.save("unknown", &[0, 255, 1]).unwrap();
    let preview = store.preview(&record.id).unwrap();
    assert_eq!(record.format, "二进制");
    assert_eq!(preview.encoding, "base64");
    assert_eq!(preview.text, "AP8B");
}

#[test]
fn detects_each_incomplete_or_changed_record_and_allows_a_valid_reimport() {
    let profile = tempfile::tempdir().unwrap();
    let store = CertificateStore::new(profile.path());
    let mut other_der = DER.to_vec();
    *other_der.last_mut().unwrap() = 2;
    store.save("cert.pem", PEM.as_bytes()).unwrap();
    let path = profile.path().join("certificates/cfca/original");
    fs::remove_file(&path).unwrap();
    let error = store.list().unwrap_err();
    assert!(error.to_string().contains("证书文件缺失"));
    assert!(store.save("empty", b"").is_err());
    assert!(!path.exists());
    store.save("cert.pem", PEM.as_bytes()).unwrap();
    // Even an otherwise parseable PEM must match the importer's saved digest.
    fs::write(&path, PEM.replace("KgMCAAE=", "KgMCAAI=")).unwrap();
    assert!(
        store
            .list()
            .unwrap_err()
            .to_string()
            .contains("证书内容已变更")
    );
    store.save("new.cer", &other_der).unwrap();
    fs::write(path.with_file_name("record.json"), b"{").unwrap();
    assert!(
        store
            .list()
            .unwrap_err()
            .to_string()
            .contains("导入记录不完整")
    );
    let repaired = store.save("new.cer", &other_der).unwrap();
    assert_eq!(store.list().unwrap(), [repaired]);
}

#[test]
fn duplicate_detection_uses_certificate_content() {
    let profile = tempfile::tempdir().unwrap();
    let store = CertificateStore::new(profile.path());
    let record = store.save("a.cer", DER).unwrap();
    assert!(
        store
            .save("b.pem", PEM.as_bytes())
            .unwrap_err()
            .is_duplicate()
    );
    store.remove(&record.id).unwrap();
    assert!(store.list().unwrap().is_empty());
    assert_eq!(store.save("b.pem", PEM.as_bytes()).unwrap().name, "b.pem");
}

#[test]
fn keeps_all_certs_in_a_pem_bundle() {
    let profile = tempfile::tempdir().unwrap();
    let store = CertificateStore::new(profile.path());
    let bundle = PEM.repeat(2);
    let record = store.save("bundle.pem", bundle.as_bytes()).unwrap();
    assert_eq!(store.preview(&record.id).unwrap().text, bundle);
    assert_eq!(
        fs::read(profile.path().join("certificates/cfca/original")).unwrap(),
        bundle.as_bytes()
    );
}

#[test]
fn concurrent_imports_cannot_overwrite_the_existing_slot() {
    let profile = tempfile::tempdir().unwrap();
    let first_store = CertificateStore::new(profile.path());
    let second_store = CertificateStore::new(profile.path());
    let mut other_der = DER.to_vec();
    *other_der.last_mut().unwrap() = 2;
    let outcomes = thread::scope(|scope| {
        let first = scope.spawn(|| first_store.save("first", DER));
        let second = scope.spawn(|| second_store.save("second", &other_der));
        [first.join().unwrap(), second.join().unwrap()]
    });
    assert_eq!(outcomes.iter().filter(|result| result.is_ok()).count(), 1);
    let saved = outcomes.into_iter().find_map(Result::ok).unwrap();
    assert_eq!(first_store.list().unwrap(), [saved]);
}

#[test]
fn leaves_legacy_files_untouched_and_waits_for_an_explicit_import() {
    let profile = tempfile::tempdir().unwrap();
    let legacy = profile.path().join("certificates").join("a".repeat(64));
    fs::create_dir_all(&legacy).unwrap();
    fs::write(legacy.join("original"), b"legacy data").unwrap();
    let store = CertificateStore::new(profile.path());
    assert!(store.list().unwrap().is_empty());
    store.save("cert.cer", DER).unwrap();
    assert_eq!(fs::read(legacy.join("original")).unwrap(), b"legacy data");
}
