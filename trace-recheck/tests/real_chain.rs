//! Manual end-to-end check against a real deployment.
//!
//! Ignored by default because it needs a live reference value service and a
//! recorded attestation result:
//!
//! ```text
//! TRACE_EAR_FIXTURE=/path/to/ear.json \
//! RVS_URL=https://rvs.example:30524 \
//! RVS_TENANT=<tenant-uuid> \
//! RVS_API_KEY=<key> \
//! cargo test -p trace-recheck --test real_chain -- --ignored --nocapture
//! ```

use std::collections::BTreeMap;

use trace_recheck::{
    CollectedEar, CompareOptions, Layer, ReferenceSource, TlsPolicy, compare, load_references,
};

fn fixture() -> Option<(CollectedEar, String, String, String)> {
    let path = std::env::var("TRACE_EAR_FIXTURE").ok()?;
    let raw = std::fs::read_to_string(path).expect("read fixture");
    let value: serde_json::Value = serde_json::from_str(&raw).expect("fixture json");
    let ear = CollectedEar {
        attestation_id: value["attestation_id"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        app_name: value["app_name"].as_str().unwrap_or_default().to_string(),
        created_at: value["created_at"].as_str().unwrap_or_default().to_string(),
        token: value["token"].as_str().expect("token").to_string(),
    };
    let url = std::env::var("RVS_URL").ok()?;
    let tenant = std::env::var("RVS_TENANT").ok()?;
    let key = std::env::var("RVS_API_KEY").ok()?;
    Some((ear, url, tenant, key))
}

#[test]
#[ignore = "requires a live reference value service"]
fn real_chain_scopes_references_to_one_hop() {
    let Some((ear, url, tenant, key)) = fixture() else {
        return;
    };
    let ears = vec![ear];
    let references = load_references(
        &ReferenceSource::Rvs {
            base_url: url,
            tenant_id: tenant,
            api_key: Some(key),
            tls: TlsPolicy::AcceptAny,
        },
        &ears,
    )
    .expect("load references");

    let loaded: BTreeMap<&str, usize> = references
        .layers
        .iter()
        .map(|(layer, values)| (layer.as_str(), values.entries.len()))
        .collect();
    println!("loaded reference entries per layer: {loaded:?}");

    let corims: Vec<(&str, &str, usize)> = references
        .corims
        .iter()
        .map(|info| (info.corim_id.as_str(), info.layer.as_str(), info.entries))
        .collect();
    println!("reported entries per document: {corims:?}");

    let report = compare(
        &"0".repeat(64),
        &ears,
        &references,
        &CompareOptions {
            expected_hops: Some(1),
            timestamp: false,
        },
    )
    .expect("compare");

    let hop = &report.hops[0];
    for layer in &hop.layers {
        println!(
            "{}: {} rows · corims {:?}",
            layer.layer.as_str(),
            layer.checks.len(),
            layer.corim_ids
        );
    }
    println!("counts: {:?}", report.overall.counts);
    println!("diagnostics: {:?}", report.diagnostics);

    let gpu = hop
        .layers
        .iter()
        .find(|layer| layer.layer == Layer::Gpu)
        .expect("gpu layer missing from the report");
    assert_eq!(gpu.checks.len(), 8, "expected 8 devices");

    assert!(
        !report
            .diagnostics
            .iter()
            .any(|item| item.code == "reference_metadata_missing"),
        "the fixture records its documents, so no fallback should happen"
    );
}
