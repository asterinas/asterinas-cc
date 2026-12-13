//! Minimal reader for reference value documents.
//!
//! Only the reference-triple subset is decoded, and only the four layers this
//! client compares are classified. Signature verification is out of scope: the
//! envelope is unwrapped, not verified.

use ciborium::value::Value as Cbor;
use coset::{CborSerializable, CoseSign1};

use crate::error::Error;
use crate::report::{Layer, MeasType};

use super::ReferenceEntry;

/// Maximum accepted size of a single reference value document.
pub const MAX_DOCUMENT_BYTES: usize = 64 * 1024 * 1024;
const MAX_CBOR_DEPTH: usize = 32;
const MAX_CBOR_ITEMS: usize = 200_000;
/// Text longer than this is opaque evidence rather than a version string.
const OPAQUE_TEXT_LIMIT: usize = 128;

/// A reference value document that has been decoded and classified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedCorim {
    /// Document identifier used for provenance.
    pub corim_id: String,
    /// Classified layer.
    pub layer: Layer,
    /// Reference entries.
    pub entries: Vec<ReferenceEntry>,
    /// Whether the document requires debug to be disabled.
    pub require_debug_disabled: bool,
    /// Whether the document requires cryptographic verification to succeed.
    pub require_crypto_verified: bool,
    /// PCR hash algorithm recorded by the document.
    pub pcr_algorithm: Option<String>,
    /// Container image digest recorded by the document.
    pub image_digest: Option<String>,
}

/// Decodes a signed envelope and reads the reference values it carries.
///
/// # Errors
///
/// Returns [`Error::InvalidCorim`] when the envelope or the payload cannot be
/// decoded, when limits are exceeded, or when the layer cannot be determined.
pub fn parse_cose(bytes: &[u8], corim_id_hint: Option<&str>) -> Result<ParsedCorim, Error> {
    if bytes.len() > MAX_DOCUMENT_BYTES {
        return Err(Error::InvalidCorim(
            "document exceeds the size limit".to_string(),
        ));
    }
    let sign1 = CoseSign1::from_slice(strip_cose_sign1_tag(bytes))
        .map_err(|error| Error::InvalidCorim(format!("envelope is not COSE_Sign1: {error}")))?;
    let payload = sign1
        .payload
        .ok_or_else(|| Error::InvalidCorim("envelope carries no payload".to_string()))?;
    parse_cbor(&payload, corim_id_hint)
}

/// Removes the optional COSE_Sign1 CBOR tag before decoding.
///
/// RFC 9052 tags a `COSE_Sign1` structure with 18, and online services emit the
/// tagged form, while `coset` only accepts the untagged array. Both forms carry
/// the same structure, so a leading tag is simply dropped.
fn strip_cose_sign1_tag(bytes: &[u8]) -> &[u8] {
    match bytes {
        [0xD2, rest @ ..] => rest,
        other => other,
    }
}

/// Reads reference values from a decoded payload.
///
/// # Errors
///
/// Returns [`Error::InvalidCorim`] when the payload cannot be decoded, when
/// limits are exceeded, or when the layer cannot be determined.
pub fn parse_cbor(payload: &[u8], corim_id_hint: Option<&str>) -> Result<ParsedCorim, Error> {
    if payload.len() > MAX_DOCUMENT_BYTES {
        return Err(Error::InvalidCorim(
            "payload exceeds the size limit".to_string(),
        ));
    }
    let value: Cbor = ciborium::from_reader(payload)
        .map_err(|error| Error::InvalidCorim(format!("payload is not CBOR: {error}")))?;
    check_limits(&value, 0)?;

    let value = unwrap_tag(value, 501);
    let map = value
        .as_map()
        .ok_or_else(|| Error::InvalidCorim("root is not a map".to_string()))?;

    let payload_id = map_get(map, 0).and_then(Cbor::as_text).map(str::to_string);
    let corim_id = corim_id_hint
        .map(str::to_string)
        .or(payload_id)
        .ok_or_else(|| Error::InvalidCorim("document has no identifier".to_string()))?;

    let tags = map_get(map, 1)
        .and_then(Cbor::as_array)
        .ok_or_else(|| Error::InvalidCorim("document has no tags array".to_string()))?;

    let mut triples = Vec::new();
    for tag in tags {
        let mid = unwrap_tag(tag.clone(), 506);
        let mid = match mid {
            Cbor::Bytes(bytes) => ciborium::from_reader(bytes.as_slice()).map_err(|error| {
                Error::InvalidCorim(format!("tag payload is not CBOR: {error}"))
            })?,
            other => other,
        };
        let Some(mid_map) = mid.as_map() else {
            continue;
        };
        let Some(triples_map) = map_get(mid_map, 4).and_then(Cbor::as_map) else {
            continue;
        };
        let Some(reference) = map_get(triples_map, 0).and_then(Cbor::as_array) else {
            continue;
        };
        for triple in reference {
            triples.extend(read_triple(triple));
        }
    }

    build(corim_id, triples)
}

#[derive(Debug, Default, Clone)]
struct RawTriple {
    vendor: String,
    model: String,
    layer_index: Option<u32>,
    alias_of: Option<String>,
    digests: Vec<String>,
    text: Option<String>,
    version: Option<String>,
    svn: Option<(u64, Option<u64>)>,
}

fn read_alias(value: &Cbor) -> Option<String> {
    let map = value.as_map()?;
    let mut role = None;
    let mut alias_of = None;
    for (key, value) in map {
        match (key.as_text(), value.as_text()) {
            (Some("role"), Some(text)) => role = Some(text.to_string()),
            (Some("alias_of"), Some(text)) => alias_of = Some(text.to_string()),
            _ => {}
        }
    }
    if role.as_deref() == Some("alias") {
        alias_of
    } else {
        None
    }
}

fn read_triple(triple: &Cbor) -> Vec<RawTriple> {
    let Some(items) = triple.as_array() else {
        return Vec::new();
    };
    if items.len() < 2 {
        return Vec::new();
    }
    let Some(env) = items[0].as_map() else {
        return Vec::new();
    };
    let Some(class) = map_get(env, 0).and_then(Cbor::as_map) else {
        return Vec::new();
    };

    let base = RawTriple {
        vendor: map_get(class, 1)
            .and_then(Cbor::as_text)
            .unwrap_or_default()
            .to_string(),
        model: map_get(class, 2)
            .and_then(Cbor::as_text)
            .unwrap_or_default()
            .to_string(),
        layer_index: map_get(class, 3)
            .and_then(Cbor::as_integer)
            .and_then(|value| u32::try_from(i128::from(value)).ok()),
        alias_of: map_get(class, 0).and_then(read_alias),
        ..RawTriple::default()
    };

    let Some(measurements) = items[1].as_array() else {
        return vec![base];
    };

    let mut out = Vec::new();
    for measurement in measurements {
        let Some(meas_map) = measurement.as_map() else {
            continue;
        };
        let Some(values) = map_get(meas_map, 1).and_then(Cbor::as_map) else {
            continue;
        };

        match map_get(values, 0) {
            Some(Cbor::Array(digests)) => {
                for digest in digests {
                    if let Some(hex) = read_digest(digest) {
                        let mut candidate = base.clone();
                        candidate.digests.push(hex);
                        out.push(candidate);
                    }
                }
            }
            Some(Cbor::Text(text)) => {
                let mut candidate = base.clone();
                candidate.text = Some(text.clone());
                out.push(candidate);
            }
            Some(Cbor::Map(map)) => {
                if let Some(text) = map_get(map, 0).and_then(Cbor::as_text) {
                    let mut candidate = base.clone();
                    candidate.text = Some(text.to_string());
                    out.push(candidate);
                }
            }
            _ => {}
        }

        if let Some(raw) = map_get(values, 2) {
            for hex in read_raw_digests(raw) {
                let mut candidate = base.clone();
                candidate.digests.push(hex);
                out.push(candidate);
            }
        }
        if let Some(version) = map_get(values, 6).and_then(read_text) {
            let mut candidate = base.clone();
            candidate.version = Some(version);
            out.push(candidate);
        }
        if let Some(svn) = map_get(values, 7).and_then(Cbor::as_integer)
            && let Ok(svn) = u64::try_from(i128::from(svn))
        {
            let min_svn = map_get(values, 8)
                .and_then(Cbor::as_integer)
                .and_then(|value| u64::try_from(i128::from(value)).ok());
            let mut candidate = base.clone();
            candidate.svn = Some((svn, min_svn));
            out.push(candidate);
        }
    }
    out
}

fn read_digest(value: &Cbor) -> Option<String> {
    match value {
        Cbor::Array(items) if items.len() >= 2 => match &items[1] {
            Cbor::Bytes(bytes) => Some(hex::encode(bytes)),
            Cbor::Text(text) => Some(normalise_digest_text(text)),
            _ => None,
        },
        Cbor::Text(text) => Some(normalise_digest_text(text)),
        Cbor::Bytes(bytes) => Some(hex::encode(bytes)),
        _ => None,
    }
}

fn read_raw_digests(value: &Cbor) -> Vec<String> {
    let mut out = Vec::new();
    match value {
        Cbor::Array(items) => {
            if items.len() >= 2
                && let Some(hex) = read_raw_pair(&items[0], &items[1])
            {
                out.push(hex);
                return out;
            }
            for item in items {
                if let Cbor::Array(pair) = item
                    && let (Some(kind), Some(raw)) = (pair.first(), pair.get(1))
                    && let Some(hex) = read_raw_pair(kind, raw)
                {
                    out.push(hex);
                }
            }
        }
        Cbor::Text(text) => {
            let hex = normalise_digest_text(text);
            if !hex.is_empty() {
                out.push(hex);
            }
        }
        Cbor::Bytes(bytes) if plausible_len(bytes.len()) => out.push(hex::encode(bytes)),
        _ => {}
    }
    out
}

fn read_raw_pair(kind: &Cbor, raw: &Cbor) -> Option<String> {
    kind.as_integer()?;
    let bytes = match raw {
        Cbor::Bytes(bytes) => bytes.clone(),
        Cbor::Text(text) => text.as_bytes().to_vec(),
        _ => return None,
    };
    if plausible_len(bytes.len()) {
        Some(hex::encode(bytes))
    } else {
        None
    }
}

fn plausible_len(len: usize) -> bool {
    matches!(len, 32 | 48 | 64)
}

fn read_text(value: &Cbor) -> Option<String> {
    match value {
        Cbor::Text(text) => Some(text.clone()),
        Cbor::Map(map) => map_get(map, 0).and_then(Cbor::as_text).map(str::to_string),
        _ => None,
    }
}

/// Normalises a digest written as `alg;base64`, `alg:hex` or plain hex.
fn normalise_digest_text(text: &str) -> String {
    let trimmed = text.trim();
    if let Some((_, payload)) = trimmed.split_once(';') {
        return decode_base64(payload).unwrap_or_default();
    }
    if let Some((_, payload)) = trimmed.rsplit_once(':') {
        return normalise_hex(payload);
    }
    if is_hex(trimmed) {
        return trimmed.to_ascii_lowercase();
    }
    decode_base64(trimmed).unwrap_or_default()
}

fn decode_base64(payload: &str) -> Option<String> {
    use base64::Engine as _;
    let payload = payload.trim();
    if payload.is_empty() {
        return None;
    }
    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(payload) {
        return Some(hex::encode(bytes));
    }
    if let Ok(bytes) = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload) {
        return Some(hex::encode(bytes));
    }
    None
}

fn normalise_hex(payload: &str) -> String {
    let payload = payload.trim().trim_start_matches("0x");
    if is_hex(payload) {
        payload.to_ascii_lowercase()
    } else {
        decode_base64(payload).unwrap_or_default()
    }
}

fn is_hex(payload: &str) -> bool {
    !payload.is_empty()
        && payload.len().is_multiple_of(2)
        && payload.chars().all(|ch| ch.is_ascii_hexdigit())
}

fn build(corim_id: String, triples: Vec<RawTriple>) -> Result<ParsedCorim, Error> {
    if triples.is_empty() {
        return Err(Error::InvalidCorim(format!(
            "document {corim_id} has no reference triples"
        )));
    }

    let class_ids: Vec<String> = triples
        .iter()
        .map(class_id)
        .filter(|id| !id.is_empty())
        .collect();
    let names: Vec<String> = triples
        .iter()
        .filter_map(|triple| triple.digests.first().map(|_| raw_name(triple)))
        .collect();
    let layer = classify(&class_ids, &names).ok_or_else(|| {
        Error::InvalidCorim(format!(
            "cannot determine layer from class ids {class_ids:?}"
        ))
    })?;

    let mut entries = Vec::new();
    let mut require_debug_disabled = false;
    let mut require_crypto_verified = false;
    let mut pcr_algorithm = None;
    let mut image_digest = None;

    for triple in &triples {
        let class = class_id(triple);
        if class.is_empty() {
            continue;
        }
        if let Some(algorithm) = pcr_algorithm_of(&class) {
            pcr_algorithm = Some(algorithm);
        }
        let name = measurement_name(&class, layer);

        if is_security_flag(&name)
            && let Some(text) = &triple.text
        {
            let enabled = matches!(
                text.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "yes" | "required"
            );
            if name == "require_debug_disabled" {
                require_debug_disabled = enabled;
            } else {
                require_crypto_verified = enabled;
            }
            continue;
        }

        for digest in &triple.digests {
            entries.push(ReferenceEntry {
                corim_id: corim_id.clone(),
                class_id: class.clone(),
                meas_name: name.clone(),
                meas_type: MeasType::Digest,
                digest: Some(digest.clone()),
                value: None,
                min_svn: None,
                alias_of: triple.alias_of.clone(),
            });
        }
        if let Some(text) = &triple.text {
            let hex = normalise_digest_text(text);
            if layer == Layer::Application && triple.layer_index == Some(0) && !hex.is_empty() {
                image_digest = Some(hex);
            } else if hex.is_empty() && text.len() > OPAQUE_TEXT_LIMIT {
                // A long non-hex blob is opaque evidence, such as a GPU
                // fingerprint, and cannot be compared offline.
                entries.push(ReferenceEntry {
                    corim_id: corim_id.clone(),
                    class_id: class.clone(),
                    meas_name: name.clone(),
                    meas_type: MeasType::Opaque,
                    digest: None,
                    value: None,
                    min_svn: None,
                    alias_of: triple.alias_of.clone(),
                });
            } else if hex.is_empty() {
                entries.push(ReferenceEntry {
                    corim_id: corim_id.clone(),
                    class_id: class.clone(),
                    meas_name: name.clone(),
                    meas_type: MeasType::Version,
                    digest: None,
                    value: Some(text.clone()),
                    min_svn: None,
                    alias_of: triple.alias_of.clone(),
                });
            } else {
                entries.push(ReferenceEntry {
                    corim_id: corim_id.clone(),
                    class_id: class.clone(),
                    meas_name: name.clone(),
                    meas_type: MeasType::Digest,
                    digest: Some(hex),
                    value: None,
                    min_svn: None,
                    alias_of: triple.alias_of.clone(),
                });
            }
        }
        if let Some(version) = &triple.version {
            entries.push(ReferenceEntry {
                corim_id: corim_id.clone(),
                class_id: class.clone(),
                meas_name: name.clone(),
                meas_type: MeasType::Version,
                digest: None,
                value: Some(version.clone()),
                min_svn: None,
                alias_of: triple.alias_of.clone(),
            });
        }
        if let Some((_, min_svn)) = triple.svn {
            entries.push(ReferenceEntry {
                corim_id: corim_id.clone(),
                class_id: class.clone(),
                meas_name: name.clone(),
                meas_type: MeasType::Svn,
                digest: None,
                value: None,
                min_svn,
                alias_of: triple.alias_of.clone(),
            });
        }
    }

    entries.sort_by(|left, right| {
        left.meas_name
            .cmp(&right.meas_name)
            .then_with(|| left.class_id.cmp(&right.class_id))
    });
    entries.dedup();

    Ok(ParsedCorim {
        corim_id,
        layer,
        entries,
        require_debug_disabled,
        require_crypto_verified,
        pcr_algorithm,
        image_digest,
    })
}

fn class_id(triple: &RawTriple) -> String {
    match (triple.vendor.is_empty(), triple.model.is_empty()) {
        (true, true) => String::new(),
        (true, false) => triple.model.clone(),
        (false, true) => triple.vendor.clone(),
        (false, false) => format!("{}/{}", triple.vendor, triple.model),
    }
}

fn raw_name(triple: &RawTriple) -> String {
    class_id(triple)
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string()
}

fn classify(class_ids: &[String], names: &[String]) -> Option<Layer> {
    if class_ids.iter().any(|id| id.contains("//")) {
        return Some(Layer::Application);
    }
    let last_segment = |id: &str| id.rsplit('/').next().unwrap_or(id).to_ascii_lowercase();
    if class_ids
        .iter()
        .any(|id| last_segment(id).starts_with("pcr"))
        || names
            .iter()
            .any(|name| name.to_ascii_lowercase().starts_with("pcr"))
    {
        return Some(Layer::Host);
    }
    if names.iter().any(|name| is_platform_measurement(name)) {
        return Some(Layer::Platform);
    }
    if class_ids
        .iter()
        .any(|id| is_platform_prefix(&last_segment(id)))
    {
        return Some(Layer::Platform);
    }
    // A GPU document names its vendor in the first class segment and its model
    // in the last one, for example `NVIDIA/NVIDIA H20`.
    let first_segment = |id: &str| id.split('/').next().unwrap_or(id).to_ascii_lowercase();
    if class_ids.iter().any(|id| is_gpu_vendor(&first_segment(id))) {
        return Some(Layer::Gpu);
    }
    None
}

/// Whether a class identifier segment names a GPU vendor.
fn is_gpu_vendor(segment: &str) -> bool {
    matches!(segment, "nvidia" | "amd" | "intel-gpu" | "gpu")
}

fn is_platform_measurement(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "mrtd"
            | "mrconfig_id"
            | "mrowner"
            | "mrowner_config"
            | "rtmr0"
            | "rtmr1"
            | "rtmr2"
            | "rtmr3"
            | "platform_svn"
    )
}

fn is_platform_prefix(segment: &str) -> bool {
    ["tdx", "hypercvm", "hyper-enclave", "platform"]
        .iter()
        .any(|prefix| {
            segment == *prefix
                || segment
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('-') || rest.starts_with('_'))
        })
}

fn measurement_name(class_id: &str, layer: Layer) -> String {
    if layer == Layer::Application
        && let Some(index) = class_id.find("//")
    {
        return class_id[index + 1..].to_string();
    }
    let last = class_id.rsplit('/').next().unwrap_or(class_id);
    if layer == Layer::Host
        && let Some(stripped) = last.strip_prefix("pcr")
    {
        let index = stripped.split(':').next().unwrap_or(stripped);
        if index.parse::<u32>().is_ok() {
            return format!("pcr_{index}");
        }
    }
    last.to_string()
}

fn pcr_algorithm_of(class_id: &str) -> Option<String> {
    let last = class_id.rsplit('/').next().unwrap_or(class_id);
    let (_, algorithm) = last.rsplit_once(':')?;
    let algorithm = algorithm.trim().to_ascii_lowercase();
    if algorithm.is_empty() || algorithm.chars().all(|ch| ch.is_ascii_digit()) {
        None
    } else {
        Some(algorithm)
    }
}

fn is_security_flag(name: &str) -> bool {
    matches!(name, "require_debug_disabled" | "require_crypto_verified")
}

fn unwrap_tag(value: Cbor, tag: u64) -> Cbor {
    match value {
        Cbor::Tag(actual, inner) if actual == tag => *inner,
        other => other,
    }
}

fn map_get(map: &[(Cbor, Cbor)], key: i128) -> Option<&Cbor> {
    map.iter().find_map(|(candidate, value)| match candidate {
        Cbor::Integer(integer) if i128::from(*integer) == key => Some(value),
        _ => None,
    })
}

fn check_limits(value: &Cbor, depth: usize) -> Result<(), Error> {
    if depth > MAX_CBOR_DEPTH {
        return Err(Error::InvalidCorim(
            "payload nesting is too deep".to_string(),
        ));
    }
    match value {
        Cbor::Array(items) => {
            if items.len() > MAX_CBOR_ITEMS {
                return Err(Error::InvalidCorim(
                    "payload has too many items".to_string(),
                ));
            }
            for item in items {
                check_limits(item, depth + 1)?;
            }
        }
        Cbor::Map(map) => {
            if map.len() > MAX_CBOR_ITEMS {
                return Err(Error::InvalidCorim(
                    "payload has too many entries".to_string(),
                ));
            }
            for (key, value) in map {
                check_limits(key, depth + 1)?;
                check_limits(value, depth + 1)?;
            }
        }
        Cbor::Tag(_, inner) => check_limits(inner, depth + 1)?,
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ciborium::value::Integer;

    fn text(value: &str) -> Cbor {
        Cbor::Text(value.to_string())
    }

    fn digest(bytes: &[u8]) -> Cbor {
        Cbor::Array(vec![
            Cbor::Integer(Integer::from(-16)),
            Cbor::Bytes(bytes.to_vec()),
        ])
    }

    fn mval(entries: Vec<(i32, Cbor)>) -> Cbor {
        Cbor::Map(
            entries
                .into_iter()
                .map(|(key, value)| (Cbor::Integer(Integer::from(key)), value))
                .collect(),
        )
    }

    fn digest_value(bytes: &[u8]) -> Cbor {
        Cbor::Array(vec![digest(bytes)])
    }

    fn triple(vendor: &str, model: &str, name: &str, values: Cbor) -> Cbor {
        Cbor::Array(vec![
            Cbor::Map(vec![(
                Cbor::Integer(Integer::from(0)),
                Cbor::Map(vec![
                    (Cbor::Integer(Integer::from(1)), text(vendor)),
                    (Cbor::Integer(Integer::from(2)), text(model)),
                ]),
            )]),
            Cbor::Array(vec![Cbor::Map(vec![
                (Cbor::Integer(Integer::from(0)), text(name)),
                (Cbor::Integer(Integer::from(1)), values),
            ])]),
        ])
    }

    fn document(corim_id: &str, triples: Vec<Cbor>) -> Vec<u8> {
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
            (Cbor::Integer(Integer::from(0)), text(corim_id)),
            (
                Cbor::Integer(Integer::from(1)),
                Cbor::Array(vec![Cbor::Bytes(mid_bytes)]),
            ),
        ]);
        let mut bytes = Vec::new();
        ciborium::into_writer(&root, &mut bytes).expect("encode");
        bytes
    }

    #[test]
    fn parses_platform_register() {
        let payload = document(
            "corim-1",
            vec![triple(
                "hypercvm",
                "mrtd",
                "mrtd",
                mval(vec![(0, digest_value(&[0xaa; 48]))]),
            )],
        );
        let parsed = parse_cbor(&payload, None).expect("parse");
        assert_eq!(parsed.layer, Layer::Platform);
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].meas_name, "mrtd");
        assert_eq!(
            parsed.entries[0].digest.as_deref(),
            Some(&"aa".repeat(48)[..])
        );
    }

    #[test]
    fn parses_host_pcr() {
        let payload = document(
            "corim-host",
            vec![triple(
                "uuid-1",
                "pcr0:sm3",
                "0",
                mval(vec![(0, digest_value(&[0xbb; 32]))]),
            )],
        );
        let parsed = parse_cbor(&payload, None).expect("parse");
        assert_eq!(parsed.layer, Layer::Host);
        assert_eq!(parsed.entries[0].meas_name, "pcr_0");
        assert_eq!(parsed.pcr_algorithm.as_deref(), Some("sm3"));
    }

    #[test]
    fn parses_application_file() {
        let payload = document(
            "corim-app",
            vec![triple(
                "registry.example.com:5000/app:v1",
                "/usr/bin/ls",
                "/usr/bin/ls",
                mval(vec![(0, digest_value(&[0xcc; 32]))]),
            )],
        );
        let parsed = parse_cbor(&payload, None).expect("parse");
        assert_eq!(parsed.layer, Layer::Application);
        assert_eq!(parsed.entries[0].meas_name, "/usr/bin/ls");
    }

    #[test]
    fn unwraps_signed_envelope() {
        let payload = document(
            "corim-cose",
            vec![triple(
                "hypercvm",
                "mrtd",
                "mrtd",
                mval(vec![(0, digest_value(&[0xaa; 48]))]),
            )],
        );
        let sign1 = coset::CoseSign1Builder::new().payload(payload).build();
        let bytes = sign1.to_vec().expect("encode envelope");
        let parsed = parse_cose(&bytes, Some("record-id")).expect("parse");
        assert_eq!(parsed.corim_id, "record-id");
        assert_eq!(parsed.layer, Layer::Platform);
        assert_eq!(parsed.entries.len(), 1);
    }

    #[test]
    fn rejects_unknown_layer() {
        let payload = document(
            "corim-x",
            vec![triple(
                "mystery",
                "thing",
                "thing",
                mval(vec![(0, digest_value(&[0xdd; 32]))]),
            )],
        );
        let error = parse_cbor(&payload, None).expect_err("unknown");
        assert!(matches!(error, Error::InvalidCorim(_)));
    }

    #[test]
    fn rejects_oversized_payload() {
        let payload = vec![0_u8; MAX_DOCUMENT_BYTES + 1];
        let error = parse_cbor(&payload, None).expect_err("oversized");
        assert!(matches!(error, Error::InvalidCorim(_)));
    }

    #[test]
    fn rejects_deeply_nested_payload() {
        let mut value = Cbor::Array(Vec::new());
        for _ in 0..(MAX_CBOR_DEPTH + 2) {
            value = Cbor::Array(vec![value]);
        }
        let mut bytes = Vec::new();
        ciborium::into_writer(&value, &mut bytes).expect("encode");
        let error = parse_cbor(&bytes, None).expect_err("deep");
        assert!(matches!(error, Error::InvalidCorim(_)));
    }

    #[test]
    fn reads_security_policy() {
        let payload = document(
            "corim-policy",
            vec![
                triple(
                    "hypercvm",
                    "mrtd",
                    "mrtd",
                    mval(vec![(0, digest_value(&[0xaa; 48]))]),
                ),
                triple(
                    "hypercvm",
                    "require_debug_disabled",
                    "require_debug_disabled",
                    mval(vec![(0, text("true"))]),
                ),
            ],
        );
        let parsed = parse_cbor(&payload, None).expect("parse");
        assert!(parsed.require_debug_disabled);
    }

    #[test]
    fn parses_gpu_device_model() {
        let payload = document(
            "corim-gpu",
            vec![triple(
                "NVIDIA",
                "NVIDIA H20",
                "NVIDIA H20",
                mval(vec![(0, digest_value(&[0xbb; 48]))]),
            )],
        );
        let parsed = parse_cbor(&payload, None).expect("parse");
        assert_eq!(parsed.layer, Layer::Gpu);
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].meas_name, "NVIDIA H20");
    }

    #[test]
    fn treats_long_text_as_opaque() {
        let blob = "A".repeat(OPAQUE_TEXT_LIMIT + 1);
        let payload = document(
            "corim-gpu",
            vec![triple(
                "NVIDIA",
                "NVIDIA H20",
                "NVIDIA H20",
                mval(vec![(0, text(&blob))]),
            )],
        );
        let parsed = parse_cbor(&payload, None).expect("parse");
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].meas_type, MeasType::Opaque);
        assert!(parsed.entries[0].value.is_none());
    }
}
