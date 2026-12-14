//! Business-neutral per-request attestation trace collection and comparison.
//!
//! This crate answers one question: **do the reference values a cluster adopted
//! match the reference values the caller expects?** It does that without
//! knowing anything about the traffic it is used for.
//!
//! # Boundary
//!
//! The crate:
//!
//! - generates a probe identifier and the request header that carries it;
//! - collects the attestation results bound to that identifier;
//! - loads reference values from a local container or from an online service;
//! - compares every expected value against the collected results and returns a
//!   structured report.
//!
//! It does **not** send business requests, proxy traffic, or interpret request
//! payloads. The caller attaches [`TraceSession::header`] to its own request
//! and hands the identifier back for collection.
//!
//! # Trust
//!
//! This implementation does not verify signatures: reference values and
//! attestation results are decoded but not signature-checked, and the report
//! says so explicitly. A conclusion is only meaningful when the reference
//! values come from a source the caller trusts.

#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

pub mod compare;
pub mod ear;
pub mod error;
pub mod infravs;
pub mod nonce;
pub mod reference;
pub mod report;
pub mod tls;

pub use compare::{CompareOptions, compare, normalise_digest};
pub use ear::{EarCheck, EarClaims, EarDoc};
pub use error::Error;
pub use infravs::{CollectOptions, CollectedEar, InfravsClient};
pub use nonce::{TRACE_HEADER, TraceHeader, TraceSession};
pub use reference::{
    AcquiredDocuments, DocumentSummary, LayerReference, ReferenceEntry, ReferenceSet,
    ReferenceSource, acquire_documents, document_digest, load_references, parse_documents,
    summarise_document,
};
pub use report::{
    CheckRow, CheckVerdict, CorimInfo, Counts, Coverage, Diagnostic, DiagnosticLevel, HopReport,
    Layer, LayerReport, MeasType, OverallReport, ProbeInfo, REPORT_SCHEMA, ReferenceSummary, Rule,
    SourceRef, TraceReport, Verdict,
};
pub use tls::TlsPolicy;
