import { describe, expect, it } from "vitest";
import {
  aggregateGroup,
  buildHopView,
  diagnosticsOf,
  normaliseValue,
  overviewOf,
  rowValues,
  summariseRows,
} from "./attestationGroups";
import type { TraceCheckRow, TraceLayerReport, TraceReport } from "./tauri";

function row(overrides: Partial<TraceCheckRow> & { name: string }): TraceCheckRow {
  return {
    id: `id-${overrides.name}`,
    layer: "platform",
    rule: "digest_eq",
    claim_matched: true,
    reference_matched: true,
    verdict: "pass",
    ...overrides,
  } as TraceCheckRow;
}

function layer(layerName: TraceLayerReport["layer"], checks: TraceCheckRow[]): TraceLayerReport {
  return { layer: layerName, corim_ids: ["corim-1"], checks };
}

function report(overrides: Partial<TraceReport> = {}): TraceReport {
  const empty = {
    total: 0,
    passed: 0,
    failed: 0,
    reference_mismatch: 0,
    self_inconsistent: 0,
    missing_claim: 0,
    unsupported: 0,
  };
  return {
    schema: "tng-trace-report/v1",
    probe: { nonce: "ab".repeat(32) },
    coverage: { observed: 1, expected: 1, complete: true },
    hops: [],
    overall: { verdict: "pass", counts: empty },
    references: { mode: "rvs", source: "rvs", verified: false, corims: [] },
    diagnostics: [],
    ...overrides,
  };
}

describe("aggregateGroup", () => {
  it("把任意不一致放在最前面", () => {
    const result = aggregateGroup([
      row({ name: "mrtd", verdict: "pass" }),
      row({ name: "rtmr0", verdict: "reference_mismatch" }),
    ]);
    expect(result.tone).toBe("fail");
    expect(result.result).toBe("不一致 1 项");
  });

  it("全部不参与复核时给出中性结论", () => {
    const result = aggregateGroup([row({ name: "eventlog", verdict: "unsupported" })]);
    expect(result.tone).toBe("neutral");
    expect(result.result).toBe("不参与离线复核");
  });

  it("只有缺失核验项时给出缺失结论", () => {
    const result = aggregateGroup([
      row({ name: "mrtd", verdict: "pass" }),
      row({ name: "hypercvm", verdict: "missing_claim" }),
    ]);
    expect(result.tone).toBe("warn");
    expect(result.result).toBe("缺失 1 项");
  });

  it("非授权项按不一致聚合", () => {
    const result = aggregateGroup([
      row({ name: "mrtd", verdict: "pass" }),
      row({ name: "envoy-epp:v0.2.19", verdict: "missing_reference" }),
    ]);
    expect(result.tone).toBe("fail");
    expect(result.result).toBe("不一致 1 项");
  });

  it("一致与不参与复核混合时仍算一致并标注", () => {
    const result = aggregateGroup([
      row({ name: "mrtd", verdict: "pass" }),
      row({ name: "eventlog", verdict: "unsupported" }),
    ]);
    expect(result.tone).toBe("pass");
    expect(result.result).toBe("一致");
    expect(result.note).toContain("1 项不参与离线复核");
  });
});

describe("summariseRows", () => {
  it("逐类列出计数", () => {
    const text = summariseRows([
      row({ name: "mrtd", verdict: "pass" }),
      row({ name: "hypercvm", verdict: "missing_claim" }),
    ]);
    expect(text).toBe("1 项一致 · 1 项缺失核验项");
  });

  it("非授权项计入不一致计数", () => {
    const text = summariseRows([
      row({ name: "mrtd", verdict: "pass" }),
      row({ name: "envoy-epp:v0.2.19", verdict: "missing_reference" }),
    ]);
    expect(text).toBe("1 项一致 · 1 项不一致");
  });
});

describe("buildHopView", () => {
  it("平台层按核验语义分组", () => {
    const view = buildHopView({
      attestation_id: "a1",
      app_name: "engine",
      created_at: "t",
      verdict: "pass",
      counts: {
        total: 3,
        passed: 3,
        failed: 0,
        reference_mismatch: 0,
        self_inconsistent: 0,
        missing_claim: 0,
        unsupported: 0,
      },
      layers: [
        layer("platform", [
          row({ name: "mrtd", layer: "platform" }),
          row({ name: "rtmr0", layer: "platform" }),
          row({ name: "hypercvm", layer: "platform" }),
        ]),
      ],
    });
    expect(view.layers[0].label).toBe("平台层");
    expect(view.layers[0].groups.map((group) => group.label)).toEqual(["VMM 度量", "VMM 版本"]);
    expect(view.layers[0].groups[0].rows).toHaveLength(2);
  });

  it("宿主层把 PCR 基线与 PCR 值分开", () => {
    const view = buildHopView({
      attestation_id: "a1",
      app_name: "tng",
      created_at: "t",
      verdict: "pass",
      counts: {
        total: 2,
        passed: 2,
        failed: 0,
        reference_mismatch: 0,
        self_inconsistent: 0,
        missing_claim: 0,
        unsupported: 0,
      },
      layers: [
        layer("host", [
          row({ name: "pcr_0", layer: "host" }),
          row({ name: "pcr-baseline", layer: "host" }),
        ]),
      ],
    });
    expect(view.layers[0].groups.map((group) => group.label)).toEqual(["TPM PCR", "PCR 基线"]);
  });

  it("应用层按容器分组", () => {
    const view = buildHopView({
      attestation_id: "a1",
      app_name: "engine",
      created_at: "t",
      verdict: "pass",
      counts: {
        total: 3,
        passed: 3,
        failed: 0,
        reference_mismatch: 0,
        self_inconsistent: 0,
        missing_claim: 0,
        unsupported: 0,
      },
      layers: [
        layer("application", [
          row({
            name: "image_digest",
            layer: "application",
            source: {
              corim_id: "c1",
              class_id: "engine/registry.example:9443/team/tng:00000000",
            },
          }),
          row({
            name: "/usr/local/bin/tng",
            layer: "application",
            source: {
              corim_id: "c1",
              class_id: "engine/registry.example:9443/team/tng:00000000//usr/local/bin/tng",
            },
          }),
          row({
            name: "/usr/local/bin/vllm",
            layer: "application",
            source: {
              corim_id: "c2",
              class_id: "engine/registry.example:9443/vllm/vllm-openai:v0.35.0//usr/local/bin/vllm",
            },
          }),
        ]),
      ],
    });
    const groups = view.layers[0].groups;
    expect(groups.map((group) => group.label)).toEqual(["tng:00000000", "vllm-openai:v0.35.0"]);
    expect(groups[0].rows).toHaveLength(2);
    expect(groups[0].members).toContain("/usr/local/bin/tng");
  });

  it("参考值文档按分组归属", () => {
    const view = buildHopView({
      attestation_id: "a1",
      app_name: "engine",
      created_at: "t",
      verdict: "pass",
      counts: {
        total: 3,
        passed: 3,
        failed: 0,
        reference_mismatch: 0,
        self_inconsistent: 0,
        missing_claim: 0,
        unsupported: 0,
      },
      layers: [
        layer("application", [
          row({
            name: "image_digest",
            layer: "application",
            source: {
              corim_id: "doc-tng",
              class_id: "engine/registry.example:9443/team/tng:00000000",
            },
          }),
          row({
            name: "/usr/local/bin/tng",
            layer: "application",
            source: {
              corim_id: "doc-tng",
              class_id: "engine/registry.example:9443/team/tng:00000000//usr/local/bin/tng",
            },
          }),
          row({
            name: "image_digest",
            layer: "application",
            source: {
              corim_id: "doc-vllm",
              class_id: "engine/registry.example:9443/vllm/vllm-openai:v0.35.0",
            },
          }),
        ]),
      ],
    });
    const groups = view.layers[0].groups;
    expect(groups.find((group) => group.label === "tng:00000000")?.corimIds).toEqual(["doc-tng"]);
    expect(groups.find((group) => group.label === "vllm-openai:v0.35.0")?.corimIds).toEqual([
      "doc-vllm",
    ]);
  });

  it("组内没有逐项来源时回退层文档标识", () => {
    const view = buildHopView({
      attestation_id: "a1",
      app_name: "engine",
      created_at: "t",
      verdict: "pass",
      counts: {
        total: 1,
        passed: 1,
        failed: 0,
        reference_mismatch: 0,
        self_inconsistent: 0,
        missing_claim: 0,
        unsupported: 0,
      },
      layers: [layer("platform", [row({ name: "debug_disabled", layer: "platform" })])],
    });
    expect(view.layers[0].groups[0].corimIds).toEqual(["corim-1"]);
  });

  it("GPU 层按型号分组并列出每台设备", () => {
    const view = buildHopView({
      attestation_id: "a1",
      app_name: "engine",
      created_at: "t",
      verdict: "pass",
      counts: {
        total: 2,
        passed: 2,
        failed: 0,
        reference_mismatch: 0,
        self_inconsistent: 0,
        missing_claim: 0,
        unsupported: 0,
      },
      layers: [
        layer("gpu", [
          row({
            name: "GPU-a",
            layer: "gpu",
            rule: "required_true",
            claim_value: "NVIDIA H20 · 570.133.20",
            cluster_expected: "NVIDIA H20",
            local_expected: "NVIDIA H20",
          }),
          row({
            name: "GPU-b",
            layer: "gpu",
            rule: "required_true",
            claim_value: "NVIDIA H20 · 570.133.20",
            cluster_expected: "NVIDIA H20",
            local_expected: "NVIDIA H20",
          }),
        ]),
      ],
    });
    const groups = view.layers[0].groups;
    expect(groups).toHaveLength(1);
    expect(groups[0].label).toBe("NVIDIA H20");
    // 项数由成员摘要统一给出，GPU 摘要只保留驱动版本。
    expect(groups[0].members).toBe("驱动 570.133.20");
    expect(groups[0].rows).toHaveLength(2);
  });

  it("未登记的度量项落在兜底分组", () => {
    const view = buildHopView({
      attestation_id: "a1",
      app_name: "tng",
      created_at: "t",
      verdict: "pass",
      counts: {
        total: 1,
        passed: 1,
        failed: 0,
        reference_mismatch: 0,
        self_inconsistent: 0,
        missing_claim: 0,
        unsupported: 0,
      },
      layers: [layer("platform", [row({ name: "unknown_measurement" })])],
    });
    expect(view.layers[0].groups[0].label).toBe("其他度量");
    expect(view.layers[0].groups[0].members).toBe("unknown_measurement");
  });

  it("层按固定顺序输出", () => {
    const view = buildHopView({
      attestation_id: "a1",
      app_name: "tng",
      created_at: "t",
      verdict: "pass",
      counts: {
        total: 2,
        passed: 2,
        failed: 0,
        reference_mismatch: 0,
        self_inconsistent: 0,
        missing_claim: 0,
        unsupported: 0,
      },
      layers: [layer("gpu", [row({ name: "GPU-a", layer: "gpu" })]), layer("platform", [])],
    });
    expect(view.layers.map((item) => item.layer)).toEqual(["platform", "gpu"]);
  });
});

describe("rowValues", () => {
  it("三者一致时合并", () => {
    const values = rowValues(
      row({
        name: "mrtd",
        claim_value: "SHA384:AABB",
        cluster_expected: "aabb",
        local_expected: "aabb",
      }),
    );
    expect(values.merged).toBe(true);
    expect(values.mergedText).toBe("SHA384:AABB");
  });

  it("版本行三列都是 tag 时合并为单列", () => {
    const values = rowValues(
      row({
        name: "tng:00000000",
        layer: "application",
        rule: "version_eq",
        claim_value: "00000000",
        cluster_expected: "00000000",
        local_expected: "00000000",
      }),
    );
    expect(values.merged).toBe(true);
    expect(values.mergedText).toBe("00000000");
    expect(values.mergedText).not.toMatch(/^[0-9a-f]{32,}$/);
  });

  it("不一致时拆开并给出差异片段", () => {
    const values = rowValues(
      row({
        name: "pcr_1",
        claim_value: "8cfa1996",
        cluster_expected: "8cfa1996",
        local_expected: "3b7d0e14",
      }),
    );
    expect(values.merged).toBe(false);
    expect(values.diff).toBeDefined();
    expect(values.diff?.prefix).toBe("");
  });

  it("任一取值缺失时不合并", () => {
    const values = rowValues(
      row({
        name: "hypercvm",
        claim_value: undefined,
        cluster_expected: "v1",
        local_expected: "v1",
      }),
    );
    expect(values.merged).toBe(false);
    expect(values.observed).toBe("—");
  });
});

describe("normaliseValue", () => {
  it("去算法前缀并忽略大小写", () => {
    expect(normaliseValue("SHA384:AABB")).toBe("aabb");
    expect(normaliseValue("570.133.20")).toBe("570.133.20");
  });
});

describe("overviewOf", () => {
  it("给出四组指标并逐类拆分核验项", () => {
    const view = overviewOf(
      report({
        hops: [
          {
            attestation_id: "a1",
            app_name: "tng",
            created_at: "t",
            verdict: "pass",
            counts: {
              total: 2,
              passed: 1,
              failed: 0,
              reference_mismatch: 0,
              self_inconsistent: 0,
              missing_claim: 1,
              unsupported: 0,
            },
            layers: [layer("platform", [])],
          },
        ],
        overall: {
          verdict: "pass",
          counts: {
            total: 2,
            passed: 1,
            failed: 0,
            reference_mismatch: 0,
            self_inconsistent: 0,
            missing_claim: 1,
            unsupported: 0,
          },
        },
        references: {
          mode: "rvs",
          source: "rvs",
          verified: false,
          corims: [{ corim_id: "c1", layer: "platform", entries: 4 }],
        },
      }),
    );
    expect(view.hopText).toBe("1 / 1");
    expect(view.hopNote).toBe("链路完整");
    expect(view.layerCoverage.find((item) => item.label === "平台层")?.covered).toBe(1);
    expect(view.referenceNote).toContain("4 个条目");
    expect(view.checkParts).toEqual(["1 一致", "1 缺失核验项"]);
  });

  it("没有报告时给出空态", () => {
    const view = overviewOf(undefined);
    expect(view.hopNote).toBe("尚未发起对比");
    expect(view.checkTotal).toBe(0);
  });

  it("参考值条目数可与对比行数不同，并单独列出非授权项", () => {
    const view = overviewOf(
      report({
        hops: [
          {
            attestation_id: "a1",
            app_name: "tng",
            created_at: "t",
            verdict: "fail",
            counts: {
              total: 1,
              passed: 0,
              failed: 0,
              reference_mismatch: 0,
              self_inconsistent: 0,
              missing_claim: 0,
              missing_reference: 1,
              unsupported: 0,
            },
            layers: [layer("platform", [])],
          },
        ],
        overall: {
          verdict: "fail",
          counts: {
            total: 1,
            passed: 0,
            failed: 0,
            reference_mismatch: 0,
            self_inconsistent: 0,
            missing_claim: 0,
            missing_reference: 1,
            unsupported: 0,
          },
        },
        references: {
          mode: "rvs",
          source: "rvs",
          verified: false,
          corims: [{ corim_id: "c1", layer: "platform", entries: 7 }],
        },
      }),
    );
    expect(view.referenceNote).toContain("7 个条目");
    expect(view.checkTotal).toBe(1);
    expect(view.checkParts).toEqual(["1 非授权项"]);
  });
});

describe("diagnosticsOf", () => {
  it("提取层覆盖缺口与参考值回退", () => {
    const view = diagnosticsOf(
      report({
        diagnostics: [
          { level: "info", code: "layer_without_reference", message: "layer gpu has no reference" },
          { level: "info", code: "reference_metadata_missing", message: "fallback" },
          { level: "info", code: "signature_not_checked", message: "no signature" },
        ],
      }),
    );
    expect(view.layersWithoutReference).toEqual(["layer gpu has no reference"]);
    expect(view.referenceFallback).toBe(true);
  });
});
