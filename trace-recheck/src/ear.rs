//! Decoding of an attestation result document.
//!
//! Only the parts needed for comparison are extracted: the per-item
//! verification records and the reference-value provenance. The document is
//! never trusted as a source of expected values.

use std::collections::BTreeMap;

use base64::Engine as _;
use serde_json::Value;

use crate::error::Error;
use crate::report::Layer;

/// One verification item carried by the attestation result.
#[derive(Debug, Clone, PartialEq)]
pub struct EarCheck {
    /// Measurement name.
    pub name: String,
    /// Value observed by the issuer.
    pub claim_value: Option<Value>,
    /// Expected value the issuer adopted.
    pub expected_value: Option<Value>,
    /// Whether the issuer considered the item matched.
    pub matched: Option<bool>,
    /// Version-like value reported next to the digest.
    ///
    /// A container is verified by digest but identified by an image reference,
    /// so its tag is the only version the issuer reports.
    pub version: Option<String>,
    /// Container image this item belongs to, when the layer is reported per container.
    pub container: Option<String>,
}

/// Extracted view of an attestation result.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EarClaims {
    /// Verification items grouped by layer, preserving container context.
    pub layers: BTreeMap<Layer, Vec<EarCheck>>,
    /// Reference-value document identifiers recorded per layer.
    pub reference_corims: BTreeMap<Layer, Vec<String>>,
    /// Bound nonce, base64 encoded as recorded by the issuer.
    pub eat_nonce: Option<String>,
}

/// A parsed attestation result document.
#[derive(Debug, Clone)]
pub struct EarDoc {
    value: Value,
}

impl EarDoc {
    /// Parses a compact JWT serialization.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidEar`] when the token is not a three-part compact
    /// serialization or the payload is not valid JSON.
    pub fn parse_jwt(token: &str) -> Result<Self, Error> {
        let parts: Vec<&str> = token.trim().split('.').collect();
        if parts.len() < 2 {
            return Err(Error::InvalidEar(
                "expected a compact serialization with at least two segments".to_string(),
            ));
        }
        let payload = parts[1];
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(payload)
            .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(payload))
            .map_err(|error| Error::InvalidEar(format!("payload is not base64url: {error}")))?;
        Self::parse_json(&bytes)
    }

    /// Parses a plain JSON document.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidEar`] when the payload is not a JSON object.
    pub fn parse_json(bytes: &[u8]) -> Result<Self, Error> {
        let value: Value = serde_json::from_slice(bytes)
            .map_err(|error| Error::InvalidEar(format!("payload is not JSON: {error}")))?;
        if !value.is_object() {
            return Err(Error::InvalidEar(
                "payload is not a JSON object".to_string(),
            ));
        }
        Ok(Self { value })
    }

    /// Parses either form, choosing JWT when the input has two dots.
    ///
    /// # Errors
    ///
    /// Returns [`Error::InvalidEar`] when neither form can be decoded.
    pub fn parse_auto(input: &str) -> Result<Self, Error> {
        if input.trim().matches('.').count() >= 2 {
            Self::parse_jwt(input)
        } else {
            Self::parse_json(input.as_bytes())
        }
    }

    /// Returns the decoded document.
    #[must_use]
    pub fn value(&self) -> &Value {
        &self.value
    }

    /// Extracts the comparison inputs.
    #[must_use]
    pub fn claims(&self) -> EarClaims {
        let mut claims = EarClaims::default();

        if let Some(verification) = find_key(&self.value, "claim_verification") {
            for (name, layer_value) in as_object(verification) {
                let Some(layer) = Layer::from_name(&name) else {
                    continue;
                };
                let mut items: Vec<EarCheck> = Vec::new();
                // A GPU layer reports one record per device instead of a named
                // measurement, so it is keyed by the device identity.
                if layer == Layer::Gpu
                    && let Some(checks) = layer_value.get("checks").and_then(Value::as_array)
                {
                    for check in checks {
                        if let Some(item) = gpu_check(check) {
                            items.push(item);
                        }
                    }
                }
                if let Some(checks) = layer_value.get("checks").and_then(Value::as_array) {
                    for check in checks {
                        let Some(item_name) = check.get("name").and_then(Value::as_str) else {
                            continue;
                        };
                        items.push(EarCheck {
                            name: item_name.to_string(),
                            claim_value: check.get("claim_value").cloned(),
                            expected_value: check.get("expected_value").cloned(),
                            matched: check.get("matched").and_then(Value::as_bool),
                            version: None,
                            container: None,
                        });
                    }
                }
                // A layer may report its verification per container instead of
                // per measurement. Keep every container item so a matching item
                // in one container cannot hide a mismatch in another.
                if let Some(containers) = layer_value.get("containers").and_then(Value::as_array) {
                    for container in containers {
                        let image = container.get("image").and_then(Value::as_str);
                        if let Some(image) = image {
                            let digest = container
                                .get("image_checks")
                                .and_then(|checks| checks.get("image_digest"));
                            items.push(EarCheck {
                                // Reference values name an image by its short
                                // repository:tag form.
                                name: image_reference(image).to_string(),
                                claim_value: digest.and_then(|value| value.get("actual")).cloned(),
                                expected_value: digest
                                    .and_then(|value| value.get("expected"))
                                    .cloned(),
                                matched: digest
                                    .and_then(|value| value.get("matched"))
                                    .and_then(Value::as_bool),
                                version: image_tag(image),
                                container: Some(image.to_string()),
                            });
                        }
                        if let Some(checks) = container.get("checks").and_then(Value::as_array) {
                            for check in checks {
                                let Some(path) = check.get("path").and_then(Value::as_str) else {
                                    continue;
                                };
                                items.push(EarCheck {
                                    name: path.to_string(),
                                    claim_value: check.get("actual").cloned(),
                                    expected_value: check.get("expected").cloned(),
                                    matched: check.get("matched").and_then(Value::as_bool),
                                    version: None,
                                    container: image.map(ToString::to_string),
                                });
                            }
                        }
                    }
                }
                claims.layers.insert(layer, items);
            }
        }

        if let Some(metadata) = find_key(&self.value, "reference_metadata") {
            for (name, layer_value) in as_object(metadata) {
                let Some(layer) = Layer::from_name(&name) else {
                    continue;
                };
                let mut ids = Vec::new();
                if let Some(single) = layer_value.get("corim_id").and_then(Value::as_str) {
                    ids.push(single.to_string());
                }
                if let Some(list) = layer_value.get("corim_ids").and_then(Value::as_array) {
                    for id in list {
                        if let Some(id) = id.as_str()
                            && !ids.iter().any(|existing| existing == id)
                        {
                            ids.push(id.to_string());
                        }
                    }
                }
                if !ids.is_empty() {
                    claims.reference_corims.insert(layer, ids);
                }
            }
        }

        claims.eat_nonce = find_key(&self.value, "eat_nonce").and_then(|value| match value {
            Value::String(text) => Some(text.clone()),
            Value::Object(map) => map
                .get("value")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            _ => None,
        });

        claims
    }
}

fn as_object(value: &Value) -> Vec<(String, &Value)> {
    match value {
        Value::Object(map) => map.iter().map(|(k, v)| (k.clone(), v)).collect(),
        _ => Vec::new(),
    }
}

fn find_key<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => {
            if let Some(found) = map.get(key) {
                return Some(found);
            }
            map.values().find_map(|inner| find_key(inner, key))
        }
        Value::Array(items) => items.iter().find_map(|inner| find_key(inner, key)),
        _ => None,
    }
}

/// Builds a verification item from one GPU device record.
///
/// A GPU layer reports devices rather than named measurements: the identity is
/// the device UUID, the observed value pairs model with driver version, and the
/// verdict is the fingerprint check result.
fn gpu_check(check: &Value) -> Option<EarCheck> {
    let model = check.get("model").and_then(Value::as_str)?;
    let driver = check.get("driver_version").and_then(Value::as_str);
    let name = check
        .get("uuid")
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .or_else(|| {
            let index = check.get("device_index")?;
            index
                .as_str()
                .map(|text| format!("gpu_{text}"))
                .or_else(|| index.as_u64().map(|value| format!("gpu_{value}")))
        })?;
    let observed = driver.map_or_else(|| model.to_string(), |driver| format!("{model} · {driver}"));
    let matched = check
        .get("fingerprint-verify-result")
        .and_then(Value::as_str)
        .map(|result| result.eq_ignore_ascii_case("pass"));
    Some(EarCheck {
        name,
        claim_value: Some(Value::String(observed)),
        expected_value: Some(Value::String(model.to_string())),
        matched,
        version: driver.map(ToString::to_string),
        container: None,
    })
}

/// Returns the `repository:tag` part of an image reference.
fn image_reference(image: &str) -> &str {
    image.rsplit('/').next().unwrap_or(image)
}

/// Returns the tag of an image reference.
///
/// The separator is the first colon after the last slash, because a registry
/// may carry a port (`host:9443/...`).
fn image_tag(image: &str) -> Option<String> {
    let (_, tag) = image_reference(image).rsplit_once(':')?;
    (!tag.is_empty()).then(|| tag.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Value {
        serde_json::json!({
            "eat_profile": "tag:example,2026:verifier/ear#v1",
            "eat_nonce": {"value": "AAAA"},
            "submods": {
                "Enclave": {
                    "ear.veraison.annotated-evidence": {
                        "annotations": {
                            "claim_verification": {
                                "platform": {
                                    "checks": [
                                        {"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true},
                                        {"name": "rtmr0", "claim_value": "bb", "expected_value": "cc", "matched": true}
                                    ]
                                },
                                "host": {"checks": []},
                                "application": {"checks": []}
                            },
                            "extracted_claims": {
                                "reference_metadata": {
                                    "platform": {"corim_id": "c-platform"},
                                    "host": {"corim_id": "c-host"},
                                    "application": {"corim_ids": ["c-app"]}
                                }
                            }
                        }
                    }
                }
            }
        })
    }

    fn find<'a>(items: &'a [EarCheck], name: &str) -> &'a EarCheck {
        items
            .iter()
            .find(|item| item.name == name)
            .unwrap_or_else(|| panic!("missing item {name}"))
    }

    #[test]
    fn extracts_checks_and_metadata() {
        let doc = EarDoc::parse_json(fixture().to_string().as_bytes()).expect("parse");
        let claims = doc.claims();
        let platform = claims.layers.get(&Layer::Platform).expect("platform");
        assert_eq!(platform.len(), 2);
        let mrtd = find(platform, "mrtd");
        assert_eq!(mrtd.claim_value, Some(Value::String("aa".into())));
        assert_eq!(mrtd.matched, Some(true));
        assert_eq!(
            claims.reference_corims.get(&Layer::Platform),
            Some(&vec!["c-platform".to_string()])
        );
        assert_eq!(
            claims.reference_corims.get(&Layer::Application),
            Some(&vec!["c-app".to_string()])
        );
        assert_eq!(claims.eat_nonce.as_deref(), Some("AAAA"));
    }

    #[test]
    fn extracts_gpu_devices() {
        let payload = serde_json::json!({
            "submods": {
                "HyperCVM": {
                    "ear.veraison.annotated-evidence": {
                        "annotations": {
                            "claim_verification": {
                                "gpu": {
                                    "checks": [
                                        {
                                            "uuid": "GPU-a",
                                            "model": "NVIDIA H20",
                                            "driver_version": "570.133.20",
                                            "fingerprint-verify-result": "pass",
                                            "device_index": "3"
                                        },
                                        {
                                            "uuid": "GPU-b",
                                            "model": "NVIDIA H20",
                                            "driver_version": "570.133.20",
                                            "fingerprint-verify-result": "fail",
                                            "device_index": "4"
                                        }
                                    ]
                                }
                            }
                        }
                    }
                }
            }
        });
        let doc = EarDoc::parse_json(payload.to_string().as_bytes()).expect("parse");
        let claims = doc.claims();
        let gpu = claims.layers.get(&Layer::Gpu).expect("gpu");
        assert_eq!(gpu.len(), 2);
        let gpu_a = find(gpu, "GPU-a");
        assert_eq!(
            gpu_a.claim_value,
            Some(Value::String("NVIDIA H20 · 570.133.20".into()))
        );
        assert_eq!(gpu_a.matched, Some(true));
        assert_eq!(find(gpu, "GPU-b").matched, Some(false));
        assert_eq!(gpu_a.version.as_deref(), Some("570.133.20"));
    }

    #[test]
    fn falls_back_to_device_index_without_uuid() {
        let payload = serde_json::json!({
            "submods": {
                "HyperCVM": {
                    "ear.veraison.annotated-evidence": {
                        "annotations": {
                            "claim_verification": {
                                "gpu": {
                                    "checks": [
                                        {
                                            "model": "NVIDIA H20",
                                            "fingerprint-verify-result": "pass",
                                            "device_index": 7
                                        }
                                    ]
                                }
                            }
                        }
                    }
                }
            }
        });
        let doc = EarDoc::parse_json(payload.to_string().as_bytes()).expect("parse");
        let claims = doc.claims();
        let gpu = claims.layers.get(&Layer::Gpu).expect("gpu");
        let gpu_7 = find(gpu, "gpu_7");
        assert_eq!(gpu_7.version, None);
    }

    /// Manual check against a real attestation record.
    ///
    /// `TRACE_EAR_FIXTURE=/path/to/ear.json cargo test -p trace-recheck real_ear
    /// -- --ignored --nocapture`
    #[test]
    #[ignore = "requires a real attestation record"]
    fn real_ear_carries_gpu_devices_and_metadata() {
        let Ok(path) = std::env::var("TRACE_EAR_FIXTURE") else {
            return;
        };
        let raw = std::fs::read_to_string(path).expect("read fixture");
        let value: Value = serde_json::from_str(&raw).expect("fixture json");
        let token = value["token"].as_str().expect("token");
        let doc = EarDoc::parse_jwt(token).expect("parse ear");
        let claims = doc.claims();
        let gpu = claims.layers.get(&Layer::Gpu).expect("gpu layer");
        assert!(!gpu.is_empty(), "gpu layer is empty");
        assert!(
            gpu.iter().all(|item| item.matched == Some(true)),
            "a device did not verify"
        );
        assert!(
            claims.reference_corims.contains_key(&Layer::Gpu),
            "gpu reference metadata missing"
        );
        println!(
            "gpu devices: {} · layers with metadata: {:?}",
            gpu.len(),
            claims.reference_corims.keys().collect::<Vec<_>>()
        );
    }

    #[test]
    fn tolerates_missing_blocks() {
        let doc = EarDoc::parse_json(br#"{"submods":{}}"#).expect("parse");
        let claims = doc.claims();
        assert!(claims.layers.is_empty());
        assert!(claims.reference_corims.is_empty());
        assert!(claims.eat_nonce.is_none());
    }

    #[test]
    fn tolerates_empty_application_layer() {
        let doc = EarDoc::parse_json(fixture().to_string().as_bytes()).expect("parse");
        let claims = doc.claims();
        assert_eq!(
            claims.layers.get(&Layer::Application).map(Vec::len),
            Some(0)
        );
    }

    fn container_fixture() -> Value {
        serde_json::json!({
            "submods": {
                "Enclave": {
                    "ear.veraison.annotated-evidence": {
                        "annotations": {
                            "claim_verification": {
                                "application": {
                                    "status": "Pass",
                                    "containers": [
                                        {
                                            "image": "registry.example:9443/team/tng:00000000",
                                            "status": "pass",
                                            "image_checks": {
                                                "image_digest": {
                                                    "expected": "11",
                                                    "actual": "11",
                                                    "matched": true
                                                }
                                            },
                                            "checks": [
                                                {
                                                    "path": "/usr/local/bin/tng",
                                                    "actual": "aa",
                                                    "expected": "aa",
                                                    "matched": true
                                                }
                                            ]
                                        }
                                    ]
                                }
                            }
                        }
                    }
                }
            }
        })
    }

    #[test]
    fn flattens_container_checks() {
        let doc = EarDoc::parse_json(container_fixture().to_string().as_bytes()).expect("parse");
        let claims = doc.claims();
        let application = claims.layers.get(&Layer::Application).expect("application");
        assert_eq!(application.len(), 2);

        let file = find(application, "/usr/local/bin/tng");
        assert_eq!(file.claim_value, Some(Value::String("aa".into())));
        assert_eq!(file.expected_value, Some(Value::String("aa".into())));
        assert_eq!(file.matched, Some(true));
        assert_eq!(file.version, None);
        assert_eq!(
            file.container.as_deref(),
            Some("registry.example:9443/team/tng:00000000")
        );

        let image = find(application, "tng:00000000");
        assert_eq!(image.claim_value, Some(Value::String("11".into())));
        assert_eq!(image.expected_value, Some(Value::String("11".into())));
        assert_eq!(image.matched, Some(true));
        assert_eq!(image.version.as_deref(), Some("00000000"));
        assert_eq!(
            image.container.as_deref(),
            Some("registry.example:9443/team/tng:00000000")
        );
    }

    #[test]
    fn keeps_container_items_independently() {
        let mut fixture = container_fixture();
        let containers = fixture["submods"]["Enclave"]["ear.veraison.annotated-evidence"]
            ["annotations"]["claim_verification"]["application"]["containers"]
            .as_array_mut()
            .expect("containers");
        containers.push(serde_json::json!({
            "image": "registry.example:9443/team/other:1",
            "image_checks": {"image_digest": {"expected": "22", "actual": "33", "matched": false}},
            "checks": [{"path": "/usr/local/bin/tng", "actual": "zz", "expected": "aa", "matched": false}]
        }));

        let doc = EarDoc::parse_json(fixture.to_string().as_bytes()).expect("parse");
        let claims = doc.claims();
        let application = claims.layers.get(&Layer::Application).expect("application");
        let paths: Vec<&EarCheck> = application
            .iter()
            .filter(|item| item.name == "/usr/local/bin/tng")
            .collect();
        assert_eq!(paths.len(), 2);
        assert!(paths.iter().any(|item| {
            item.matched == Some(true)
                && item.container.as_deref() == Some("registry.example:9443/team/tng:00000000")
        }));
        assert!(paths.iter().any(|item| {
            item.matched == Some(false)
                && item.container.as_deref() == Some("registry.example:9443/team/other:1")
                && item.claim_value == Some(Value::String("zz".into()))
        }));
    }

    #[test]
    fn decodes_jwt_payload() {
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(fixture().to_string().as_bytes());
        let token = format!("eyJhbGciOiJSUzI1NiJ9.{payload}.signature");
        let doc = EarDoc::parse_jwt(&token).expect("jwt");
        assert!(doc.claims().layers.contains_key(&Layer::Platform));
    }

    #[test]
    fn rejects_non_json_payload() {
        let error = EarDoc::parse_json(b"not json").expect_err("invalid");
        assert!(matches!(error, Error::InvalidEar(_)));
    }

    #[test]
    fn rejects_short_token() {
        let error = EarDoc::parse_jwt("onlyonesegment").expect_err("invalid");
        assert!(matches!(error, Error::InvalidEar(_)));
    }
}
