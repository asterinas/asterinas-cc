//! Reference values: model, loading and source selection.

pub mod bundle;
pub mod corim;
pub mod rvs;

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::ear::EarDoc;
use crate::error::Error;
use crate::infravs::CollectedEar;
use crate::report::{CorimInfo, Diagnostic, Layer, MeasType};
use crate::tls::TlsPolicy;

/// One expected value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceEntry {
    /// Document the entry came from.
    pub corim_id: String,
    /// Class identifier of the environment.
    pub class_id: String,
    /// Measurement name shared with the verification items.
    pub meas_name: String,
    /// Kind of expected value.
    pub meas_type: MeasType,
    /// Normalised digest, lowercase hexadecimal without algorithm prefix.
    pub digest: Option<String>,
    /// Textual value for version entries.
    pub value: Option<String>,
    /// Lower bound for security version numbers.
    pub min_svn: Option<u64>,
    /// Primary measurement name when this entry is an alias.
    pub alias_of: Option<String>,
}

/// Reference entries the attestation result never reports.
///
/// InfraVS produces no verification item for the VMM version or the PCR
/// baseline, so a reference value carrying them would always be reported as a
/// missing verification item even though nothing is wrong with the machine.
/// Parsing keeps them; only the comparison and the reported entry count skip
/// them, so the ignore can be removed once the upstream gap is closed.
pub const EAR_ABSENT_BASELINE: &[(&str, &str)] =
    &[("platform", "hypercvm"), ("host", "pcr-baseline")];

/// Whether a measurement name is a known attestation-result-absent baseline item.
#[must_use]
pub fn is_ear_absent_baseline_name(layer: Layer, name: &str) -> bool {
    EAR_ABSENT_BASELINE
        .iter()
        .any(|(baseline_layer, measurement)| {
            *baseline_layer == layer.as_str() && *measurement == name
        })
}

/// Whether a reference entry is a known attestation-result-absent baseline item.
#[must_use]
pub fn is_ear_absent_baseline(layer: Layer, entry: &ReferenceEntry) -> bool {
    is_ear_absent_baseline_name(layer, &entry.meas_name)
}

/// Reference values of one layer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayerReference {
    /// Documents that contributed to this layer.
    pub corim_ids: Vec<String>,
    /// Expected values.
    pub entries: Vec<ReferenceEntry>,
    /// PCR hash algorithm recorded by the documents.
    pub pcr_algorithm: Option<String>,
    /// Container image digest recorded by the documents.
    pub image_digest: Option<String>,
    /// Whether debug must be disabled.
    pub require_debug_disabled: bool,
    /// Whether cryptographic verification must succeed.
    pub require_crypto_verified: bool,
}

/// A complete set of reference values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceSet {
    /// Acquisition mode.
    pub mode: String,
    /// Human readable source description.
    pub source: String,
    /// Whether a signature check was performed.
    pub verified: bool,
    /// Tenant the values belong to, when known.
    pub tenant_id: Option<String>,
    /// Layer keyed reference values.
    pub layers: BTreeMap<Layer, LayerReference>,
    /// Document provenance.
    pub corims: Vec<CorimInfo>,
    /// Non-fatal diagnostics gathered while loading.
    pub diagnostics: Vec<Diagnostic>,
}

impl ReferenceSet {
    /// Returns the entries of a layer.
    #[must_use]
    pub fn layer(&self, layer: Layer) -> Option<&LayerReference> {
        self.layers.get(&layer)
    }

    /// Narrows the set to the documents one attestation result recorded.
    ///
    /// A tenant holds documents for every application and every machine, so
    /// comparing one result against all of them reports the other applications
    /// as missing verification items. The recorded identifiers keep each hop
    /// scoped to its own documents. When a result records nothing, every loaded
    /// document is used and the fallback is reported as a diagnostic.
    #[must_use]
    pub fn for_hop(
        &self,
        recorded: &BTreeMap<Layer, Vec<String>>,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Self {
        let ids: Vec<&String> = recorded.values().flatten().collect();
        if ids.is_empty() {
            diagnostics.push(Diagnostic::info(
                "reference_metadata_missing",
                "attestation result records no reference value identifiers; every loaded document was used",
            ));
            return self.clone();
        }
        let mut selected = self.clone();
        for layer in selected.layers.values_mut() {
            layer
                .entries
                .retain(|entry| ids.iter().any(|id| **id == entry.corim_id));
            layer.corim_ids.retain(|id| ids.contains(&id));
            if layer.entries.is_empty() {
                layer.require_debug_disabled = false;
                layer.require_crypto_verified = false;
            }
        }
        selected
    }
}

/// Where reference values come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReferenceSource {
    /// A bundled archive containing signed reference value documents.
    Bundle {
        /// Archive path.
        path: PathBuf,
    },
    /// A directory of reference value documents.
    CorimDir {
        /// Directory path.
        dir: PathBuf,
    },
    /// An online service, queried with the identifiers recorded by the results.
    Rvs {
        /// Service base URL.
        base_url: String,
        /// Tenant identifier.
        tenant_id: String,
        /// Optional bearer credential.
        api_key: Option<String>,
        /// How the service certificate chain is trusted.
        tls: TlsPolicy,
    },
}

/// Documents acquired from one source, before parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcquiredDocuments {
    /// Acquisition mode.
    pub mode: String,
    /// Human readable source description.
    pub source: String,
    /// Tenant the values belong to, when known.
    pub tenant_id: Option<String>,
    /// Document identifier paired with its raw bytes.
    pub documents: Vec<(String, Vec<u8>)>,
}

/// Acquires reference value documents without parsing them.
///
/// `ears` is only consulted by [`ReferenceSource::Rvs`], which needs the
/// document identifiers recorded by the collected results. Callers that keep
/// the raw bytes as evidence use this together with [`parse_documents`], so
/// the archived documents reproduce the same set later.
///
/// # Errors
///
/// Returns an error when the container cannot be read, or when the online
/// service cannot be queried or records no identifiers to query.
pub fn acquire_documents(
    source: &ReferenceSource,
    ears: &[CollectedEar],
) -> Result<AcquiredDocuments, Error> {
    let (mode, label, tenant_id, documents) = match source {
        ReferenceSource::Bundle { path } => {
            let documents = bundle::read(path)?;
            (
                "bundle".to_string(),
                path.display().to_string(),
                None,
                documents,
            )
        }
        ReferenceSource::CorimDir { dir } => {
            let documents = bundle::read_dir(dir)?;
            (
                "corim_dir".to_string(),
                dir.display().to_string(),
                None,
                documents,
            )
        }
        ReferenceSource::Rvs {
            base_url,
            tenant_id,
            api_key,
            tls,
        } => {
            let ids = recorded_document_ids(ears);
            if ids.is_empty() {
                return Err(Error::InvalidResponse(
                    "collected results record no reference value identifiers".to_string(),
                ));
            }
            let documents = rvs::fetch(base_url, tenant_id, api_key.as_deref(), tls, &ids)?;
            (
                "rvs".to_string(),
                base_url.clone(),
                Some(tenant_id.clone()),
                documents,
            )
        }
    };
    Ok(AcquiredDocuments {
        mode,
        source: label,
        tenant_id,
        documents,
    })
}

/// Loads and classifies reference values.
///
/// # Errors
///
/// Returns an error when no reference value could be loaded at all. Individual
/// documents that fail to decode are reported as diagnostics and skipped.
pub fn load_references(
    source: &ReferenceSource,
    ears: &[CollectedEar],
) -> Result<ReferenceSet, Error> {
    let acquired = acquire_documents(source, ears)?;
    parse_documents(&acquired)
}

/// Parses acquired documents into a reference set.
///
/// # Errors
///
/// Returns an error when no document could be parsed at all. Individual
/// documents that fail to decode are reported as diagnostics and skipped.
pub fn parse_documents(acquired: &AcquiredDocuments) -> Result<ReferenceSet, Error> {
    let mut diagnostics = Vec::new();
    let mut layers: BTreeMap<Layer, LayerReference> = BTreeMap::new();
    let mut corims = Vec::new();
    let mut loaded = 0_usize;

    for (id, bytes) in &acquired.documents {
        match corim::parse_cose(bytes, Some(id)) {
            Ok(parsed) => {
                loaded += 1;
                let layer = layers.entry(parsed.layer).or_default();
                if !layer
                    .corim_ids
                    .iter()
                    .any(|existing| existing == &parsed.corim_id)
                {
                    layer.corim_ids.push(parsed.corim_id.clone());
                }
                layer.entries.extend(parsed.entries.iter().cloned());
                layer.require_debug_disabled |= parsed.require_debug_disabled;
                layer.require_crypto_verified |= parsed.require_crypto_verified;
                if layer.pcr_algorithm.is_none() {
                    layer.pcr_algorithm = parsed.pcr_algorithm;
                }
                if layer.image_digest.is_none() {
                    layer.image_digest = parsed.image_digest;
                }
                // The reported count is the number of comparable entries, so it
                // matches the rows the comparison produces for this document.
                let comparable = parsed
                    .entries
                    .iter()
                    .filter(|entry| !is_ear_absent_baseline(parsed.layer, entry))
                    .count();
                corims.push(CorimInfo {
                    corim_id: parsed.corim_id,
                    layer: parsed.layer,
                    entries: comparable,
                });
            }
            Err(error) => diagnostics.push(Diagnostic::warn(
                "reference_document_skipped",
                format!("{id}: {error}"),
            )),
        }
    }

    if loaded == 0 {
        return Err(Error::InvalidCorim(
            "no reference value document could be loaded".to_string(),
        ));
    }

    for layer in layers.values_mut() {
        layer.entries.sort_by(|left, right| {
            left.meas_name
                .cmp(&right.meas_name)
                .then_with(|| left.class_id.cmp(&right.class_id))
                .then_with(|| left.digest.cmp(&right.digest))
                .then_with(|| left.value.cmp(&right.value))
        });
        layer.entries.dedup();
        layer.corim_ids.sort();
        layer.corim_ids.dedup();
    }
    corims.sort_by(|left, right| {
        left.layer
            .cmp(&right.layer)
            .then_with(|| left.corim_id.cmp(&right.corim_id))
    });

    Ok(ReferenceSet {
        mode: acquired.mode.clone(),
        source: acquired.source.clone(),
        verified: false,
        tenant_id: acquired.tenant_id.clone(),
        layers,
        corims,
        diagnostics,
    })
}

/// Content digest of one reference document.
///
/// The digest identifies the document bytes, so the same document reached
/// through a bundle, a directory or the online service maps to one identity.
#[must_use]
pub fn document_digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(bytes))
}

/// Identity and comparable entry count of one raw reference document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentSummary {
    /// Content digest of the raw bytes.
    pub digest: String,
    /// Document identifier.
    pub corim_id: String,
    /// Layer the document belongs to, as its lowercase name.
    pub layer: String,
    /// Number of comparable entries, matching the reported document count.
    pub entries: usize,
}

/// Summarises one raw document without keeping the whole reference set.
///
/// Returns `None` when the document cannot be parsed. The entry count follows
/// the same rule as [`parse_documents`], so archived evidence reports the count
/// the comparison actually used instead of a second, drifting definition.
#[must_use]
pub fn summarise_document(id: &str, bytes: &[u8]) -> Option<DocumentSummary> {
    let parsed = corim::parse_cose(bytes, Some(id)).ok()?;
    let entries = parsed
        .entries
        .iter()
        .filter(|entry| !is_ear_absent_baseline(parsed.layer, entry))
        .count();
    Some(DocumentSummary {
        digest: document_digest(bytes),
        corim_id: parsed.corim_id,
        layer: parsed.layer.as_str().to_string(),
        entries,
    })
}

fn recorded_document_ids(ears: &[CollectedEar]) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for ear in ears {
        let Ok(doc) = EarDoc::parse_jwt(&ear.token) else {
            continue;
        };
        for layer in Layer::ALL {
            if let Some(list) = doc.claims().reference_corims.get(&layer) {
                for id in list {
                    if !ids.iter().any(|existing| existing == id) {
                        ids.push(id.clone());
                    }
                }
            }
        }
    }
    ids.sort();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use ciborium::value::{Integer, Value as Cbor};
    use coset::CborSerializable;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    fn cbor_text(value: &str) -> Cbor {
        Cbor::Text(value.to_string())
    }

    fn corim_payload(id: &str) -> Vec<u8> {
        let triple = Cbor::Array(vec![
            Cbor::Map(vec![(
                Cbor::Integer(Integer::from(0)),
                Cbor::Map(vec![
                    (Cbor::Integer(Integer::from(1)), cbor_text("hypercvm")),
                    (Cbor::Integer(Integer::from(2)), cbor_text("mrtd")),
                ]),
            )]),
            Cbor::Array(vec![Cbor::Map(vec![
                (Cbor::Integer(Integer::from(0)), cbor_text("mrtd")),
                (
                    Cbor::Integer(Integer::from(1)),
                    Cbor::Map(vec![(
                        Cbor::Integer(Integer::from(0)),
                        Cbor::Array(vec![Cbor::Array(vec![
                            Cbor::Integer(Integer::from(-16)),
                            Cbor::Bytes(vec![0xaa; 48]),
                        ])]),
                    )]),
                ),
            ])]),
        ]);
        let mid = Cbor::Map(vec![(
            Cbor::Integer(Integer::from(4)),
            Cbor::Map(vec![(
                Cbor::Integer(Integer::from(0)),
                Cbor::Array(vec![triple]),
            )]),
        )]);
        let mut mid_bytes = Vec::new();
        ciborium::into_writer(&mid, &mut mid_bytes).expect("encode mid");
        let root = Cbor::Map(vec![
            (Cbor::Integer(Integer::from(0)), cbor_text(id)),
            (
                Cbor::Integer(Integer::from(1)),
                Cbor::Array(vec![Cbor::Bytes(mid_bytes)]),
            ),
        ]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&root, &mut bytes).expect("encode");
        bytes
    }

    fn signed(id: &str) -> Vec<u8> {
        coset::CoseSign1Builder::new()
            .payload(corim_payload(id))
            .build()
            .to_vec()
            .expect("encode envelope")
    }

    fn ear_token(id: &str) -> String {
        use base64::Engine as _;
        let payload = serde_json::json!({
            "annotations": {
                "reference_metadata": {"platform": {"corim_id": id}}
            }
        });
        let encoded =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(payload.to_string().as_bytes());
        format!("h.{encoded}.s")
    }

    fn bundle_with(id: &str, bytes: &[u8]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "trace-recheck-{}-{}.tar.gz",
            std::process::id(),
            id
        ));
        let file = std::fs::File::create(&path).expect("create");
        let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut builder = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder
            .append_data(&mut header, format!("corims/{id}.cose"), bytes)
            .expect("append");
        builder.finish().expect("finish");
        path
    }

    fn serve(bytes: Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let addr = listener.local_addr().expect("addr");
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buffer = [0_u8; 2048];
                let _ = stream.read(&mut buffer);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    bytes.len()
                );
                let _ = stream.write_all(response.as_bytes());
                let _ = stream.write_all(&bytes);
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn online_and_offline_agree() {
        let id = "corim-shared";
        let bytes = signed(id);
        let path = bundle_with(id, &bytes);
        let offline =
            load_references(&ReferenceSource::Bundle { path: path.clone() }, &[]).expect("offline");
        let _ = std::fs::remove_file(path);

        let ears = vec![CollectedEar {
            attestation_id: "a1".to_string(),
            app_name: "tng".to_string(),
            created_at: "t".to_string(),
            token: ear_token(id),
        }];
        let online = load_references(
            &ReferenceSource::Rvs {
                base_url: serve(bytes),
                tenant_id: "tenant".to_string(),
                api_key: Some("key".to_string()),
                tls: TlsPolicy::System,
            },
            &ears,
        )
        .expect("online");

        assert_eq!(offline.layers, online.layers);
        assert_eq!(offline.corims.len(), online.corims.len());
        assert_eq!(offline.mode, "bundle");
        assert_eq!(online.mode, "rvs");
        assert_eq!(online.tenant_id.as_deref(), Some("tenant"));
    }

    #[test]
    fn recorded_ids_are_deduplicated() {
        let payload = serde_json::json!({
            "annotations": {
                "reference_metadata": {
                    "platform": {"corim_id": "p1"},
                    "host": {"corim_id": "h1"},
                    "application": {"corim_ids": ["p1", "a1"]}
                }
            }
        });
        let token = {
            use base64::Engine as _;
            let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(payload.to_string().as_bytes());
            format!("h.{encoded}.s")
        };
        let ears = vec![CollectedEar {
            attestation_id: "id".to_string(),
            app_name: "app".to_string(),
            created_at: "t".to_string(),
            token,
        }];
        assert_eq!(
            recorded_document_ids(&ears),
            vec!["a1".to_string(), "h1".to_string(), "p1".to_string()]
        );
    }

    fn two_app_set() -> ReferenceSet {
        let mut layers = BTreeMap::new();
        layers.insert(
            Layer::Application,
            LayerReference {
                corim_ids: vec!["gateway-doc".to_string(), "engine-doc".to_string()],
                entries: vec![
                    ReferenceEntry {
                        corim_id: "gateway-doc".to_string(),
                        class_id: "gateway//bin/tng".to_string(),
                        meas_name: "/bin/tng".to_string(),
                        meas_type: MeasType::Digest,
                        digest: Some("aa".to_string()),
                        value: None,
                        min_svn: None,
                        alias_of: None,
                    },
                    ReferenceEntry {
                        corim_id: "engine-doc".to_string(),
                        class_id: "engine//bin/vllm".to_string(),
                        meas_name: "/bin/vllm".to_string(),
                        meas_type: MeasType::Digest,
                        digest: Some("bb".to_string()),
                        value: None,
                        min_svn: None,
                        alias_of: None,
                    },
                ],
                ..LayerReference::default()
            },
        );
        ReferenceSet {
            mode: "rvs".to_string(),
            source: "test".to_string(),
            verified: false,
            tenant_id: None,
            layers,
            corims: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    #[test]
    fn keeps_only_the_documents_one_hop_recorded() {
        let set = two_app_set();
        let mut recorded = BTreeMap::new();
        recorded.insert(Layer::Application, vec!["engine-doc".to_string()]);
        let mut diagnostics = Vec::new();
        let selected = set.for_hop(&recorded, &mut diagnostics);
        let layer = selected.layer(Layer::Application).expect("application");
        assert_eq!(layer.entries.len(), 1);
        assert_eq!(layer.entries[0].corim_id, "engine-doc");
        assert_eq!(layer.corim_ids, vec!["engine-doc".to_string()]);
        assert!(diagnostics.is_empty());
    }

    #[test]
    fn falls_back_to_every_document_without_recorded_ids() {
        let set = two_app_set();
        let mut diagnostics = Vec::new();
        let selected = set.for_hop(&BTreeMap::new(), &mut diagnostics);
        let layer = selected.layer(Layer::Application).expect("application");
        assert_eq!(layer.entries.len(), 2);
        assert!(
            diagnostics
                .iter()
                .any(|item| item.code == "reference_metadata_missing")
        );
    }

    fn measurement(vendor: &str, name: &str, digest: &[u8]) -> Cbor {
        Cbor::Array(vec![
            Cbor::Map(vec![(
                Cbor::Integer(Integer::from(0)),
                Cbor::Map(vec![
                    (Cbor::Integer(Integer::from(1)), cbor_text(vendor)),
                    (Cbor::Integer(Integer::from(2)), cbor_text(name)),
                ]),
            )]),
            Cbor::Array(vec![Cbor::Map(vec![
                (Cbor::Integer(Integer::from(0)), cbor_text(name)),
                (
                    Cbor::Integer(Integer::from(1)),
                    Cbor::Map(vec![(
                        Cbor::Integer(Integer::from(0)),
                        Cbor::Array(vec![Cbor::Array(vec![
                            Cbor::Integer(Integer::from(-16)),
                            Cbor::Bytes(digest.to_vec()),
                        ])]),
                    )]),
                ),
            ])]),
        ])
    }

    fn signed_measurements(id: &str, triples: Vec<Cbor>) -> Vec<u8> {
        let mid = Cbor::Map(vec![(
            Cbor::Integer(Integer::from(4)),
            Cbor::Map(vec![(
                Cbor::Integer(Integer::from(0)),
                Cbor::Array(triples),
            )]),
        )]);
        let mut mid_bytes = Vec::new();
        ciborium::into_writer(&mid, &mut mid_bytes).expect("encode mid");
        let root = Cbor::Map(vec![
            (Cbor::Integer(Integer::from(0)), cbor_text(id)),
            (
                Cbor::Integer(Integer::from(1)),
                Cbor::Array(vec![Cbor::Bytes(mid_bytes)]),
            ),
        ]);
        let mut payload = Vec::new();
        ciborium::into_writer(&root, &mut payload).expect("encode payload");
        coset::CoseSign1Builder::new()
            .payload(payload)
            .build()
            .to_vec()
            .expect("encode envelope")
    }

    fn entry_named(name: &str) -> ReferenceEntry {
        ReferenceEntry {
            corim_id: "corim-1".to_string(),
            class_id: format!("hypercvm/{name}"),
            meas_name: name.to_string(),
            meas_type: MeasType::Digest,
            digest: Some("aa".to_string()),
            value: None,
            min_svn: None,
            alias_of: None,
        }
    }

    #[test]
    fn recognises_ear_absent_baseline() {
        assert!(is_ear_absent_baseline(
            Layer::Platform,
            &entry_named("hypercvm")
        ));
        assert!(is_ear_absent_baseline(
            Layer::Host,
            &entry_named("pcr-baseline")
        ));
        assert!(!is_ear_absent_baseline(
            Layer::Platform,
            &entry_named("mrtd")
        ));
        assert!(!is_ear_absent_baseline(Layer::Host, &entry_named("pcr_0")));
        // The name alone is not enough: the layer must match too.
        assert!(!is_ear_absent_baseline(
            Layer::Host,
            &entry_named("hypercvm")
        ));
        assert!(!is_ear_absent_baseline(
            Layer::Platform,
            &entry_named("pcr-baseline")
        ));
    }

    #[test]
    fn entry_count_skips_ear_absent_baseline() {
        let platform = signed_measurements(
            "doc-platform",
            vec![
                measurement("hypercvm", "mrtd", &[0xaa; 48]),
                measurement("hypercvm", "rtmr0", &[0xbb; 48]),
                measurement("hypercvm", "rtmr1", &[0xcc; 48]),
                measurement("hypercvm", "hypercvm", &[0xdd; 48]),
            ],
        );
        let path = bundle_with("doc-platform", &platform);
        let set =
            load_references(&ReferenceSource::Bundle { path: path.clone() }, &[]).expect("load");
        let _ = std::fs::remove_file(path);

        let layer = set.layer(Layer::Platform).expect("platform");
        assert_eq!(layer.entries.len(), 4);
        assert_eq!(set.corims.len(), 1);
        assert_eq!(set.corims[0].entries, 3);

        let mut triples = Vec::new();
        for index in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 12, 13] {
            triples.push(measurement(
                "00000000-0000-0000-0000-000000000000",
                &format!("pcr{index}:sm3_256"),
                &[0x11; 32],
            ));
        }
        triples.push(measurement(
            "00000000-0000-0000-0000-000000000000",
            "pcr-baseline",
            &[0x22; 32],
        ));
        let host = signed_measurements("doc-host", triples);
        let path = bundle_with("doc-host", &host);
        let set =
            load_references(&ReferenceSource::Bundle { path: path.clone() }, &[]).expect("load");
        let _ = std::fs::remove_file(path);

        let layer = set.layer(Layer::Host).expect("host");
        assert_eq!(layer.entries.len(), 13);
        assert_eq!(set.corims[0].entries, 12);
    }

    #[test]
    fn digest_identifies_document_bytes() {
        let digest = document_digest(b"one");
        assert_eq!(digest, document_digest(b"one"));
        assert_ne!(digest, document_digest(b"two"));
        assert_eq!(digest.len(), 64);
        assert!(
            digest
                .chars()
                .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
        );
    }

    #[test]
    fn acquired_documents_carry_their_source_metadata() {
        let platform = signed_measurements(
            "doc-meta",
            vec![measurement("hypercvm", "mrtd", &[0xaa; 48])],
        );
        let path = bundle_with("doc-meta", &platform);
        let acquired = acquire_documents(&ReferenceSource::Bundle { path: path.clone() }, &[])
            .expect("acquire");
        let _ = std::fs::remove_file(path);

        assert_eq!(acquired.mode, "bundle");
        assert!(acquired.source.contains("trace-recheck-"));
        assert!(acquired.source.ends_with("doc-meta.tar.gz"));
        assert_eq!(acquired.tenant_id, None);
        assert_eq!(acquired.documents.len(), 1);
        assert_eq!(acquired.documents[0].0, "doc-meta");
        assert_eq!(acquired.documents[0].1, platform);
    }

    #[test]
    fn parsing_archived_documents_needs_no_source() {
        let platform = signed_measurements(
            "doc-archived",
            vec![
                measurement("hypercvm", "mrtd", &[0xaa; 48]),
                measurement("hypercvm", "hypercvm", &[0xbb; 48]),
            ],
        );
        let path = bundle_with("doc-archived", &platform);
        let acquired = acquire_documents(&ReferenceSource::Bundle { path: path.clone() }, &[])
            .expect("acquire");
        // The archive is gone before parsing: replay must not touch the source again.
        let _ = std::fs::remove_file(path);

        let set = parse_documents(&acquired).expect("parse");
        assert_eq!(set.mode, "bundle");
        assert_eq!(set.corims.len(), 1);
        assert_eq!(set.corims[0].corim_id, "doc-archived");
        assert_eq!(set.corims[0].entries, 1);
        let layer = set.layer(Layer::Platform).expect("platform");
        assert_eq!(layer.entries.len(), 2);
    }

    #[test]
    fn parsing_reports_documents_that_fail_to_decode() {
        let platform = signed_measurements(
            "doc-partial",
            vec![measurement("hypercvm", "mrtd", &[0xaa; 48])],
        );
        let acquired = AcquiredDocuments {
            mode: "bundle".to_string(),
            source: "test".to_string(),
            tenant_id: None,
            documents: vec![
                ("doc-partial".to_string(), platform),
                ("doc-broken".to_string(), b"not cose".to_vec()),
            ],
        };

        let set = parse_documents(&acquired).expect("parse");
        assert_eq!(set.corims.len(), 1);
        assert!(
            set.diagnostics
                .iter()
                .any(|item| item.code == "reference_document_skipped")
        );
    }

    #[test]
    fn parsing_rejects_a_set_without_usable_documents() {
        let acquired = AcquiredDocuments {
            mode: "bundle".to_string(),
            source: "test".to_string(),
            tenant_id: None,
            documents: vec![("doc-broken".to_string(), b"not cose".to_vec())],
        };

        let error = parse_documents(&acquired).expect_err("no usable document");
        assert!(
            matches!(error, Error::InvalidCorim(_)),
            "unexpected: {error}"
        );
    }

    #[test]
    fn drops_layer_flags_when_no_document_survives() {
        let mut set = two_app_set();
        if let Some(layer) = set.layers.get_mut(&Layer::Application) {
            layer.require_debug_disabled = true;
        }
        let mut recorded = BTreeMap::new();
        recorded.insert(Layer::Application, vec!["unknown-doc".to_string()]);
        let mut diagnostics = Vec::new();
        let selected = set.for_hop(&recorded, &mut diagnostics);
        let layer = selected.layer(Layer::Application).expect("application");
        assert!(layer.entries.is_empty());
        assert!(!layer.require_debug_disabled);
    }
}
