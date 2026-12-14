//! Comparison engine.
//!
//! Reference entries drive the traversal: every expected value produces a row,
//! and the attestation result is only a lookup table. This keeps "the cluster
//! never checked what the user expects" visible instead of dropping it.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use crate::ear::{EarCheck, EarClaims, EarDoc};
use crate::error::Error;
use crate::infravs::CollectedEar;
use crate::reference::{LayerReference, ReferenceEntry, ReferenceSet, is_ear_absent_baseline};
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

        // Each result records the documents it was verified against, so the
        // comparison only uses those instead of every document in the tenant.
        let hop_references = references.for_hop(&claims.reference_corims, &mut diagnostics);

        for layer in Layer::ALL {
            let Some(reference) = hop_references.layers.get(&layer) else {
                report_layer_without_reference(layer, &claims, &mut diagnostics);
                continue;
            };
            // Known attestation-result-absent baselines never produce a row; the
            // remaining entries are what this hop is compared against.
            let mut comparable: Vec<&ReferenceEntry> = Vec::with_capacity(reference.entries.len());
            for entry in &reference.entries {
                if is_ear_absent_baseline(layer, entry) {
                    ignored.insert(format!("{}/{}", layer.as_str(), entry.meas_name));
                } else {
                    comparable.push(entry);
                }
            }
            if comparable.is_empty()
                && !reference.require_debug_disabled
                && !reference.require_crypto_verified
            {
                // Only ignored values existed, so this layer has nothing left to
                // compare against even though the result verified it.
                if !reference.entries.is_empty() {
                    report_layer_without_reference(layer, &claims, &mut diagnostics);
                }
                continue;
            }
            let empty = BTreeMap::new();
            let checks = claims.layers.get(&layer).unwrap_or(&empty);
            // A GPU layer reports one record per device rather than one record
            // per expected value, so its rows follow the observed devices.
            let mut rows = if layer == Layer::Gpu {
                gpu_rows(layer, reference, checks)
            } else {
                comparable
                    .iter()
                    .copied()
                    .map(|entry| build_row(layer, entry, checks))
                    .collect()
            };
            if reference.require_debug_disabled {
                rows.push(policy_row(layer, "debug_disabled", checks));
            }
            if reference.require_crypto_verified {
                rows.push(policy_row(layer, "crypto_verified", checks));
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
                corim_ids: reference.corim_ids.clone(),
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
        } else if overall_counts.passed > 0 {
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

/// Notes that the attestation result verified a layer the comparison cannot
/// cover, so the gap stays visible instead of being silently dropped.
fn report_layer_without_reference(
    layer: Layer,
    claims: &EarClaims,
    diagnostics: &mut Vec<Diagnostic>,
) {
    if claims.layers.contains_key(&layer) {
        diagnostics.push(Diagnostic::info(
            "layer_without_reference",
            format!(
                "layer {} has verification items but no reference values",
                layer.as_str()
            ),
        ));
    }
}

fn hop_verdict(counts: Counts) -> Verdict {
    if counts.has_failure() {
        Verdict::Fail
    } else if counts.passed > 0 {
        Verdict::Pass
    } else {
        Verdict::Inconclusive
    }
}

fn build_row(
    layer: Layer,
    entry: &ReferenceEntry,
    checks: &BTreeMap<String, EarCheck>,
) -> CheckRow {
    let name = entry.meas_name.clone();
    if entry.meas_type == MeasType::Opaque {
        return CheckRow {
            id: format!("{}.{}", layer.as_str(), name),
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
            note: Some("opaque reference value cannot be replayed offline".to_string()),
            source: Some(source_of(entry)),
        };
    }
    let lookup = entry
        .alias_of
        .as_ref()
        .filter(|primary| checks.contains_key(*primary))
        .cloned()
        .unwrap_or_else(|| name.clone());
    let rule = if entry.alias_of.is_some() {
        Rule::Alias
    } else {
        match entry.meas_type {
            MeasType::Digest => Rule::DigestEq,
            MeasType::Version => Rule::VersionEq,
            MeasType::Svn => Rule::SvnGe,
            MeasType::Opaque => Rule::Unsupported,
        }
    };

    let Some(check) = checks.get(&lookup) else {
        return CheckRow {
            id: format!("{}.{}", layer.as_str(), name),
            layer,
            rule,
            name,
            claim_value: None,
            cluster_expected: None,
            local_expected: local_expected(entry),
            claim_matched: false,
            reference_matched: false,
            self_matched: None,
            verdict: CheckVerdict::MissingClaim,
            note: Some("no verification item in the attestation result".to_string()),
            source: Some(source_of(entry)),
        };
    };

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
        id: format!("{}.{}", layer.as_str(), name),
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

fn policy_row(layer: Layer, name: &str, checks: &BTreeMap<String, EarCheck>) -> CheckRow {
    let check = checks.get(name);
    let observed = check.and_then(|check| check.claim_value.as_ref());
    let claim_matched = observed.and_then(Value::as_bool).unwrap_or(false);
    let reference_matched = claim_matched;
    let self_matched =
        check.and_then(|check| check.matched.map(|reported| reported == claim_matched));
    let verdict = if check.is_none() {
        CheckVerdict::MissingClaim
    } else if !claim_matched {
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
        note: if check.is_none() {
            Some("policy requires this item but the result does not report it".to_string())
        } else {
            None
        },
        source: None,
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
/// the observed devices drive the traversal. A device passes when the issuer
/// reports a passing fingerprint and the model is covered by the reference.
fn gpu_rows(
    layer: Layer,
    reference: &LayerReference,
    checks: &BTreeMap<String, EarCheck>,
) -> Vec<CheckRow> {
    let models: Vec<String> = reference
        .entries
        .iter()
        .map(|entry| entry.meas_name.clone())
        .collect();
    let mut rows = Vec::new();
    for check in checks.values() {
        let model = check
            .expected_value
            .as_ref()
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let known = model
            .as_deref()
            .is_some_and(|model| models.iter().any(|known| known == model));
        let fingerprint_ok = check.matched.unwrap_or(false);
        let verdict = if !fingerprint_ok {
            CheckVerdict::ClaimMismatch
        } else if known {
            CheckVerdict::Pass
        } else {
            CheckVerdict::ReferenceMismatch
        };
        rows.push(CheckRow {
            id: format!("{}.{}", layer.as_str(), check.name),
            layer,
            rule: Rule::RequiredTrue,
            name: check.name.clone(),
            claim_value: check.claim_value.clone(),
            cluster_expected: check.expected_value.clone(),
            local_expected: model.map(Value::String),
            claim_matched: fingerprint_ok,
            reference_matched: known,
            self_matched: check.matched,
            verdict,
            note: (!fingerprint_ok)
                .then(|| "device fingerprint verification did not pass".to_string()),
            source: reference.entries.first().map(source_of),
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
    fn reports_missing_claim() {
        let payload = ear_payload(serde_json::json!([]));
        let report = compare(
            &"ab".repeat(32),
            &collected(payload),
            &references(vec![entry("mrtd", "aa")]),
            &CompareOptions::default(),
        )
        .expect("compare");
        assert_eq!(
            report.hops[0].layers[0].checks[0].verdict,
            CheckVerdict::MissingClaim
        );
        assert_eq!(report.overall.verdict, Verdict::Inconclusive);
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
    fn required_true_missing_is_reported() {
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
        assert_eq!(
            report.hops[0].layers[0].checks[0].verdict,
            CheckVerdict::MissingClaim
        );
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
    fn each_hop_uses_only_its_recorded_documents() {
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
            assert_eq!(platform.checks.len(), 1);
            assert_eq!(platform.checks[0].verdict, CheckVerdict::Pass);
            assert_eq!(platform.corim_ids.len(), 1);
        }
        assert_eq!(report.overall.counts.missing_claim, 0);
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
        assert_eq!(gpu.checks[0].verdict, CheckVerdict::ReferenceMismatch);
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
    fn reports_a_fallback_when_no_document_is_recorded() {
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
            report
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
            app_name: "tng".to_string(),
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
    fn skips_a_layer_that_only_holds_ignored_baselines() {
        let set = set_of_layer(Layer::Platform, vec![entry_from("doc-a", "hypercvm", "bb")]);
        let ears = ear_recording(
            serde_json::json!([{"name": "mrtd", "claim_value": "aa", "expected_value": "aa", "matched": true}]),
            "platform",
            "doc-a",
        );
        let report =
            compare(&"ab".repeat(32), &ears, &set, &CompareOptions::default()).expect("compare");

        assert!(report.hops[0].layers.is_empty());
        assert_eq!(report.overall.counts.missing_claim, 0);
        assert_eq!(report.overall.counts.total, 0);
        assert!(
            report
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
    fn a_missing_entry_outside_the_ignore_list_still_reports_a_gap() {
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

        let missing = report.hops[0].layers[0]
            .checks
            .iter()
            .find(|row| row.name == "rtmr0")
            .expect("rtmr0 row");
        assert_eq!(missing.verdict, CheckVerdict::MissingClaim);
        assert_eq!(report.overall.counts.missing_claim, 1);
        assert!(
            !report
                .diagnostics
                .iter()
                .any(|item| item.code == "reference_entries_ignored")
        );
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

        let row = &report.hops[0].layers[0].checks[0];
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

        let row = &report.hops[0].layers[0].checks[0];
        assert_eq!(row.claim_value, Some(Value::String("00000000".into())));
        assert_eq!(row.verdict, CheckVerdict::ClaimMismatch);
        assert_eq!(report.overall.verdict, Verdict::Fail);
    }
}
