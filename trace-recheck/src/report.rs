//! Structured comparison report.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Report schema identifier.
pub const REPORT_SCHEMA: &str = "tng-trace-report/v1";

/// Verification layer a reference value belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    /// Platform firmware measurements such as VMM registers and versions.
    Platform,
    /// Host measurements such as PCR values.
    Host,
    /// Application measurements such as file digests and image digests.
    Application,
    /// GPU measurements such as device fingerprints and driver versions.
    Gpu,
}

impl Layer {
    /// All layers in report order.
    pub const ALL: [Layer; 4] = [Layer::Platform, Layer::Host, Layer::Application, Layer::Gpu];

    /// Lowercase layer name used in reports.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Layer::Platform => "platform",
            Layer::Host => "host",
            Layer::Application => "application",
            Layer::Gpu => "gpu",
        }
    }

    /// Parses a layer name as it appears in an attestation result.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "platform" => Some(Layer::Platform),
            "host" => Some(Layer::Host),
            "application" | "app" => Some(Layer::Application),
            "gpu" => Some(Layer::Gpu),
            _ => None,
        }
    }
}

/// Kind of expected value carried by a reference entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MeasType {
    /// A digest, compared case-insensitively after normalisation.
    Digest,
    /// A textual version.
    Version,
    /// A security version number with a minimum bound.
    Svn,
    /// An opaque blob that cannot be compared offline, such as a GPU fingerprint.
    Opaque,
}

/// Comparison rule applied to one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// Digest equality.
    DigestEq,
    /// Claim must be true because the reference policy requires it.
    RequiredTrue,
    /// Security version number must be at least the reference minimum.
    SvnGe,
    /// Textual version equality.
    VersionEq,
    /// Alias path mapped to a primary path before comparison.
    Alias,
    /// The row cannot be replayed offline.
    Unsupported,
    /// A verification item with no matching reference value.
    ReferenceMissing,
}

/// Outcome of a single row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckVerdict {
    /// Observed value equals the local expected value.
    Pass,
    /// Observed value differs from the local expected value.
    ClaimMismatch,
    /// The cluster adopted a different expected value than the local one.
    ReferenceMismatch,
    /// The attestation result's own `matched` flag disagrees with the recomputation.
    SelfInconsistent,
    /// A local reference value has no corresponding verification item.
    MissingClaim,
    /// A verification item has no corresponding reference value.
    MissingReference,
    /// The row cannot be replayed offline.
    Unsupported,
}

impl CheckVerdict {
    /// Whether this row counts as a failure.
    #[must_use]
    pub fn is_failure(self) -> bool {
        matches!(
            self,
            CheckVerdict::ClaimMismatch
                | CheckVerdict::ReferenceMismatch
                | CheckVerdict::SelfInconsistent
                | CheckVerdict::MissingReference
        )
    }
}

/// Verdict of one hop or of the whole report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Every row passed.
    Pass,
    /// At least one row failed.
    Fail,
    /// No row failed, but the chain is known to be incomplete.
    Incomplete,
    /// No row failed and completeness is unknown or only unsupported rows remain.
    Inconclusive,
}

/// Provenance of a reference value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRef {
    /// Identifier of the reference value document.
    pub corim_id: String,
    /// Reference value class identifier.
    pub class_id: String,
}

/// One comparison row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckRow {
    /// Stable row identifier, for example `platform.mrtd`.
    pub id: String,
    /// Layer the row belongs to.
    pub layer: Layer,
    /// Rule applied to the row.
    pub rule: Rule,
    /// Measurement name shared by the reference value and the verification item.
    pub name: String,
    /// Value observed in the attestation result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claim_value: Option<serde_json::Value>,
    /// Expected value the cluster adopted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cluster_expected: Option<serde_json::Value>,
    /// Expected value taken from the local reference values.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_expected: Option<serde_json::Value>,
    /// Whether the observed value matches the local expected value.
    pub claim_matched: bool,
    /// Whether the cluster expected value matches the local expected value.
    pub reference_matched: bool,
    /// Whether the attestation result's own `matched` flag agrees with the recomputation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub self_matched: Option<bool>,
    /// Row verdict.
    pub verdict: CheckVerdict,
    /// Optional explanation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Reference provenance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceRef>,
}

/// Rows of one layer of one hop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerReport {
    /// Layer name.
    pub layer: Layer,
    /// Reference value documents that contributed to this layer.
    pub corim_ids: Vec<String>,
    /// Comparison rows.
    pub checks: Vec<CheckRow>,
}

/// Row counts of one hop or of the whole report.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    /// Total number of rows.
    pub total: usize,
    /// Rows that passed.
    pub passed: usize,
    /// Rows whose observed value differed from the local expected value.
    pub failed: usize,
    /// Rows whose cluster expected value differed from the local expected value.
    pub reference_mismatch: usize,
    /// Rows whose self-reported flag disagreed with the recomputation.
    pub self_inconsistent: usize,
    /// Rows with no corresponding verification item.
    #[serde(default)]
    pub missing_claim: usize,
    /// Rows with no corresponding reference value.
    #[serde(default)]
    pub missing_reference: usize,
    /// Rows that cannot be replayed offline.
    pub unsupported: usize,
}

impl Counts {
    /// Adds one row to the counters.
    pub fn add(&mut self, row: &CheckRow) {
        self.total += 1;
        match row.verdict {
            CheckVerdict::Pass => self.passed += 1,
            CheckVerdict::ClaimMismatch => self.failed += 1,
            CheckVerdict::ReferenceMismatch => self.reference_mismatch += 1,
            CheckVerdict::SelfInconsistent => self.self_inconsistent += 1,
            CheckVerdict::MissingClaim => self.missing_claim += 1,
            CheckVerdict::MissingReference => self.missing_reference += 1,
            CheckVerdict::Unsupported => self.unsupported += 1,
        }
    }

    /// Merges another counter set into this one.
    pub fn merge(&mut self, other: Counts) {
        self.total += other.total;
        self.passed += other.passed;
        self.failed += other.failed;
        self.reference_mismatch += other.reference_mismatch;
        self.self_inconsistent += other.self_inconsistent;
        self.missing_claim += other.missing_claim;
        self.missing_reference += other.missing_reference;
        self.unsupported += other.unsupported;
    }

    /// Whether any row counts as a failure.
    #[must_use]
    pub fn has_failure(&self) -> bool {
        self.failed > 0
            || self.reference_mismatch > 0
            || self.self_inconsistent > 0
            || self.missing_reference > 0
    }
}

/// One collected attestation result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HopReport {
    /// Identifier of the attestation record.
    pub attestation_id: String,
    /// Application name reported by the attestation service.
    pub app_name: String,
    /// Record creation time as reported by the attestation service.
    pub created_at: String,
    /// Verdict of this hop.
    pub verdict: Verdict,
    /// Row counts of this hop.
    pub counts: Counts,
    /// Per-layer rows.
    pub layers: Vec<LayerReport>,
}

/// Chain coverage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    /// Expected number of hops, when the caller declared it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected: Option<usize>,
    /// Number of attestation records actually collected.
    pub observed: usize,
    /// Whether the chain is complete; absent when the caller declared no expectation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub complete: Option<bool>,
}

/// Probe identification carried by the report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeInfo {
    /// Probe nonce, 64 lowercase hexadecimal characters.
    pub nonce: String,
    /// Expected number of hops, when the caller declared it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_hops: Option<usize>,
}

/// Reference value provenance summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferenceSummary {
    /// Acquisition mode: `bundle`, `corim_dir` or `rvs`.
    pub mode: String,
    /// Human readable source description.
    pub source: String,
    /// Whether the reference values passed a signature check.
    pub verified: bool,
    /// Tenant the reference values belong to, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tenant_id: Option<String>,
    /// Reference value documents used.
    pub corims: Vec<CorimInfo>,
}

/// One reference value document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorimInfo {
    /// Document identifier.
    pub corim_id: String,
    /// Layer the document was classified into.
    pub layer: Layer,
    /// Number of reference entries contributed.
    pub entries: usize,
}

/// Diagnostic level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagnosticLevel {
    /// Informational.
    Info,
    /// A condition the reader should notice.
    Warn,
    /// A condition that blocks a conclusion.
    Error,
}

/// One diagnostic message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Severity.
    pub level: DiagnosticLevel,
    /// Stable machine readable code.
    pub code: String,
    /// Human readable message.
    pub message: String,
}

impl Diagnostic {
    /// Builds an informational diagnostic.
    #[must_use]
    pub fn info(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            level: DiagnosticLevel::Info,
            code: code.into(),
            message: message.into(),
        }
    }

    /// Builds a warning diagnostic.
    #[must_use]
    pub fn warn(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            level: DiagnosticLevel::Warn,
            code: code.into(),
            message: message.into(),
        }
    }
}

/// Overall conclusion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverallReport {
    /// Overall verdict.
    pub verdict: Verdict,
    /// Aggregated row counts.
    pub counts: Counts,
}

/// Structured comparison report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceReport {
    /// Schema identifier.
    pub schema: String,
    /// Generation time, omitted for deterministic output.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generated_at: Option<String>,
    /// Probe identification.
    pub probe: ProbeInfo,
    /// Chain coverage.
    pub coverage: Coverage,
    /// Per-hop results.
    pub hops: Vec<HopReport>,
    /// Overall conclusion.
    pub overall: OverallReport,
    /// Reference value provenance.
    pub references: ReferenceSummary,
    /// Diagnostics.
    pub diagnostics: Vec<Diagnostic>,
}

impl TraceReport {
    /// Serializes the report as compact JSON.
    ///
    /// # Errors
    ///
    /// Returns [`crate::Error::Json`] when serialization fails.
    pub fn to_json(&self) -> Result<String, crate::Error> {
        Ok(serde_json::to_string(self)?)
    }

    /// Serializes the report as indented JSON.
    ///
    /// # Errors
    ///
    /// Returns [`crate::Error::Json`] when serialization fails.
    pub fn to_json_pretty(&self) -> Result<String, crate::Error> {
        Ok(serde_json::to_string_pretty(self)?)
    }
}

/// Convenience alias for a layer-keyed map.
pub type LayerMap<T> = BTreeMap<Layer, T>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_layer_is_addressable_by_name() {
        assert_eq!(Layer::from_name("gpu"), Some(Layer::Gpu));
        assert_eq!(Layer::from_name("GPU"), Some(Layer::Gpu));
        assert_eq!(Layer::Gpu.as_str(), "gpu");
        assert_eq!(Layer::ALL.len(), 4);
        assert!(Layer::ALL.contains(&Layer::Gpu));
    }
}
