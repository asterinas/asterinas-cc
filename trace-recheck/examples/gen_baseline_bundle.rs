//! Generates a demo local CoRIM bundle for trying the "local baseline" import.
//!
//! Usage:
//!   cargo run -p trace-recheck --example gen_baseline_bundle -- <output.tar.gz>
//!
//! The documents are unsigned COSE_Sign1 envelopes. The client unwraps the
//! envelope but never verifies the signature, so an empty signature is enough.
//! The digests are deterministic placeholders: they let the import flow list
//! the documents, but a real comparison only passes once the values are
//! replaced with the ones the attestation result reports.

use std::path::{Path, PathBuf};

use ciborium::value::{Integer, Value as Cbor};
use coset::{CborSerializable, CoseSign1Builder};
use trace_recheck::reference::{ReferenceSource, load_references};

fn int(value: i32) -> Cbor {
    Cbor::Integer(Integer::from(value))
}

fn text(value: &str) -> Cbor {
    Cbor::Text(value.to_string())
}

fn map(entries: Vec<(Cbor, Cbor)>) -> Cbor {
    Cbor::Map(entries)
}

fn digest(algorithm: i32, bytes: &[u8]) -> Cbor {
    Cbor::Array(vec![int(algorithm), Cbor::Bytes(bytes.to_vec())])
}

fn digest_value(value: Cbor) -> Cbor {
    map(vec![(int(0), Cbor::Array(vec![value]))])
}

fn text_value(value: &str) -> Cbor {
    map(vec![(int(0), text(value))])
}

/// Builds one reference triple: `[environment, [measurement]]`.
///
/// The reader derives the measurement name from the class identifier, so one
/// triple carries exactly one measurement.
fn triple(vendor: &str, model: &str, values: Cbor) -> Cbor {
    Cbor::Array(vec![
        map(vec![(
            int(0),
            map(vec![(int(1), text(vendor)), (int(2), text(model))]),
        )]),
        Cbor::Array(vec![map(vec![(int(0), text(model)), (int(1), values)])]),
    ])
}

fn envelope(corim_id: &str, triples: Vec<Cbor>) -> Vec<u8> {
    let manifest = map(vec![(int(4), map(vec![(int(0), Cbor::Array(triples))]))]);
    let mut manifest_bytes = Vec::new();
    ciborium::into_writer(&manifest, &mut manifest_bytes).expect("encode manifest");

    let root = map(vec![
        (int(0), text(corim_id)),
        (int(1), Cbor::Array(vec![Cbor::Bytes(manifest_bytes)])),
    ]);
    let mut payload = Vec::new();
    ciborium::into_writer(&root, &mut payload).expect("encode corim");

    CoseSign1Builder::new()
        .payload(payload)
        .build()
        .to_vec()
        .expect("encode cose envelope")
}

fn platform_document() -> Vec<u8> {
    // 48-byte SHA-384 registers, plus a version entry and a policy flag.
    envelope(
        "corim-platform-demo",
        vec![
            triple("hypercvm", "mrtd", digest_value(digest(-43, &[0xaa; 48]))),
            triple("hypercvm", "rtmr0", digest_value(digest(-43, &[0xbb; 48]))),
            triple("hypercvm", "rtmr1", digest_value(digest(-43, &[0xcc; 48]))),
            triple("hypercvm", "rtmr2", digest_value(digest(-43, &[0xdd; 48]))),
            triple("hypercvm", "rtmr3", digest_value(digest(-43, &[0xee; 48]))),
            // Known attestation-result-absent baseline: parsed, then ignored.
            triple("hypercvm", "hypercvm", text_value("hypercvm-1.0.0")),
            triple("hypercvm", "require_debug_disabled", text_value("true")),
        ],
    )
}

fn host_document() -> Vec<u8> {
    const HOST: &str = "00000000-0000-0000-0000-000000000000";
    let mut triples = Vec::new();
    for index in 0..8_u8 {
        let model = format!("pcr{index}:sm3_256");
        triples.push(triple(
            HOST,
            &model,
            digest_value(digest(-16, &[0x10 + index; 32])),
        ));
    }
    // Known attestation-result-absent baseline: parsed, then ignored.
    triples.push(triple(
        HOST,
        "pcr-baseline",
        digest_value(digest(-16, &[0x22; 32])),
    ));
    envelope("corim-host-demo", triples)
}

fn application_document() -> Vec<u8> {
    // A leading slash in the model turns the class id into
    // `<image>//<path>`, which classifies the document as the app layer.
    envelope(
        "corim-app-demo",
        vec![
            triple(
                "gateway",
                "/bin/tng",
                digest_value(digest(-16, &[0x33; 32])),
            ),
            triple(
                "engine",
                "/bin/vllm",
                digest_value(digest(-16, &[0x44; 32])),
            ),
        ],
    )
}

fn gpu_document() -> Vec<u8> {
    envelope(
        "corim-gpu-demo",
        vec![triple(
            "NVIDIA",
            "NVIDIA H20",
            digest_value(digest(-43, &[0x55; 48])),
        )],
    )
}

fn write_bundle(path: &Path, documents: &[(&str, Vec<u8>)]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::File::create(path)?;
    let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::default());
    let mut builder = tar::Builder::new(encoder);
    for (id, bytes) in documents {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append_data(&mut header, format!("corims/{id}.cose"), bytes.as_slice())?;
    }
    builder.finish()?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("reference-baseline-demo.tar.gz"));

    let documents = vec![
        ("corim-platform-demo", platform_document()),
        ("corim-host-demo", host_document()),
        ("corim-app-demo", application_document()),
        ("corim-gpu-demo", gpu_document()),
    ];
    write_bundle(&output, &documents)?;

    // Read the bundle back through the same code path the GUI uses, so a
    // malformed document fails here instead of in the import dialog.
    let references = load_references(
        &ReferenceSource::Bundle {
            path: output.clone(),
        },
        &[],
    )?;

    println!("bundle: {}", output.display());
    println!("documents: {}", references.corims.len());
    for info in &references.corims {
        println!(
            "  {} layer={} entries={}",
            info.corim_id,
            info.layer.as_str(),
            info.entries
        );
    }
    for (layer, reference) in &references.layers {
        println!(
            "layer {}: {} entries",
            layer.as_str(),
            reference.entries.len()
        );
    }
    Ok(())
}
