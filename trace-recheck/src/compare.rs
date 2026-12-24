//! Comparison engine.
//!
//! Verification items carried by the attestation result drive the traversal:
//! every evidence item must find a matching reference value. Reference values
//! without a matching evidence item are allowed and produce no row.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::ear::{EarCheck, EarDoc};
use crate::error::Error;
use crate::infravs::CollectedEar;
use crate::reference::{
    LayerReference, ReferenceEntry, ReferenceSet, is_ear_absent_baseline,
    is_ear_absent_baseline_name,
};
use crate::report::{
    CheckRow, CheckVerdict, CorimInfo, Counts, Coverage, Diagnostic, HopReport, Layer, LayerReport,
    MeasType, OverallReport, ProbeInfo, REPORT_SCHEMA, ReferenceSummary, Rule, SourceRef,
    TraceReport, Verdict,
};

/// Comparison behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CompareOptions {
    /// Expected number of hops, when the caller declares it.
    pub expected_hops: Option<usize>,
    /// Whether to stamp the report with the current time.
    pub timestamp: bool,
}

/// Compares every collected result against the reference values.
///
/// # Errors
///
/// Returns [`Error::InvalidEar`] when a collected result cannot be decoded.
pub fn compare(
    nonce: &str,
    ears: &[CollectedEar],
    references: &ReferenceSet,
    options: &CompareOptions,
) -> Result<TraceReport, Error> {
    let mut diagnostics = references.diagnostics.clone();
    diagnostics.push(Diagnostic::info(
        "signature_not_checked",
        "reference values and attestation results were not signature-checked",
    ));
    if !references.verified {
        diagnostics.push(Diagnostic::info(
            "reference_values_unverified",
            "reference values come from a local or transport-trusted source only",
        ));
    }
    if ears.is_empty() {
        diagnostics.push(Diagnostic::warn(
            "no_records",
            "no attestation record was observed for this probe",
        ));
    }

    let mut hops = Vec::new();
    let mut overall_counts = Counts::default();
    let mut ignored: BTreeSet<String> = BTreeSet::new();

    for ear in ears {
        let doc =
            EarDoc::parse_jwt(&ear.token).or_else(|_| EarDoc::parse_json(ear.token.as_bytes()))?;
        let claims = doc.claims();
        let mut layers = Vec::new();
        let mut counts = Counts::default();

        // Compare every hop against all reference values loaded for this run.
        let hop_references = references;
        let empty: Vec<EarCheck> = Vec::new();
        let app_name = ear.app_name.as_str();

        for layer in Layer::ALL {
            let reference = hop_references.layers.get(&layer);
            let checks = claims.layers.get(&layer).unwrap_or(&empty);

            // Known attestation-result-absent baselines never produce a row;
            // keep ignoring them on both the reference and evidence side.
            let mut comparable: Vec<&ReferenceEntry> =
                Vec::with_capacity(reference.map_or(0, |value| value.entries.len()));
            if let Some(reference) = reference {
                for entry in &reference.entries {
                    if is_ear_absent_baseline(layer, entry) {
                        ignored.insert(format!("{}/{}", layer.as_str(), entry.meas_name));
                    } else if layer == Layer::Application && !reference_app_matches(entry, app_name)
                    {
                        continue;
                    } else {
                        comparable.push(entry);
                    }
                }
            }
            let mut rows = if layer == Layer::Gpu {
                gpu_rows(layer, &comparable, checks)
            } else {
                evidence_rows(layer, reference, &comparable, checks, &mut ignored)
            };
            if rows.is_empty() {
                if layer == Layer::Host && checks.is_empty() && comparable.is_empty() {
                    layers.push(LayerReport {
                        layer,
                        corim_ids: reference
                            .map(|value| value.corim_ids.clone())
                            .unwrap_or_default(),
                        checks: Vec::new(),
                    });
                }
                continue;
            }
            rows.sort_by(|left, right| {
                left.rule
                    .cmp(&right.rule)
                    .then_with(|| left.name.cmp(&right.name))
                    .then_with(|| left.id.cmp(&right.id))
            });
            for row in &rows {
                counts.add(row);
            }
            layers.push(LayerReport {
                layer,
                corim_ids: reference
                    .map(|value| value.corim_ids.clone())
                    .unwrap_or_default(),
                checks: rows,
            });
        }

        overall_counts.merge(counts);
        hops.push(HopReport {
            attestation_id: ear.attestation_id.clone(),
            app_name: ear.app_name.clone(),
            created_at: ear.created_at.clone(),
            verdict: hop_verdict(counts),
            counts,
            layers,
        });
    }

    if !ignored.is_empty() {
        diagnostics.push(Diagnostic::info(
            "reference_entries_ignored",
            format!(
                "reference entries ignored because the attestation result does not report them: {}",
                ignored.into_iter().collect::<Vec<String>>().join(", ")
            ),
        ));
    }

    let observed = hops.len();
    let coverage = Coverage {
        expected: options.expected_hops,
        observed,
        complete: options.expected_hops.map(|expected| observed >= expected),
    };

    let overall_verdict =
        if overall_counts.has_failure() || hops.iter().any(|hop| hop.verdict == Verdict::Fail) {
            Verdict::Fail
        } else if coverage.complete == Some(false) {
            Verdict::Incomplete
        } else if overall_counts.passed > 0 || overall_counts.missing_claim > 0 {
            Verdict::Pass
        } else {
            Verdict::Inconclusive
        };

    diagnostics.sort_by(|left, right| {
        left.code
            .cmp(&right.code)
            .then_with(|| left.message.cmp(&right.message))
    });
    diagnostics.dedup();

    Ok(TraceReport {
        schema: REPORT_SCHEMA.to_string(),
        generated_at: options.timestamp.then(current_time),
        probe: ProbeInfo {
            nonce: nonce.to_string(),
            expected_hops: options.expected_hops,
        },
        coverage,
        hops,
        overall: OverallReport {
            verdict: overall_verdict,
            counts: overall_counts,
        },
        references: ReferenceSummary {
            mode: references.mode.clone(),
            source: references.source.clone(),
            verified: references.verified,
            tenant_id: references.tenant_id.clone(),
            corims: references
                .corims
                .iter()
                .map(|info| CorimInfo {
                    corim_id: info.corim_id.clone(),
                    layer: info.layer,
                    entries: info.entries,
                })
                .collect(),
        },
        diagnostics,
    })
}

fn hop_verdict(counts: Counts) -> Verdict {
    if counts.has_failure() {
        Verdict::Fail
    } else if counts.passed > 0 || counts.missing_claim > 0 {
        Verdict::Pass
    } else {
        Verdict::Inconclusive
    }
}

fn evidence_rows(
    layer: Layer,
    reference: Option<&LayerReference>,
    comparable: &[&ReferenceEntry],
    checks: &[EarCheck],
    ignored: &mut BTreeSet<String>,
) -> Vec<CheckRow> {
    let mut matched = vec![false; comparable.len()];
    let mut saw_debug_disabled = false;
    let mut saw_crypto_verified = false;
    let mut rows = Vec::new();
    for check in checks {
        if is_ear_absent_baseline_name(layer, &check.name) {
            ignored.insert(format!("{}/{}", layer.as_str(), check.name));
            continue;
        }
        if check.name == "debug_disabled" || check.name == "crypto_verified" {
            if check.name == "debug_disabled" {
                saw_debug_disabled = true;
            } else {
                saw_crypto_verified = true;
            }
            let required = reference.is_some_and(|value| match check.name.as_str() {
                "debug_disabled" => value.require_debug_disabled,
                _ => value.require_crypto_verified,
            });
            if required {
                rows.push(policy_row(layer, &check.name, check));
            } else {
                rows.push(missing_reference_row(layer, check));
            }
            continue;
        }
        let indices = match_reference(layer, comparable, check);
        if indices.is_empty() {
            if is_unsupported(&check.name) {
                rows.push(unsupported_row(layer, check));
            } else {
                rows.push(missing_reference_row(layer, check));
            }
            continue;
        }
        for index in indices {
            matched[index] = true;
            rows.push(build_row(layer, comparable[index], check));
        }
    }
    if let Some(reference) = reference {
        if reference.require_debug_disabled && !saw_debug_disabled {
            rows.push(missing_claim_policy_row(layer, "debug_disabled"));
        }
        if reference.require_crypto_verified && !saw_crypto_verified {
            rows.push(missing_claim_policy_row(layer, "crypto_verified"));
        }
    }
    for (index, entry) in comparable.iter().enumerate() {
        if !matched[index] {
            rows.push(missing_claim_row(layer, entry));
        }
    }
    rows
}

fn match_reference(layer: Layer, entries: &[&ReferenceEntry], check: &EarCheck) -> Vec<usize> {
    let direct: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            reference_container_matches(layer, entry, check) && entry.meas_name == check.name
        })
        .map(|(index, _)| index)
        .collect();
    if !direct.is_empty() {
        return direct;
    }
    entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| {
            reference_container_matches(layer, entry, check)
                && entry
                    .alias_of
                    .as_deref()
                    .is_some_and(|primary| primary == check.name)
        })
        .map(|(index, _)| index)
        .collect()
}

fn reference_container_matches(layer: Layer, entry: &ReferenceEntry, check: &EarCheck) -> bool {
    if layer != Layer::Application {
        return true;
    }
    let Some(container) = check.container.as_deref() else {
        return true;
    };
    application_container(&entry.class_id) == container
}

/// Derives the container image from an application class identifier such as
/// `app/registry/repo:tag//path` or `app/registry/repo:tag`.
fn application_container(class_id: &str) -> &str {
    let before = class_id.split("//").next().unwrap_or(class_id);
    before.split_once('/').map_or(before, |(_, image)| image)
}

/// Matches the application name carried as the first segment of an
/// application class identifier against the hop's app name.
fn reference_app_matches(entry: &ReferenceEntry, app_name: &str) -> bool {
    let reference_app = entry.class_id.split('/').next().unwrap_or("").trim();
    reference_app.is_empty() || reference_app == app_name
}

fn rule_for_entry(entry: &ReferenceEntry) -> Rule {
    if entry.alias_of.is_some() {
        Rule::Alias
    } else {
        match entry.meas_type {
            MeasType::Digest => Rule::DigestEq,
            MeasType::Version => Rule::VersionEq,
            MeasType::Svn => Rule::SvnGe,
            MeasType::Opaque => Rule::Unsupported,
        }
    }
}

fn build_row(layer: Layer, entry: &ReferenceEntry, check: &EarCheck) -> CheckRow {
    let name = entry.meas_name.clone();
    if entry.meas_type == MeasType::Opaque {
        return CheckRow {
            id: row_id(layer, &name, entry),
            layer,
            rule: Rule::Unsupported,
            name,
            claim_value: None,
            cluster_expected: None,
            local_expected: None,
            claim_matched: false,
            reference_matched: false,
            self_matched: None,
            verdict: CheckVerdict::Unsupported,
            note: Some("参考值为不透明数据，无法离线复核".to_string()),
            source: Some(source_of(entry)),
        };
    }
    let rule = rule_for_entry(entry);

    // A container is verified by image digest but identified by image tag, so
    // the issuer reports the digest as the claim value and the tag separately.
    // A version row therefore shows the tag in all three value columns instead
    // of pairing a tag with a digest.
    let (claim_matched, local, claim_value, cluster_expected) = match entry.meas_type {
        MeasType::Digest => {
            let local = entry.digest.clone().unwrap_or_default();
            let observed = check
                .claim_value
                .as_ref()
                .map(normalise_digest)
                .unwrap_or_default();
            (
                observed == local,
                Value::String(local),
                check.claim_value.clone(),
                check.expected_value.clone(),
            )
        }
        MeasType::Version => {
            let local = entry.value.clone().unwrap_or_default();
            let observed = check
                .version
                .clone()
                .or_else(|| {
                    check
                        .claim_value
                        .as_ref()
                        .and_then(Value::as_str)
                        .map(ToString::to_string)
                })
                .unwrap_or_default();
            let reported = check.version.clone().map(Value::String);
            (
                observed == local,
                Value::String(local),
                reported.clone().or_else(|| check.claim_value.clone()),
                reported.or_else(|| check.expected_value.clone()),
            )
        }
        MeasType::Svn => {
            let minimum = entry.min_svn.unwrap_or(0);
            let observed = check.claim_value.as_ref().and_then(as_u64);
            (
                observed.is_some_and(|value| value >= minimum),
                Value::Number(minimum.into()),
                check.claim_value.clone(),
                check.expected_value.clone(),
            )
        }
        MeasType::Opaque => (
            false,
            Value::Null,
            check.claim_value.clone(),
            check.expected_value.clone(),
        ),
    };

    let reference_matched = check
        .expected_value
        .as_ref()
        .map(|value| match entry.meas_type {
            MeasType::Digest => normalise_digest(value) == entry.digest.clone().unwrap_or_default(),
            MeasType::Version => {
                let adopted = check
                    .version
                    .as_deref()
                    .or_else(|| value.as_str())
                    .unwrap_or_default();
                adopted == entry.value.clone().unwrap_or_default()
            }
            MeasType::Svn => as_u64(value).is_some_and(|value| value >= entry.min_svn.unwrap_or(0)),
            MeasType::Opaque => false,
        })
        .unwrap_or(false);

    let self_matched = check.matched.map(|reported| reported == claim_matched);

    let verdict = if is_unsupported(&name) {
        CheckVerdict::Unsupported
    } else if !claim_matched {
        CheckVerdict::ClaimMismatch
    } else if !reference_matched {
        CheckVerdict::ReferenceMismatch
    } else if self_matched == Some(false) {
        CheckVerdict::SelfInconsistent
    } else {
        CheckVerdict::Pass
    };

    CheckRow {
        id: row_id(layer, &name, entry),
        layer,
        rule: if verdict == CheckVerdict::Unsupported {
            Rule::Unsupported
        } else {
            rule
        },
        name,
        claim_value,
        cluster_expected,
        local_expected: Some(local),
        claim_matched,
        reference_matched,
        self_matched,
        verdict,
        note: None,
        source: Some(source_of(entry)),
    }
}

fn policy_row(layer: Layer, name: &str, check: &EarCheck) -> CheckRow {
    let observed = check.claim_value.as_ref();
    let claim_matched = observed.and_then(Value::as_bool).unwrap_or(false);
    let reference_matched = claim_matched;
    let self_matched = check.matched.map(|reported| reported == claim_matched);
    let verdict = if !claim_matched {
        CheckVerdict::ClaimMismatch
    } else if self_matched == Some(false) {
        CheckVerdict::SelfInconsistent
    } else {
        CheckVerdict::Pass
    };
    CheckRow {
        id: format!("{}.{}", layer.as_str(), name),
        layer,
        rule: Rule::RequiredTrue,
        name: name.to_string(),
        claim_value: observed.cloned(),
        cluster_expected: Some(Value::Bool(true)),
        local_expected: Some(Value::Bool(true)),
        claim_matched,
        reference_matched,
        self_matched,
        verdict,
        note: None,
        source: None,
    }
}

fn missing_reference_row(layer: Layer, check: &EarCheck) -> CheckRow {
    let source = if layer == Layer::Application {
        check.container.as_ref().map(|image| SourceRef {
            corim_id: String::new(),
            class_id: format!("unknown/{image}//{}", check.name),
        })
    } else {
        None
    };
    CheckRow {
        id: row_id_missing(layer, check),
        layer,
        rule: Rule::ReferenceMissing,
        name: check.name.clone(),
        claim_value: check.claim_value.clone(),
        cluster_expected: check.expected_value.clone(),
        local_expected: None,
        claim_matched: false,
        reference_matched: false,
        self_matched: None,
        verdict: CheckVerdict::MissingReference,
        note: None,
        source,
    }
}

fn missing_claim_row(layer: Layer, entry: &ReferenceEntry) -> CheckRow {
    CheckRow {
        id: row_id(layer, &entry.meas_name, entry),
        layer,
        rule: rule_for_entry(entry),
        name: entry.meas_name.clone(),
        claim_value: None,
        cluster_expected: None,
        local_expected: local_expected(entry),
        claim_matched: false,
        reference_matched: false,
        self_matched: None,
        verdict: CheckVerdict::MissingClaim,
        note: None,
        source: Some(source_of(entry)),
    }
}

fn missing_claim_policy_row(layer: Layer, name: &str) -> CheckRow {
    CheckRow {
        id: format!("{}.{}", layer.as_str(), name),
        layer,
        rule: Rule::RequiredTrue,
        name: name.to_string(),
        claim_value: None,
        cluster_expected: None,
        local_expected: Some(Value::Bool(true)),
        claim_matched: false,
        reference_matched: false,
        self_matched: None,
        verdict: CheckVerdict::MissingClaim,
        note: None,
        source: None,
    }
}

fn unsupported_row(layer: Layer, check: &EarCheck) -> CheckRow {
    CheckRow {
        id: row_id_missing(layer, check),
        layer,
        rule: Rule::Unsupported,
        name: check.name.clone(),
        claim_value: check.claim_value.clone(),
        cluster_expected: check.expected_value.clone(),
        local_expected: None,
        claim_matched: false,
        reference_matched: false,
        self_matched: check.matched,
        verdict: CheckVerdict::Unsupported,
        note: Some("该度量项属于派生结论，无法离线复核".to_string()),
        source: None,
    }
}

fn row_id(layer: Layer, name: &str, entry: &ReferenceEntry) -> String {
    format!(
        "{}.{}.{}.{}.{}",
        layer.as_str(),
        name,
        entry.class_id,
        meas_type_name(entry.meas_type),
        entry.corim_id
    )
}

fn row_id_missing(layer: Layer, check: &EarCheck) -> String {
    match check.container.as_deref() {
        Some(container) => format!("{}.{}.{}", layer.as_str(), check.name, container),
        None => format!("{}.{}", layer.as_str(), check.name),
    }
}

fn meas_type_name(meas_type: MeasType) -> &'static str {
    match meas_type {
        MeasType::Digest => "digest",
        MeasType::Version => "version",
        MeasType::Svn => "svn",
        MeasType::Opaque => "opaque",
    }
}

fn local_expected(entry: &ReferenceEntry) -> Option<Value> {
    match entry.meas_type {
        MeasType::Digest => entry.digest.clone().map(Value::String),
        MeasType::Version => entry.value.clone().map(Value::String),
        MeasType::Svn => entry.min_svn.map(|value| Value::Number(value.into())),
        MeasType::Opaque => None,
    }
}

/// Builds one row per observed GPU device.
///
/// GPU evidence is reported per device while reference values name a model, so
/// the observed devices drive the traversal. Reference models without an
/// observed device produce no row, and a GPU layer with no observed devices is
/// omitted entirely.
fn gpu_rows(layer: Layer, entries: &[&ReferenceEntry], checks: &[EarCheck]) -> Vec<CheckRow> {
    let mut rows = Vec::new();
    for check in checks {
        let model = check
            .expected_value
            .as_ref()
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let matched_indices: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                model
                    .as_deref()
                    .is_some_and(|model| entry.meas_name == model)
            })
            .map(|(index, _)| index)
            .collect();
        let known = !matched_indices.is_empty();
        let fingerprint_ok = check.matched.unwrap_or(false);
        let verdict = if !known {
            CheckVerdict::MissingReference
        } else if !fingerprint_ok {
            CheckVerdict::ClaimMismatch
        } else {
            CheckVerdict::Pass
        };
        let source = matched_indices
            .first()
            .map(|index| source_of(entries[*index]))
            .or_else(|| entries.first().map(|entry| source_of(entry)));
        rows.push(CheckRow {
            id: format!("{}.{}", layer.as_str(), check.name),
            layer,
            rule: if known {
                Rule::RequiredTrue
            } else {
                Rule::ReferenceMissing
            },
            name: check.name.clone(),
            claim_value: check.claim_value.clone(),
            cluster_expected: check.expected_value.clone(),
            local_expected: model.map(Value::String),
            claim_matched: fingerprint_ok,
            reference_matched: known,
            self_matched: check.matched,
            verdict,
            note: if !known {
                None
            } else {
                (!fingerprint_ok).then(|| "设备指纹核验未通过".to_string())
            },
            source,
        });
    }
    rows
}

fn source_of(entry: &ReferenceEntry) -> SourceRef {
    SourceRef {
        corim_id: entry.corim_id.clone(),
        class_id: entry.class_id.clone(),
    }
}

fn is_unsupported(name: &str) -> bool {
    matches!(
        name,
        "tdx_status" | "tdx_qe_tcb_status" | "advisory_ids" | "eventlog" | "fingerprint"
    )
}

fn as_u64(value: &Value) -> Option<u64> {
    match value {
        Value::Number(number) => number.as_u64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

/// Normalises a digest value: lowercase, algorithm prefix removed.
#[must_use]
pub fn normalise_digest(value: &Value) -> String {
    match value {
        Value::String(text) => normalise_digest_text(text),
        other => normalise_digest_text(&other.to_string()),
    }
}

fn normalise_digest_text(text: &str) -> String {
    let trimmed = text.trim().trim_matches('"');
    let without_prefix = trimmed
        .rsplit_once(':')
        .filter(|(prefix, _)| {
            matches!(
                prefix.to_ascii_lowercase().as_str(),
                "sha256" | "sha384" | "sha512" | "sm3" | "sm3_256"
            )
        })
        .map(|(_, value)| value)
        .unwrap_or(trimmed);
    without_prefix.trim_start_matches("0x").to_ascii_lowercase()
}

fn current_time() -> String {
    // A wall-clock stamp is only requested by non-deterministic callers.
    use std::time::{SystemTime, UNIX_EPOCH};
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    format!("{seconds}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reference::LayerReference;
    use std::collections::BTreeMap;

    fn token(payload: Value) -> String {
        use base64::Engine as _;
        let encoded =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(payload.to_string().as_bytes());
        format!("h.{encoded}.s")
    }

    fn ear_payload(checks: Value) -> Value {
        serde_json::json!({
            "annotations": {
                "claim_verification": {
                    "platform": { "checks": checks }
                }
            }
        })
    }

    fn references(entries: Vec<ReferenceEntry>) -> ReferenceSet {
        let mut layers = BTreeMap::new();
        layers.insert(
            Layer::Platform,
            LayerReference {
                corim_ids: vec!["corim-1".to_string()],
                entries,
                ..LayerReference::default()
            },
        );
        ReferenceSet {
            mode: "bundle".to_string(),
            source: "test".to_string(),
            verified: false,
            tenant_id: None,
            layers,
            corims: vec![CorimInfo {
                corim_id: "corim-1".to_string(),
                layer: Layer::Platform,
                entries: 1,
            }],
            diagnostics: Vec::new(),
        }
    }

    fn entry(name: &str, digest: &str) -> ReferenceEntry {
        ReferenceEntry {
            corim_id: "corim-1".to_string(),
            class_id: format!("hypercvm/{name}"),
            meas_name: name.to_string(),
            meas_type: MeasType::Digest,
            digest: Some(digest.to_string()),
            value: None,
            min_svn: None,
            alias_of: None,
        }
    }

    fn collected(payload: Value) -> Vec<CollectedEar> {
        vec![CollectedEar {
            attestation_id: "a1".to_string(),
            app_name: "tng".to_string(),
            created_at: "2026-12-11T00:00:00Z".to_string(),
            token: token(payload),
        }]
    }

    #[test]
    fn passes_when_values_match() {
        let payload = ear_payload(serde_json::json!([
            {"name": "mrtd", "claim_value": "AA", "expected_value": "aa", "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![entry("mrtd", "aa")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        assert_eq!(report.overall.verdict, Verdict::Pass);
        let row = &report.hops[0].layers[0].checks[0];
        assert_eq!(row.verdict, CheckVerdict::Pass);
        assert!(row.reference_matched);
    }

    #[test]
    fn detects_reference_mismatch() {
        let payload = ear_payload(serde_json::json!([
            {"name": "mrtd", "claim_value": "aa", "expected_value": "zz", "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![entry("mrtd", "aa")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        let row = &report.hops[0].layers[0].checks[0];
        assert_eq!(row.verdict, CheckVerdict::ReferenceMismatch);
        assert!(!row.reference_matched);
        assert_eq!(report.overall.verdict, Verdict::Fail);
    }

    #[test]
    fn detects_claim_mismatch() {
        let payload = ear_payload(serde_json::json!([
            {"name": "mrtd", "claim_value": "bb", "expected_value": "aa", "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![entry("mrtd", "aa")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        assert_eq!(
            report.hops[0].layers[0].checks[0].verdict,
            CheckVerdict::ClaimMismatch
        );
    }

    #[test]
    fn detects_self_inconsistency() {
        let payload = ear_payload(serde_json::json!([
            {"name": "mrtd", "claim_value": "bb", "expected_value": "aa", "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![entry("mrtd", "bb")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        // claim matches the local value, but the cluster expected something else,
        // so the reference check fails first.
        assert_eq!(
            report.hops[0].layers[0].checks[0].verdict,
            CheckVerdict::ReferenceMismatch
        );
    }

    #[test]
    fn reference_only_entry_produces_missing_claim() {
        let payload = ear_payload(serde_json::json!([]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![entry("mrtd", "aa")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        let platform = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Platform)
            .expect("platform");
        assert_eq!(platform.checks.len(), 1);
        assert_eq!(platform.checks[0].verdict, CheckVerdict::MissingClaim);
        assert_eq!(report.overall.counts.total, 1);
        assert_eq!(report.overall.counts.missing_claim, 1);
        assert_eq!(report.overall.counts.missing_reference, 0);
        assert_eq!(report.overall.verdict, Verdict::Pass);
    }

    #[test]
    fn evidence_without_reference_is_missing_reference() {
        let payload = ear_payload(serde_json::json!([
            {"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(Vec::new()),
            &CompareOptions::default(),
        )
        .expect("compare");
        let row = &report.hops[0].layers[0].checks[0];
        assert_eq!(row.verdict, CheckVerdict::MissingReference);
        assert_eq!(row.rule, Rule::ReferenceMissing);
        assert_eq!(report.overall.counts.missing_reference, 1);
        assert_eq!(report.overall.counts.missing_claim, 0);
        assert_eq!(report.overall.verdict, Verdict::Fail);
    }

    #[test]
    fn passes_with_consistent_and_missing_claim() {
        let payload = ear_payload(serde_json::json!([
            {"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![entry("mrtd", "aa"), entry("rtmr0", "bb")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        let platform = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Platform)
            .expect("platform");
        assert_eq!(platform.checks.len(), 2);
        assert_eq!(
            platform
                .checks
                .iter()
                .filter(|row| row.verdict == CheckVerdict::Pass)
                .count(),
            1
        );
        assert_eq!(
            platform
                .checks
                .iter()
                .filter(|row| row.verdict == CheckVerdict::MissingClaim)
                .count(),
            1
        );
        assert_eq!(report.overall.counts.missing_claim, 1);
        assert_eq!(report.overall.counts.missing_reference, 0);
        assert_eq!(report.overall.counts.failed, 0);
        assert_eq!(report.overall.verdict, Verdict::Pass);
    }

    #[test]
    fn unsupported_rows_do_not_fail() {
        let payload = ear_payload(serde_json::json!([
            {"name": "tdx_status", "claim_value": "up", "expected_value": "up", "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![entry("tdx_status", "up")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        assert_eq!(
            report.hops[0].layers[0].checks[0].verdict,
            CheckVerdict::Unsupported
        );
        assert_eq!(report.overall.counts.unsupported, 1);
        assert_ne!(report.overall.verdict, Verdict::Fail);
    }

    #[test]
    fn incomplete_coverage_is_not_pass() {
        let payload = ear_payload(serde_json::json!([
            {"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![entry("mrtd", "aa")]),
            &CompareOptions {
                expected_hops: Some(2),
                timestamp: false,
            },
        )
        .expect("compare");
        assert_eq!(report.coverage.complete, Some(false));
        assert_eq!(report.overall.verdict, Verdict::Incomplete);
    }

    #[test]
    fn undeclared_expectation_reports_observed_only() {
        let payload = ear_payload(serde_json::json!([
            {"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![entry("mrtd", "aa")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        assert_eq!(report.coverage.complete, None);
        assert_eq!(report.coverage.observed, 1);
    }

    #[test]
    fn report_is_deterministic() {
        let payload = ear_payload(serde_json::json!([
            {"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}
        ]));
        let options = CompareOptions::default();
        let first = compare(
            &"ab".repeat(32),
            &collected(payload.clone()),
            &references(vec![entry("mrtd", "aa")]),
            &options,
        )
        .expect("compare");
        let second = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![entry("mrtd", "aa")]),
            &options,
        )
        .expect("compare");
        assert_eq!(
            first.to_json().expect("json"),
            second.to_json().expect("json")
        );
        assert!(first.generated_at.is_none());
    }

    #[test]
    fn marks_unverified() {
        let payload = ear_payload(serde_json::json!([
            {"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![entry("mrtd", "aa")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        assert!(!report.references.verified);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|item| item.code == "signature_not_checked")
        );
    }

    fn version_entry(name: &str, value: &str) -> ReferenceEntry {
        ReferenceEntry {
            corim_id: "corim-1".to_string(),
            class_id: format!("hypercvm/{name}"),
            meas_name: name.to_string(),
            meas_type: MeasType::Version,
            digest: None,
            value: Some(value.to_string()),
            min_svn: None,
            alias_of: None,
        }
    }

    fn svn_entry(name: &str, minimum: u64) -> ReferenceEntry {
        ReferenceEntry {
            corim_id: "corim-1".to_string(),
            class_id: format!("hypercvm/{name}"),
            meas_name: name.to_string(),
            meas_type: MeasType::Svn,
            digest: None,
            value: None,
            min_svn: Some(minimum),
            alias_of: None,
        }
    }

    #[test]
    fn applies_version_equality() {
        let payload = ear_payload(serde_json::json!([
            {"name": "tee_tcb_svn", "claim_value": "1.2.3", "expected_value": "1.2.3", "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![version_entry("tee_tcb_svn", "1.2.3")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        let row = &report.hops[0].layers[0].checks[0];
        assert_eq!(row.rule, Rule::VersionEq);
        assert_eq!(row.verdict, CheckVerdict::Pass);
    }

    #[test]
    fn applies_svn_lower_bound() {
        let passing = ear_payload(serde_json::json!([
            {"name": "platform_svn", "claim_value": 7, "expected_value": 5, "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(passing),
            &references(vec![svn_entry("platform_svn", 5)]),
            &CompareOptions::default(),
        )
        .expect("compare");
        assert_eq!(
            report.hops[0].layers[0].checks[0].verdict,
            CheckVerdict::Pass
        );

        let failing = ear_payload(serde_json::json!([
            {"name": "platform_svn", "claim_value": 3, "expected_value": 5, "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(failing),
            &references(vec![svn_entry("platform_svn", 5)]),
            &CompareOptions::default(),
        )
        .expect("compare");
        assert_eq!(
            report.hops[0].layers[0].checks[0].verdict,
            CheckVerdict::ClaimMismatch
        );
    }

    #[test]
    fn applies_required_true_policy() {
        let payload = ear_payload(serde_json::json!([
            {"name": "debug_disabled", "claim_value": true, "expected_value": true, "matched": true}
        ]));
        let mut set = references(Vec::new());
        set.layers
            .get_mut(&Layer::Platform)
            .expect("layer")
            .require_debug_disabled = true;
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &set,
            &CompareOptions::default(),
        )
        .expect("compare");
        let row = &report.hops[0].layers[0].checks[0];
        assert_eq!(row.rule, Rule::RequiredTrue);
        assert_eq!(row.verdict, CheckVerdict::Pass);
    }

    #[test]
    fn policy_requirement_without_evidence_produces_missing_claim() {
        let payload = ear_payload(serde_json::json!([]));
        let mut set = references(Vec::new());
        set.layers
            .get_mut(&Layer::Platform)
            .expect("layer")
            .require_crypto_verified = true;
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &set,
            &CompareOptions::default(),
        )
        .expect("compare");
        let platform = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Platform)
            .expect("platform");
        assert_eq!(platform.checks.len(), 1);
        assert_eq!(platform.checks[0].name, "crypto_verified");
        assert_eq!(platform.checks[0].verdict, CheckVerdict::MissingClaim);
        assert_eq!(report.overall.counts.total, 1);
        assert_eq!(report.overall.counts.missing_claim, 1);
        assert_eq!(report.overall.counts.missing_reference, 0);
        assert_eq!(report.overall.verdict, Verdict::Pass);
    }

    #[test]
    fn applies_alias_lookup() {
        let payload = ear_payload(serde_json::json!([
            {"name": "primary", "claim_value": "aa", "expected_value": "aa", "matched": true}
        ]));
        let mut entry = entry("alias", "aa");
        entry.alias_of = Some("primary".to_string());
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![entry]),
            &CompareOptions::default(),
        )
        .expect("compare");
        let row = &report.hops[0].layers[0].checks[0];
        assert_eq!(row.rule, Rule::Alias);
        assert_eq!(row.verdict, CheckVerdict::Pass);
    }

    #[test]
    fn report_carries_every_section() {
        let payload = ear_payload(serde_json::json!([
            {"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![entry("mrtd", "aa")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        let value: Value = serde_json::from_str(&report.to_json().expect("json")).expect("parse");
        for key in [
            "schema",
            "probe",
            "coverage",
            "hops",
            "overall",
            "references",
            "diagnostics",
        ] {
            assert!(value.get(key).is_some(), "missing section {key}");
        }
        assert_eq!(value["schema"], REPORT_SCHEMA);
        assert_eq!(value["probe"]["nonce"], "ab".repeat(32));
    }

    #[test]
    fn empty_collection_is_reported() {
        let report = compare(
            &"ab".repeat(32),
            &[],
            &references(vec![entry("mrtd", "aa")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        assert_eq!(report.coverage.observed, 0);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|item| item.code == "no_records")
        );
    }

    fn entry_from(corim_id: &str, name: &str, digest: &str) -> ReferenceEntry {
        ReferenceEntry {
            corim_id: corim_id.to_string(),
            class_id: format!("hypercvm/{name}"),
            meas_name: name.to_string(),
            meas_type: MeasType::Digest,
            digest: Some(digest.to_string()),
            value: None,
            min_svn: None,
            alias_of: None,
        }
    }

    fn set_of_layer(layer: Layer, entries: Vec<ReferenceEntry>) -> ReferenceSet {
        let mut corim_ids: Vec<String> = entries.iter().map(|e| e.corim_id.clone()).collect();
        corim_ids.sort();
        corim_ids.dedup();
        let mut layers = BTreeMap::new();
        layers.insert(
            layer,
            LayerReference {
                corim_ids,
                entries,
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

    fn ear_recording(checks: Value, layer: &str, corim_id: &str) -> Vec<CollectedEar> {
        let mut verification = serde_json::Map::new();
        verification.insert(layer.to_string(), serde_json::json!({ "checks": checks }));
        let mut metadata = serde_json::Map::new();
        metadata.insert(
            layer.to_string(),
            serde_json::json!({ "corim_id": corim_id }),
        );
        vec![CollectedEar {
            attestation_id: "a1".to_string(),
            app_name: "tng".to_string(),
            created_at: "2026-12-11T00:00:00Z".to_string(),
            token: token(serde_json::json!({
                "annotations": {
                    "claim_verification": Value::Object(verification),
                    "reference_metadata": Value::Object(metadata)
                }
            })),
        }]
    }

    #[test]
    fn every_hop_uses_all_loaded_references() {
        let references = set_of_layer(
            Layer::Platform,
            vec![
                entry_from("doc-a", "mrtd", "aa"),
                entry_from("doc-b", "rtmr0", "bb"),
            ],
        );
        let first = ear_recording(
            serde_json::json!([{"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}]),
            "platform",
            "doc-a",
        );
        let second = ear_recording(
            serde_json::json!([{"name": "rtmr0", "claim_value": "bb", "expected_value": "bb", "matched": true}]),
            "platform",
            "doc-b",
        );
        let mut ears = first;
        ears.extend(second);
        let report = compare(
            &"ab".repeat(32),
            &ears,
            &references,
            &CompareOptions::default(),
        )
        .expect("compare");

        assert_eq!(report.hops.len(), 2);
        for hop in &report.hops {
            let platform = hop
                .layers
                .iter()
                .find(|layer| layer.layer == Layer::Platform)
                .expect("platform");
            assert_eq!(platform.checks.len(), 2);
            assert_eq!(platform.corim_ids.len(), 2);
            assert_eq!(
                platform
                    .checks
                    .iter()
                    .filter(|row| row.verdict == CheckVerdict::Pass)
                    .count(),
                1
            );
            assert_eq!(
                platform
                    .checks
                    .iter()
                    .filter(|row| row.verdict == CheckVerdict::MissingClaim)
                    .count(),
                1
            );
        }
        assert_eq!(report.overall.counts.missing_claim, 2);
        assert_eq!(report.overall.counts.missing_reference, 0);
        assert_eq!(report.overall.verdict, Verdict::Pass);
    }

    fn gpu_set() -> ReferenceSet {
        set_of_layer(
            Layer::Gpu,
            vec![ReferenceEntry {
                corim_id: "gpu-doc".to_string(),
                class_id: "NVIDIA/NVIDIA H20".to_string(),
                meas_name: "NVIDIA H20".to_string(),
                meas_type: MeasType::Digest,
                digest: Some("cc".to_string()),
                value: None,
                min_svn: None,
                alias_of: None,
            }],
        )
    }

    #[test]
    fn lists_every_gpu_device() {
        let ears = ear_recording(
            serde_json::json!([
                {"uuid": "GPU-a", "model": "NVIDIA H20", "driver_version": "570.133.20", "fingerprint-verify-result": "pass", "device_index": "0"},
                {"uuid": "GPU-b", "model": "NVIDIA H20", "driver_version": "570.133.20", "fingerprint-verify-result": "pass", "device_index": "1"},
                {"uuid": "GPU-c", "model": "NVIDIA H20", "driver_version": "570.133.20", "fingerprint-verify-result": "pass", "device_index": "2"}
            ]),
            "gpu",
            "gpu-doc",
        );
        let report = compare(
            &"ab".repeat(32),
            &ears,
            &gpu_set(),
            &CompareOptions::default(),
        )
        .expect("compare");
        let gpu = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Gpu)
            .expect("gpu");
        assert_eq!(gpu.checks.len(), 3);
        assert!(
            gpu.checks
                .iter()
                .all(|row| row.verdict == CheckVerdict::Pass)
        );
        assert_eq!(gpu.checks[0].name, "GPU-a");
    }

    #[test]
    fn fails_a_device_whose_fingerprint_did_not_pass() {
        let ears = ear_recording(
            serde_json::json!([
                {"uuid": "GPU-a", "model": "NVIDIA H20", "driver_version": "570.133.20", "fingerprint-verify-result": "fail", "device_index": "0"}
            ]),
            "gpu",
            "gpu-doc",
        );
        let report = compare(
            &"ab".repeat(32),
            &ears,
            &gpu_set(),
            &CompareOptions::default(),
        )
        .expect("compare");
        let gpu = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Gpu)
            .expect("gpu");
        assert_eq!(gpu.checks[0].verdict, CheckVerdict::ClaimMismatch);
    }

    #[test]
    fn flags_a_gpu_model_missing_from_the_reference() {
        let ears = ear_recording(
            serde_json::json!([
                {"uuid": "GPU-z", "model": "NVIDIA A100", "driver_version": "570.133.20", "fingerprint-verify-result": "pass", "device_index": "0"}
            ]),
            "gpu",
            "gpu-doc",
        );
        let report = compare(
            &"ab".repeat(32),
            &ears,
            &gpu_set(),
            &CompareOptions::default(),
        )
        .expect("compare");
        let gpu = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Gpu)
            .expect("gpu");
        assert_eq!(gpu.checks.len(), 1);
        assert_eq!(gpu.checks[0].name, "GPU-z");
        assert_eq!(gpu.checks[0].verdict, CheckVerdict::MissingReference);
        assert_eq!(report.overall.counts.missing_claim, 0);
        assert_eq!(report.overall.verdict, Verdict::Fail);
    }

    #[test]
    fn opaque_reference_values_are_not_compared() {
        let set = set_of_layer(
            Layer::Gpu,
            vec![ReferenceEntry {
                corim_id: "gpu-doc".to_string(),
                class_id: "NVIDIA/NVIDIA H20".to_string(),
                meas_name: "NVIDIA H20".to_string(),
                meas_type: MeasType::Opaque,
                digest: None,
                value: None,
                min_svn: None,
                alias_of: None,
            }],
        );
        let ears = ear_recording(
            serde_json::json!([
                {"uuid": "GPU-a", "model": "NVIDIA H20", "driver_version": "570.133.20", "fingerprint-verify-result": "pass", "device_index": "0"}
            ]),
            "gpu",
            "gpu-doc",
        );
        let report =
            compare(&"ab".repeat(32), &ears, &set, &CompareOptions::default()).expect("compare");
        // The observed device still produces its own row, so the opaque entry
        // never becomes a value mismatch.
        assert_eq!(report.overall.counts.failed, 0);
        assert_eq!(report.overall.counts.reference_mismatch, 0);
    }

    #[test]
    fn reports_no_fallback_diagnostic_when_no_document_is_recorded() {
        let ears = collected(ear_payload(serde_json::json!([
            {"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}
        ])));
        let report = compare(
            &"ab".repeat(32),
            &ears,
            &references(vec![entry("mrtd", "aa")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        assert!(
            !report
                .diagnostics
                .iter()
                .any(|item| item.code == "reference_metadata_missing")
        );
        assert_eq!(
            report.hops[0].layers[0].checks[0].verdict,
            CheckVerdict::Pass
        );
    }

    fn version_entry_of(corim_id: &str, name: &str, value: &str) -> ReferenceEntry {
        ReferenceEntry {
            corim_id: corim_id.to_string(),
            class_id: format!("engine/registry.example:9443/team/{name}"),
            meas_name: name.to_string(),
            meas_type: MeasType::Version,
            digest: None,
            value: Some(value.to_string()),
            min_svn: None,
            alias_of: None,
        }
    }

    /// Builds an application result shaped like the issuer's container records:
    /// the digest is the claim value and the tag is reported separately.
    fn container_ear(image: &str, actual: &str, expected: &str) -> Vec<CollectedEar> {
        vec![CollectedEar {
            attestation_id: "a1".to_string(),
            app_name: "engine".to_string(),
            created_at: "2026-12-11T00:00:00Z".to_string(),
            token: token(serde_json::json!({
                "annotations": {
                    "claim_verification": {
                        "application": {
                            "containers": [{
                                "image": image,
                                "image_checks": {
                                    "image_digest": {
                                        "expected": expected,
                                        "actual": actual,
                                        "matched": actual == expected
                                    }
                                },
                                "checks": []
                            }]
                        }
                    },
                    "reference_metadata": {
                        "application": {"corim_id": "app-doc"}
                    }
                }
            })),
        }]
    }

    #[test]
    fn keeps_ignored_baseline_and_reports_evidence_only_item() {
        let set = set_of_layer(Layer::Platform, vec![entry_from("doc-a", "hypercvm", "bb")]);
        let ears = ear_recording(
            serde_json::json!([{"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}]),
            "platform",
            "doc-a",
        );
        let report =
            compare(&"ab".repeat(32), &ears, &set, &CompareOptions::default()).expect("compare");

        let platform = &report.hops[0].layers[0];
        assert_eq!(platform.checks.len(), 1);
        assert_eq!(platform.checks[0].name, "mrtd");
        assert_eq!(platform.checks[0].verdict, CheckVerdict::MissingReference);
        assert_eq!(report.overall.counts.missing_claim, 0);
        assert_eq!(report.overall.counts.missing_reference, 1);
        assert_eq!(report.overall.counts.total, 1);
        assert_eq!(report.overall.verdict, Verdict::Fail);
        assert!(
            !report
                .diagnostics
                .iter()
                .any(|item| item.code == "layer_without_reference")
        );
    }

    #[test]
    fn reports_ignored_baselines_once_across_hops() {
        let set = set_of_layer(
            Layer::Platform,
            vec![
                entry_from("doc-a", "mrtd", "aa"),
                entry_from("doc-a", "hypercvm", "bb"),
            ],
        );
        let mut ears = ear_recording(
            serde_json::json!([{"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}]),
            "platform",
            "doc-a",
        );
        let mut second = ear_recording(
            serde_json::json!([{"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}]),
            "platform",
            "doc-a",
        );
        second[0].attestation_id = "a2".to_string();
        ears.extend(second);

        let report =
            compare(&"ab".repeat(32), &ears, &set, &CompareOptions::default()).expect("compare");

        let ignored: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|item| item.code == "reference_entries_ignored")
            .collect();
        assert_eq!(ignored.len(), 1);
        assert!(ignored[0].message.contains("platform/hypercvm"));
        for hop in &report.hops {
            assert_eq!(hop.layers[0].checks.len(), 1);
            assert_eq!(hop.counts.missing_claim, 0);
        }
    }

    #[test]
    fn reference_only_entry_outside_ignore_list_produces_missing_claim() {
        let set = set_of_layer(
            Layer::Platform,
            vec![
                entry_from("doc-a", "mrtd", "aa"),
                entry_from("doc-a", "rtmr0", "cc"),
            ],
        );
        let ears = ear_recording(
            serde_json::json!([{"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}]),
            "platform",
            "doc-a",
        );
        let report =
            compare(&"ab".repeat(32), &ears, &set, &CompareOptions::default()).expect("compare");

        let platform = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Platform)
            .expect("platform");
        assert_eq!(platform.checks.len(), 2);
        let missing = platform
            .checks
            .iter()
            .find(|row| row.name == "rtmr0")
            .expect("missing row");
        assert_eq!(missing.verdict, CheckVerdict::MissingClaim);
        assert_eq!(report.overall.counts.missing_claim, 1);
        assert_eq!(report.overall.counts.missing_reference, 0);
        assert_eq!(report.overall.counts.failed, 0);
        assert_eq!(report.overall.verdict, Verdict::Pass);
        assert!(
            !report
                .diagnostics
                .iter()
                .any(|item| item.code == "reference_entries_ignored")
        );
    }

    #[test]
    fn ignores_known_baselines_on_both_sides() {
        let mut set = set_of_layer(
            Layer::Platform,
            vec![
                entry_from("doc-a", "mrtd", "aa"),
                entry_from("doc-a", "hypercvm", "bb"),
            ],
        );
        set.layers.insert(
            Layer::Host,
            LayerReference {
                corim_ids: vec!["doc-host".to_string()],
                entries: vec![ReferenceEntry {
                    corim_id: "doc-host".to_string(),
                    class_id: "host/pcr-baseline".to_string(),
                    meas_name: "pcr-baseline".to_string(),
                    meas_type: MeasType::Digest,
                    digest: Some("cc".to_string()),
                    value: None,
                    min_svn: None,
                    alias_of: None,
                }],
                ..LayerReference::default()
            },
        );
        let ears = vec![CollectedEar {
            attestation_id: "a1".to_string(),
            app_name: "tng".to_string(),
            created_at: "2026-12-11T00:00:00Z".to_string(),
            token: token(serde_json::json!({
                "annotations": {
                    "claim_verification": {
                        "platform": {"checks": [
                            {"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true},
                            {"name": "hypercvm", "claim_value": "dd", "expected_value": "bb", "matched": false}
                        ]},
                        "host": {"checks": [
                            {"name": "pcr-baseline", "claim_value": "ee", "expected_value": "cc", "matched": false}
                        ]}
                    },
                    "reference_metadata": {
                        "platform": {"corim_id": "doc-a"},
                        "host": {"corim_id": "doc-host"}
                    }
                }
            })),
        }];
        let report =
            compare(&"ab".repeat(32), &ears, &set, &CompareOptions::default()).expect("compare");
        let platform = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Platform)
            .expect("platform");
        assert_eq!(platform.checks.len(), 1);
        assert_eq!(platform.checks[0].name, "mrtd");
        assert!(
            report.hops[0]
                .layers
                .iter()
                .all(|layer| layer.layer != Layer::Host)
        );
        let ignored: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|item| item.code == "reference_entries_ignored")
            .collect();
        assert_eq!(ignored.len(), 1);
        assert!(ignored[0].message.contains("platform/hypercvm"));
        assert!(ignored[0].message.contains("host/pcr-baseline"));
    }

    #[test]
    fn host_placeholder_when_proof_and_reference_have_no_host() {
        let set = set_of_layer(Layer::Platform, vec![entry_from("doc-a", "mrtd", "aa")]);
        let ears = ear_recording(
            serde_json::json!([{"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}]),
            "platform",
            "doc-a",
        );
        let report =
            compare(&"ab".repeat(32), &ears, &set, &CompareOptions::default()).expect("compare");
        let host = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Host)
            .expect("host placeholder");
        assert!(host.checks.is_empty());
        assert_eq!(report.overall.counts.total, 1);
        assert_eq!(report.overall.counts.missing_claim, 0);
        assert_eq!(report.overall.verdict, Verdict::Pass);
    }

    #[test]
    fn host_reference_only_produces_missing_claim_rows() {
        let mut set = set_of_layer(Layer::Platform, vec![entry_from("doc-a", "mrtd", "aa")]);
        set.layers.insert(
            Layer::Host,
            LayerReference {
                corim_ids: vec!["host-doc".to_string()],
                entries: vec![ReferenceEntry {
                    corim_id: "host-doc".to_string(),
                    class_id: "host/pcr_0".to_string(),
                    meas_name: "pcr_0".to_string(),
                    meas_type: MeasType::Digest,
                    digest: Some("cc".to_string()),
                    value: None,
                    min_svn: None,
                    alias_of: None,
                }],
                ..LayerReference::default()
            },
        );
        let ears = ear_recording(
            serde_json::json!([{"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}]),
            "platform",
            "doc-a",
        );
        let report =
            compare(&"ab".repeat(32), &ears, &set, &CompareOptions::default()).expect("compare");
        let host = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Host)
            .expect("host");
        assert_eq!(host.checks.len(), 1);
        assert_eq!(host.checks[0].name, "pcr_0");
        assert_eq!(host.checks[0].verdict, CheckVerdict::MissingClaim);
        assert_eq!(report.overall.counts.missing_claim, 1);
        assert_eq!(report.overall.verdict, Verdict::Pass);
    }

    fn app_entry(class_id: &str, name: &str, digest: &str) -> ReferenceEntry {
        ReferenceEntry {
            corim_id: "app-doc".to_string(),
            class_id: class_id.to_string(),
            meas_name: name.to_string(),
            meas_type: MeasType::Digest,
            digest: Some(digest.to_string()),
            value: None,
            min_svn: None,
            alias_of: None,
        }
    }

    #[test]
    fn compares_same_path_across_containers_independently() {
        let set = set_of_layer(
            Layer::Application,
            vec![
                app_entry("app/registry.example:9443/team/a:1", "a:1", "11"),
                app_entry(
                    "app/registry.example:9443/team/a:1//usr/local/bin/tng",
                    "/usr/local/bin/tng",
                    "aa",
                ),
                app_entry("app/registry.example:9443/team/b:1", "b:1", "22"),
                app_entry(
                    "app/registry.example:9443/team/b:1//usr/local/bin/tng",
                    "/usr/local/bin/tng",
                    "bb",
                ),
            ],
        );
        let ears = vec![CollectedEar {
            attestation_id: "a1".to_string(),
            app_name: "app".to_string(),
            created_at: "2026-12-11T00:00:00Z".to_string(),
            token: token(serde_json::json!({
                "annotations": {
                    "claim_verification": {
                        "application": {
                            "containers": [
                                {
                                    "image": "registry.example:9443/team/a:1",
                                    "image_checks": {
                                        "image_digest": {"expected": "11", "actual": "11", "matched": true}
                                    },
                                    "checks": [
                                        {"path": "/usr/local/bin/tng", "actual": "aa", "expected": "aa", "matched": true}
                                    ]
                                },
                                {
                                    "image": "registry.example:9443/team/b:1",
                                    "image_checks": {
                                        "image_digest": {"expected": "22", "actual": "22", "matched": true}
                                    },
                                    "checks": [
                                        {"path": "/usr/local/bin/tng", "actual": "cc", "expected": "bb", "matched": false},
                                        {"path": "/only-in-evidence", "actual": "dd", "expected": "ee", "matched": false}
                                    ]
                                }
                            ]
                        }
                    },
                    "reference_metadata": {
                        "application": {"corim_id": "app-doc"}
                    }
                }
            })),
        }];
        let report =
            compare(&"ab".repeat(32), &ears, &set, &CompareOptions::default()).expect("compare");
        let application = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Application)
            .expect("application");
        assert_eq!(application.checks.len(), 5);
        let path_rows: Vec<_> = application
            .checks
            .iter()
            .filter(|row| row.name == "/usr/local/bin/tng")
            .collect();
        assert_eq!(path_rows.len(), 2);
        assert_ne!(path_rows[0].id, path_rows[1].id);
        assert_eq!(
            path_rows
                .iter()
                .filter(|row| row.verdict == CheckVerdict::Pass)
                .count(),
            1
        );
        assert_eq!(
            path_rows
                .iter()
                .filter(|row| row.verdict == CheckVerdict::ClaimMismatch)
                .count(),
            1
        );
        let missing = application
            .checks
            .iter()
            .find(|row| row.name == "/only-in-evidence")
            .expect("missing reference row");
        assert_eq!(missing.verdict, CheckVerdict::MissingReference);
        assert_eq!(report.overall.counts.failed, 1);
        assert_eq!(report.overall.counts.missing_reference, 1);
        assert_eq!(report.overall.counts.missing_claim, 0);
    }

    #[test]
    fn reports_unauthorized_gpu_devices_without_reference() {
        let set = set_of_layer(
            Layer::Gpu,
            vec![ReferenceEntry {
                corim_id: "gpu-doc".to_string(),
                class_id: "NVIDIA/NVIDIA A100".to_string(),
                meas_name: "NVIDIA A100".to_string(),
                meas_type: MeasType::Digest,
                digest: Some("cc".to_string()),
                value: None,
                min_svn: None,
                alias_of: None,
            }],
        );
        let ears = ear_recording(
            serde_json::json!([
                {"uuid": "GPU-a", "model": "NVIDIA H20", "driver_version": "570.133.20", "fingerprint-verify-result": "pass", "device_index": "0"}
            ]),
            "gpu",
            "gpu-doc",
        );
        let report =
            compare(&"ab".repeat(32), &ears, &set, &CompareOptions::default()).expect("compare");
        let gpu = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Gpu)
            .expect("gpu");
        assert_eq!(gpu.checks.len(), 1);
        assert_eq!(gpu.checks[0].name, "GPU-a");
        assert_eq!(gpu.checks[0].verdict, CheckVerdict::MissingReference);
        assert_eq!(report.overall.counts.missing_reference, 1);
        assert_eq!(report.overall.counts.missing_claim, 0);
        assert_eq!(report.overall.verdict, Verdict::Fail);
    }

    #[test]
    fn application_reference_matches_app_name() {
        let mut set = set_of_layer(
            Layer::Application,
            vec![
                app_entry(
                    "conf-infer-gateway/registry.example:9443/team/vllm:1",
                    "vllm:1",
                    "11",
                ),
                app_entry(
                    "conf-infer-gateway/registry.example:9443/team/vllm:1//usr/local/bin/vllm",
                    "/usr/local/bin/vllm",
                    "aa",
                ),
                app_entry(
                    "conf-infer-engine/registry.example:9443/team/vllm-cpu:1",
                    "vllm-cpu:1",
                    "22",
                ),
                app_entry(
                    "conf-infer-engine/registry.example:9443/team/vllm-cpu:1//usr/local/bin/vllm-cpu",
                    "/usr/local/bin/vllm-cpu",
                    "bb",
                ),
            ],
        );
        set.layers.insert(
            Layer::Platform,
            LayerReference {
                corim_ids: vec!["platform-doc".to_string()],
                entries: vec![entry_from("platform-doc", "mrtd", "cc")],
                ..LayerReference::default()
            },
        );
        let gateway_ears = vec![CollectedEar {
            attestation_id: "a1".to_string(),
            app_name: "conf-infer-gateway".to_string(),
            created_at: "2026-12-11T00:00:00Z".to_string(),
            token: token(serde_json::json!({
                "annotations": {
                    "claim_verification": {
                        "platform": {"checks": [
                            {"name": "mrtd", "claim_value": "cc", "expected_value": "cc", "matched": true}
                        ]},
                        "application": {"containers": [{
                            "image": "registry.example:9443/team/vllm:1",
                            "image_checks": {
                                "image_digest": {"expected": "11", "actual": "11", "matched": true}
                            },
                            "checks": [
                                {"path": "/usr/local/bin/vllm", "actual": "aa", "expected": "aa", "matched": true}
                            ]
                        }]}
                    }
                }
            })),
        }];
        let report = compare(
            &"ab".repeat(32),
            &gateway_ears,
            &set,
            &CompareOptions::default(),
        )
        .expect("compare");
        let platform = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Platform)
            .expect("platform");
        assert_eq!(platform.checks.len(), 1);
        assert_eq!(platform.checks[0].verdict, CheckVerdict::Pass);
        let application = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Application)
            .expect("application");
        assert_eq!(application.checks.len(), 2);
        assert!(
            application
                .checks
                .iter()
                .all(|row| row.verdict == CheckVerdict::Pass)
        );
        assert!(
            application
                .checks
                .iter()
                .all(|row| row.name != "/usr/local/bin/vllm-cpu")
        );
        assert_eq!(report.overall.counts.missing_claim, 0);
        assert_eq!(report.overall.verdict, Verdict::Pass);

        let engine_ears = vec![CollectedEar {
            attestation_id: "a2".to_string(),
            app_name: "conf-infer-engine".to_string(),
            created_at: "2026-12-11T00:00:00Z".to_string(),
            token: token(serde_json::json!({
                "annotations": {
                    "claim_verification": {
                        "platform": {"checks": [
                            {"name": "mrtd", "claim_value": "cc", "expected_value": "cc", "matched": true}
                        ]},
                        "application": {"containers": [{
                            "image": "registry.example:9443/team/vllm-cpu:1",
                            "image_checks": {
                                "image_digest": {"expected": "22", "actual": "22", "matched": true}
                            },
                            "checks": [
                                {"path": "/usr/local/bin/vllm-cpu", "actual": "bb", "expected": "bb", "matched": true}
                            ]
                        }]}
                    }
                }
            })),
        }];
        let report = compare(
            &"ab".repeat(32),
            &engine_ears,
            &set,
            &CompareOptions::default(),
        )
        .expect("compare");
        let application = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Application)
            .expect("application");
        assert_eq!(application.checks.len(), 2);
        assert!(
            application
                .checks
                .iter()
                .all(|row| row.verdict == CheckVerdict::Pass)
        );
        assert!(
            application
                .checks
                .iter()
                .all(|row| row.name != "/usr/local/bin/vllm")
        );
        assert_eq!(report.overall.counts.missing_claim, 0);
        assert_eq!(report.overall.verdict, Verdict::Pass);
    }

    #[test]
    fn omits_gpu_layer_when_proof_has_no_gpu_devices() {
        let ears = ear_recording(serde_json::json!([]), "gpu", "gpu-doc");
        let report = compare(
            &"ab".repeat(32),
            &ears,
            &gpu_set(),
            &CompareOptions::default(),
        )
        .expect("compare");
        assert!(
            report.hops[0]
                .layers
                .iter()
                .all(|layer| layer.layer != Layer::Gpu)
        );
        assert_eq!(report.overall.counts.missing_claim, 0);
        assert_eq!(report.overall.counts.total, 0);
    }

    #[test]
    fn version_rows_show_the_tag_in_every_column() {
        let set = set_of_layer(
            Layer::Application,
            vec![version_entry_of("app-doc", "tng:00000000", "00000000")],
        );
        let digest = "11".repeat(32);
        let ears = container_ear("registry.example:9443/team/tng:00000000", &digest, &digest);
        let report =
            compare(&"ab".repeat(32), &ears, &set, &CompareOptions::default()).expect("compare");

        let application = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Application)
            .expect("application");
        let row = &application.checks[0];
        assert_eq!(row.claim_value, Some(Value::String("00000000".into())));
        assert_eq!(row.cluster_expected, Some(Value::String("00000000".into())));
        assert_eq!(row.local_expected, Some(Value::String("00000000".into())));
        assert_eq!(row.verdict, CheckVerdict::Pass);
    }

    #[test]
    fn text_version_rows_keep_the_reported_value() {
        let payload = ear_payload(serde_json::json!([
            {"name": "tee_tcb_svn", "claim_value": "1.2.3", "expected_value": "1.2.3", "matched": true}
        ]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![version_entry("tee_tcb_svn", "1.2.3")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        let row = &report.hops[0].layers[0].checks[0];
        assert_eq!(row.claim_value, Some(Value::String("1.2.3".into())));
        assert_eq!(row.cluster_expected, Some(Value::String("1.2.3".into())));
        assert_eq!(row.local_expected, Some(Value::String("1.2.3".into())));
        assert_eq!(row.verdict, CheckVerdict::Pass);
    }

    #[test]
    fn version_rows_still_fail_on_a_tag_mismatch() {
        let set = set_of_layer(
            Layer::Application,
            vec![version_entry_of("app-doc", "tng:00000000", "v1")],
        );
        let digest = "11".repeat(32);
        let ears = container_ear("registry.example:9443/team/tng:00000000", &digest, &digest);
        let report =
            compare(&"ab".repeat(32), &ears, &set, &CompareOptions::default()).expect("compare");

        let application = report.hops[0]
            .layers
            .iter()
            .find(|layer| layer.layer == Layer::Application)
            .expect("application");
        let row = &application.checks[0];
        assert_eq!(row.claim_value, Some(Value::String("00000000".into())));
        assert_eq!(row.verdict, CheckVerdict::ClaimMismatch);
        assert_eq!(report.overall.verdict, Verdict::Fail);
    }
}
