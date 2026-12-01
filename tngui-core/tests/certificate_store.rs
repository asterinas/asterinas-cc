use std::fs;
use std::thread;

use tngui_core::certificates::{CertificateStore, MAX_CERTIFICATE_BYTES, inspect_certificate};

const DER: &[u8] = &[
    0x30, 0x18, 0x30, 0x0d, 0x02, 0x01, 0x01, 0x30, 0x00, 0x30, 0x00, 0x30, 0x00, 0x30, 0x00, 0x30,
    0x00, 0x30, 0x03, 0x06, 0x01, 0x2a, 0x03, 0x02, 0x00, 0x01,
];
const PEM: &str = "-----BEGIN CERTIFICATE-----\r\nMBgwDQIBATAAMAAwADAAMAAwAwYBKgMCAAE=\r\n-----END CERTIFICATE-----\r\n";

#[test]
fn retains_bytes_and_metadata_across_store_instances() {
    let profile = tempfile::tempdir().unwrap();
    let store = CertificateStore::new(profile.path());
    let original = "\u{feff}证书原文\r\n <script>literal</script>\r\n";
    let record = store
        .save(
            "../证书.custom",
            original.as_bytes(),
            Some(1_700_000_000_000),
        )
        .unwrap();
    let reopened = CertificateStore::new(profile.path());
    assert_eq!(reopened.list().unwrap(), [record.clone()]);
    assert_eq!(record.name, "../证书.custom");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let entry = profile.path().join("certificates").join(&record.id);
        assert_eq!(fs::metadata(entry).unwrap().permissions().mode() & 0o077, 0);
    }
    assert_eq!(record.imported_at, 1_700_000_000_000);
    assert_eq!(reopened.read(&record.id).unwrap(), original.as_bytes());
    assert_eq!(reopened.preview(&record.id).unwrap().text, original);
    assert!(reopened.read("../证书.custom").is_err());
}

#[test]
fn preserves_format_detection_and_content_based_deduplication() {
    let profile = tempfile::tempdir().unwrap();
    let store = CertificateStore::new(profile.path());
    let der = store.save("any-name", DER, None).unwrap();
    assert_eq!(der.format, "DER");
    let preview = store.preview(&der.id).unwrap();
    assert_eq!(preview.encoding, "pem");
    assert_eq!(preview.text, PEM.replace("\r\n", "\n"));
    assert!(
        store
            .save("renamed.pem", PEM.as_bytes(), None)
            .unwrap_err()
            .is_duplicate()
    );
    let bundle = store
        .save("chain.pem", (PEM.to_owned() + PEM).as_bytes(), Some(1))
        .unwrap();
    assert_eq!(bundle.format, "PEM");
    let bytes = [0, 255, 1];
    let arbitrary = store.save("arbitrary.data", &bytes, Some(2)).unwrap();
    assert_eq!(arbitrary.format, "DATA");
    assert_eq!(store.preview(&arbitrary.id).unwrap().text, "AP8B");
    assert!(
        store
            .save("renamed", &bytes, None)
            .unwrap_err()
            .is_duplicate()
    );
    assert!(store.save("arbitrary.data", &[0, 255, 2], Some(3)).is_ok());
    assert_eq!(store.list().unwrap().len(), 4);
}

#[test]
fn validates_size_and_ignores_unpublished_records() {
    let profile = tempfile::tempdir().unwrap();
    let store = CertificateStore::new(profile.path());
    assert!(store.save("empty", &[], None).is_err());
    assert!(
        store
            .save("over", &vec![0; MAX_CERTIFICATE_BYTES + 1], None)
            .is_err()
    );
    assert_eq!(
        inspect_certificate("max", &vec![0; MAX_CERTIFICATE_BYTES]).unwrap(),
        "二进制"
    );
    let staged = profile.path().join("certificates/.incoming-abandoned");
    fs::create_dir_all(&staged).unwrap();
    fs::write(staged.join("original"), b"not published yet").unwrap();
    assert!(store.list().unwrap().is_empty());
}

#[test]
fn concurrent_duplicate_import_only_publishes_one_record() {
    let profile = tempfile::tempdir().unwrap();
    let store = CertificateStore::new(profile.path());
    let outcomes = thread::scope(|scope| {
        let first = scope.spawn(|| store.save("first", DER, None));
        let second = scope.spawn(|| store.save("second", PEM.as_bytes(), None));
        [first.join().unwrap(), second.join().unwrap()]
    });
    assert_eq!(outcomes.iter().filter(|result| result.is_ok()).count(), 1);
    assert_eq!(
        outcomes
            .iter()
            .filter(|result| result.as_ref().is_err_and(|error| error.is_duplicate()))
            .count(),
        1
    );
    assert_eq!(store.list().unwrap().len(), 1);
}

#[test]
fn incomplete_or_changed_entries_are_not_confirmed_as_duplicates() {
    let profile = tempfile::tempdir().unwrap();
    let store = CertificateStore::new(profile.path());
    let saved = store.save("cert", DER, None).unwrap();
    let original = profile
        .path()
        .join("certificates")
        .join(&saved.id)
        .join("original");
    fs::remove_file(&original).unwrap();
    assert!(!store.save("same", DER, None).unwrap_err().is_duplicate());
    fs::write(&original, b"changed").unwrap();
    assert!(!store.save("same", DER, None).unwrap_err().is_duplicate());
}

#[test]
fn concurrent_manual_imports_of_different_certificates_only_save_one() {
    let profile = tempfile::tempdir().unwrap();
    let first_store = CertificateStore::new(profile.path());
    let second_store = CertificateStore::new(profile.path());

    let outcomes = thread::scope(|scope| {
        let first = scope.spawn(|| first_store.save("first", b"first", None));
        let second = scope.spawn(|| second_store.save("second", b"second", None));
        [first.join().unwrap(), second.join().unwrap()]
    });

    let saved: Vec<_> = outcomes
        .iter()
        .filter_map(|result| result.as_ref().ok())
        .collect();
    assert_eq!(saved.len(), 1);
    let reopened = CertificateStore::new(profile.path());
    assert_eq!(reopened.list().unwrap(), [saved[0].clone()]);
}
