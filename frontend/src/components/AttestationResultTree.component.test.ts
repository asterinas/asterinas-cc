import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import { Tooltip } from "ant-design-vue";
import AttestationResultTree from "./AttestationResultTree.vue";
import { formatTraceTimestamp } from "../traceTime";
import type {
  TraceCheckRow,
  TraceCounts,
  TraceHopReport,
  TraceLayer,
  TraceLayerReport,
  TraceReport,
} from "../tauri";

const emptyCounts: TraceCounts = {
  total: 0,
  passed: 0,
  failed: 0,
  reference_mismatch: 0,
  self_inconsistent: 0,
  missing_claim: 0,
  unsupported: 0,
};

function counts(partial: Partial<TraceCounts>): TraceCounts {
  return { ...emptyCounts, ...partial };
}

function check(overrides: Partial<TraceCheckRow> & { name: string }): TraceCheckRow {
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

function layer(
  layerName: TraceLayer,
  checks: TraceCheckRow[],
  corimIds: string[] = ["00000000-0000-0000-0000-000000000011"],
): TraceLayerReport {
  return { layer: layerName, corim_ids: corimIds, checks };
}

function hop(overrides: Partial<TraceHopReport> = {}): TraceHopReport {
  return {
    attestation_id: "00000000-0000-0000-0000-000000000012",
    app_name: "engine",
    created_at: "2026-12-13T14:14:28+00:00",
    verdict: "pass",
    counts: counts({ total: 3, passed: 3 }),
    layers: [layer("platform", [check({ name: "mrtd" })])],
    ...overrides,
  };
}

function report(overrides: Partial<TraceReport> = {}): TraceReport {
  return {
    schema: "tng-trace-report/v1",
    probe: { nonce: "ab".repeat(32) },
    coverage: { observed: 1, expected: 1, complete: true },
    hops: [hop()],
    overall: { verdict: "pass", counts: counts({ total: 3, passed: 3 }) },
    references: {
      mode: "rvs",
      source: "rvs",
      verified: false,
      corims: [{ corim_id: "c1", layer: "platform", entries: 4 }],
    },
    diagnostics: [],
    ...overrides,
  };
}

function mountTree(value?: TraceReport, probeNonce?: string, comparisonTime?: string) {
  return mount(AttestationResultTree, {
    props: { report: value, probeNonce, comparisonTime },
    global: { components: { "a-tooltip": Tooltip } },
  });
}

function gpuRows(count: number): TraceCheckRow[] {
  return Array.from({ length: count }, (_unused, index) =>
    check({
      name: `GPU-${index.toString().padStart(8, "0")}-aaaaaaaa-bbbbbbbb`,
      layer: "gpu",
      rule: "required_true",
      claim_value: "NVIDIA H20 · 570.133.20",
      cluster_expected: "NVIDIA H20",
      local_expected: "NVIDIA H20",
    }),
  );
}

describe("AttestationResultTree 概览", () => {
  it("给出四组指标", () => {
    const view = mountTree(report());
    expect(view.get("[data-test=overview-hops]").text()).toContain("1 / 1");
    expect(view.get("[data-test=overview-hops]").text()).toContain("链路完整");
    expect(view.get("[data-test=overview-layers]").text()).toContain("平台 1");
    expect(view.get("[data-test=overview-references]").text()).toContain("1 个文档");
    expect(view.get("[data-test=overview-references]").text()).toContain("4 个条目");
    expect(view.get("[data-test=overview-checks]").text()).toContain("3 项");
  });

  it("概览标明触发方式，缺省时显示占位", () => {
    const withTrigger = (trigger: "manual" | "scheduled") =>
      mount(AttestationResultTree, {
        props: { report: report(), trigger },
        global: { components: { "a-tooltip": Tooltip } },
      });

    expect(withTrigger("scheduled").get("[data-test=verdict-trigger]").text()).toBe("定期");
    expect(withTrigger("manual").get("[data-test=verdict-trigger]").text()).toBe("手动");
    // 没有存档记录时不能臆造触发方式。
    expect(mountTree(report()).get("[data-test=verdict-trigger]").text()).toBe("—");
  });

  it("缺失核验项单独列出，不并进一致计数", () => {
    const view = mountTree(
      report({
        overall: { verdict: "pass", counts: counts({ total: 2, passed: 1, missing_claim: 1 }) },
      }),
    );
    const text = view.get("[data-test=overview-checks]").text();
    expect(text).toContain("1 一致");
    expect(text).toContain("1 缺失核验项");
  });

  it("层覆盖缺口与参考值回退都显式说明", () => {
    const view = mountTree(
      report({
        diagnostics: [
          { level: "info", code: "layer_without_reference", message: "layer gpu has no reference" },
          { level: "info", code: "reference_metadata_missing", message: "fallback" },
        ],
      }),
    );
    expect(view.get("[data-test=overview-layer-gap]").text()).toContain("未纳入对比");
    expect(view.get("[data-test=overview-fallback]").text()).toContain("回退");
  });
});

describe("AttestationResultTree 结论", () => {
  it("先声明安全通道已建立，再给覆盖度", () => {
    const view = mountTree(report(), "0a2419a606a9");
    expect(view.get("[data-test=security-channel]").text()).toContain("安全通道已建立");
    expect(view.get("[data-test=security-channel]").text()).toContain("1 条证明记录");
    expect(view.get("[data-test=coverage]").text()).toContain("链路完整");
  });

  it("没有证明记录时不声明安全通道", () => {
    const view = mountTree(
      report({ hops: [], coverage: { observed: 0, expected: 1, complete: false } }),
    );
    expect(view.find("[data-test=security-channel]").exists()).toBe(false);
    expect(view.get("[data-test=headline]").text()).toBe("链路不完整，无法判定通过");
  });

  it("有证明记录但参考值不一致时结论为未通过", () => {
    const view = mountTree(
      report({
        overall: { verdict: "fail", counts: counts({ total: 1, reference_mismatch: 1 }) },
      }),
    );
    expect(view.get("[data-test=headline]").text()).toBe("对比未通过");
    expect(view.get("[data-test=security-channel]").text()).toContain("安全通道已建立");
  });
});

describe("AttestationResultTree 明细", () => {
  it("逐项明细默认收起", () => {
    const view = mountTree(report());
    expect(view.findAll("[data-test=group]")).toHaveLength(1);
    expect(view.findAll("[data-test=item-row]")).toHaveLength(0);
  });

  it("展开分组后一致项合并为一列", async () => {
    const view = mountTree(
      report({
        hops: [
          hop({
            layers: [
              layer("platform", [
                check({
                  name: "mrtd",
                  claim_value: "aabb",
                  cluster_expected: "aabb",
                  local_expected: "aabb",
                }),
              ]),
            ],
          }),
        ],
      }),
    );
    await view.get("[data-test=group-row]").trigger("click");
    const row = view.get("[data-test=item-row]");
    // 度量项 + 合并后的观测值/期望值 + 结果
    expect(row.findAll("td")).toHaveLength(3);
    expect(view.get(".items-table thead").text()).toContain("观测值 = 期望值");
    expect(row.text()).toContain("aabb");
  });

  it("展开分组后不一致项拆成三列并标出差异", async () => {
    const view = mountTree(
      report({
        hops: [
          hop({
            layers: [
              layer("host", [
                check({
                  name: "pcr_1",
                  layer: "host",
                  verdict: "reference_mismatch",
                  reference_matched: false,
                  claim_value: "8cfa1996",
                  cluster_expected: "8cfa1996",
                  local_expected: "3b7d0e14",
                }),
              ]),
            ],
          }),
        ],
      }),
    );
    await view.get("[data-test=group-row]").trigger("click");
    const row = view.get("[data-test=item-row]");
    // 度量项 + 观测值 + 集群期望值 + 本地期望值 + 结果
    expect(row.findAll("td")).toHaveLength(5);
    expect(row.get("del").text()).toBe("3b7d0e14");
    expect(row.text()).toContain("参考值不一致");
  });

  it("渲染行内说明", async () => {
    const view = mountTree(
      report({
        hops: [
          hop({
            layers: [
              layer("platform", [
                check({
                  name: "eventlog",
                  verdict: "unsupported",
                  claim_value: undefined,
                  note: "该度量项无法离线复核",
                }),
              ]),
            ],
          }),
        ],
      }),
    );
    await view.get("[data-test=group-row]").trigger("click");
    expect(view.get("[data-test=row-note]").text()).toContain("无法离线复核");
  });

  it("无法离线复核的项以中性样式呈现且不影响结论", async () => {
    const view = mountTree(
      report({
        hops: [
          hop({
            layers: [
              layer("platform", [
                check({ name: "eventlog", verdict: "unsupported", claim_value: undefined }),
              ]),
            ],
          }),
        ],
      }),
    );
    const group = view.get("[data-test=group]");
    expect(group.text()).toContain("不参与离线复核");
    expect(group.get(".pill").attributes("data-tone")).toBe("neutral");
    expect(view.get("[data-test=headline]").text()).toBe("对比通过");
  });
});

describe("AttestationResultTree GPU 层", () => {
  it("逐台列出全部设备，不出现聚合省略行", async () => {
    const view = mountTree(
      report({
        hops: [
          hop({
            layers: [layer("gpu", gpuRows(8), ["00000000-0000-0000-0000-000000000015"])],
          }),
        ],
      }),
    );
    const groups = view.findAll("[data-test=group]");
    expect(groups).toHaveLength(1);
    expect(groups[0].get("[data-test=group-members]").text()).toBe("成员（8 项）：驱动 570.133.20");

    await groups[0].get("[data-test=group-row]").trigger("click");
    expect(view.findAll("[data-test=item-row]")).toHaveLength(8);
    expect(view.text()).not.toContain("其余");
  });

  it("设备名不截断，并提供完整名称的悬停提示", async () => {
    const view = mountTree(
      report({ hops: [hop({ layers: [layer("gpu", gpuRows(2), ["c-gpu"])] })] }),
    );
    await view.get("[data-test=group-row]").trigger("click");
    const names = view.findAll("[data-test=item-name]");
    expect(names[0].text()).toBe("GPU-00000000-aaaaaaaa-bbbbbbbb");
    expect(names[0].attributes("title")).toBe("GPU-00000000-aaaaaaaa-bbbbbbbb");
  });

  it("某跳不含 GPU 层时不渲染该层", () => {
    const view = mountTree(report());
    expect(view.findAll("[data-test=layer]").map((item) => item.text())).not.toContain("GPU 层");
  });
});

describe("AttestationResultTree 跳折叠", () => {
  it("点击三角箭头收起整跳明细，再点恢复", async () => {
    const view = mountTree(report());
    expect(view.findAll("[data-test=layer]")).toHaveLength(1);

    const toggle = view.get("[data-test=hop-toggle]");
    expect(toggle.attributes("aria-expanded")).toBe("true");

    await toggle.trigger("click");
    expect(view.findAll("[data-test=layer]")).toHaveLength(0);
    expect(view.get("[data-test=hop-toggle]").attributes("aria-expanded")).toBe("false");
    // 收起后跳头仍保留，便于再次展开。
    expect(view.get("[data-test=hop]").text()).toContain("engine");

    await view.get("[data-test=hop-toggle]").trigger("click");
    expect(view.findAll("[data-test=layer]")).toHaveLength(1);
  });

  it("只折叠被点击的那一跳", async () => {
    const view = mountTree(
      report({
        hops: [
          hop({ attestation_id: "hop-1", app_name: "gateway" }),
          hop({ attestation_id: "hop-2", app_name: "engine" }),
        ],
      }),
    );
    const toggles = view.findAll("[data-test=hop-toggle]");
    expect(toggles).toHaveLength(2);
    // 前两跳按链路角色给固定标题，应用名跟在后面。
    const titles = view.findAll(".hop-head h3").map((node) => node.text());
    expect(titles).toEqual(["网关 TEE：gateway", "引擎 TEE：engine"]);
    // 折叠开关是三角箭头，不再显示跳标号数字。
    expect(toggles[0].text()).toBe("▶");

    await toggles[0].trigger("click");
    const layers = view.findAll("[data-test=layer]");
    expect(layers).toHaveLength(1);
    expect(view.findAll("[data-test=hop]")[1].findAll("[data-test=layer]")).toHaveLength(1);
  });
});

describe("AttestationResultTree 参考值文档", () => {
  const corimId = "00000000-0000-0000-0000-000000000013";

  it("按分组显示完整文档标识，层标题不再显示", () => {
    const view = mountTree(
      report({
        hops: [
          hop({
            layers: [
              layer(
                "platform",
                [
                  check({
                    name: "mrtd",
                    source: { corim_id: corimId, class_id: "hypercvm/mrtd" },
                  }),
                ],
                [corimId],
              ),
            ],
          }),
        ],
      }),
    );

    const refs = view.findAll("[data-test=group-ref]");
    expect(refs).toHaveLength(1);
    expect(refs[0].text()).toContain(corimId);
    // 完整展示，不截断成省略号。
    expect(refs[0].text()).not.toContain("…");
    expect(view.find(".layer-head").text()).not.toContain(corimId);
    expect(view.find(".layer-head").text()).not.toContain("参考值");
  });

  it("组内没有逐项来源时回退层文档标识", () => {
    const view = mountTree(
      report({
        hops: [
          hop({
            layers: [layer("platform", [check({ name: "debug_disabled" })], [corimId])],
          }),
        ],
      }),
    );
    expect(view.find("[data-test=group-ref]").text()).toContain(corimId);
  });

  it("分组表头为分组、参考值、结果三列", () => {
    const view = mountTree(report());
    const head = view.find(".group-head").text();
    expect(head).toContain("分组");
    expect(head).toContain("参考值");
    expect(head).toContain("结果");
    expect(head).not.toContain("项数");
    expect(view.find("[data-test=group]").find(".group-count").exists()).toBe(false);
  });

  it("多份文档在参考值列内各占一行，仍是同一个分组行", () => {
    const other = "00000000-0000-0000-0000-000000000014";
    const view = mountTree(
      report({
        hops: [
          hop({
            layers: [
              layer(
                "platform",
                [
                  check({
                    name: "mrtd",
                    source: { corim_id: corimId, class_id: "hypercvm/mrtd" },
                  }),
                  check({
                    name: "rtmr0",
                    source: { corim_id: other, class_id: "hypercvm/rtmr0" },
                  }),
                ],
                [corimId, other],
              ),
            ],
          }),
        ],
      }),
    );

    expect(view.findAll("[data-test=group]")).toHaveLength(1);
    const ids = view.findAll("[data-test=group-ref-id]");
    expect(ids.map((item) => item.text())).toEqual([corimId, other]);
  });

  it("展开后隐藏成员摘要行", async () => {
    const view = mountTree(
      report({
        hops: [
          hop({
            layers: [
              layer("platform", [
                check({ name: "mrtd", source: { corim_id: corimId, class_id: "hypercvm/mrtd" } }),
                check({
                  name: "rtmr0",
                  source: { corim_id: corimId, class_id: "hypercvm/rtmr0" },
                }),
              ]),
            ],
          }),
        ],
      }),
    );

    expect(view.get("[data-test=group-members]").text()).toBe("成员（2 项）：mrtd · rtmr0");

    await view.get("[data-test=group-row]").trigger("click");
    // 展开后成员行整行隐藏，成员名由明细表承担。
    expect(view.find("[data-test=group-members]").exists()).toBe(false);
    expect(view.findAll("[data-test=item-row]")).toHaveLength(2);
  });
});

describe("AttestationResultTree 应用层", () => {
  it("按容器分组并显示镜像与文件项", () => {
    const view = mountTree(
      report({
        hops: [
          hop({
            layers: [
              layer("application", [
                check({
                  name: "image_digest",
                  layer: "application",
                  source: {
                    corim_id: "c1",
                    class_id: "engine/registry.example:9443/team/tng:00000000",
                  },
                }),
                check({
                  name: "/usr/local/bin/tng",
                  layer: "application",
                  source: {
                    corim_id: "c1",
                    class_id: "engine/registry.example:9443/team/tng:00000000//usr/local/bin/tng",
                  },
                }),
              ]),
            ],
          }),
        ],
      }),
    );
    const groups = view.findAll("[data-test=group]");
    expect(groups).toHaveLength(1);
    expect(groups[0].text()).toContain("tng:00000000");
    expect(groups[0].get("[data-test=group-members]").text()).toContain("/usr/local/bin/tng");
  });

  it("摘要区展示对比时间，缺失时显示占位", () => {
    const withTime = mountTree(report(), undefined, "2026/12/14 10:03:04");
    expect(withTime.get("[data-test=verdict-time]").text()).toBe("2026/12/14 10:03:04");

    const withoutTime = mountTree(report());
    expect(withoutTime.get("[data-test=verdict-time]").text()).toBe("—");
  });

  it("表格外的标识完整展示，不使用省略号", () => {
    const nonce = "ab".repeat(32);
    const view = mountTree(report(), nonce);

    expect(view.get("[data-test=hop-id]").text()).toContain("00000000-0000-0000-0000-000000000012");
    expect(view.get("[data-test=verdict-nonce]").text()).toBe(nonce);
    expect(view.get("[data-test=verdict-nonce]").text()).not.toContain("…");
  });

  it("每跳采集时间按本地时区展示", () => {
    const view = mountTree(report());
    const text = view.get("[data-test=hop-id]").text();

    // 后端给的是 UTC 时间串，界面必须换成本地时间，且不再带 T/Z 或时区偏移。
    expect(text).toContain(formatTraceTimestamp("2026-12-13T14:14:28+00:00"));
    expect(text).not.toContain("2026-12-13T14:14:28");
    expect(text).not.toContain("+00:00");
  });

  it("表格内的取值保留完整文本，悬停可弹出完整哈希", async () => {
    const digest = "3f".repeat(32);
    const view = mountTree(
      report({
        hops: [
          hop({
            layers: [
              layer("platform", [
                check({
                  name: "mrtd",
                  claim_value: digest,
                  cluster_expected: digest,
                  local_expected: digest,
                }),
              ]),
            ],
          }),
        ],
      }),
    );
    await view.get("[data-test=group-row]").trigger("click");

    const cell = view.get("[data-test=item-value]");
    expect(cell.get(".cell-value").text()).toBe(digest);
    expect(cell.html()).not.toContain("…");
  });
});

describe("AttestationResultTree 非授权项与宿主占位", () => {
  it("把非授权项渲染为红色不一致并判失败", async () => {
    const view = mountTree(
      report({
        hops: [
          hop({
            verdict: "fail",
            counts: counts({ total: 1, missing_reference: 1 }),
            layers: [
              layer("application", [
                check({
                  name: "envoy-epp:v0.2.19",
                  layer: "application",
                  verdict: "missing_reference",
                  claim_matched: false,
                  reference_matched: false,
                }),
              ]),
            ],
          }),
        ],
        overall: { verdict: "fail", counts: counts({ total: 1, missing_reference: 1 }) },
      }),
    );
    expect(view.get("[data-test=headline]").text()).toBe("对比未通过");
    expect(view.get("[data-test=overview-checks]").text()).toContain("1 非授权项");
    await view.get("[data-test=group-row]").trigger("click");
    expect(view.get("[data-test=item-row] .pill").text()).toBe("非授权项");
    expect(view.get("[data-test=item-row] .pill").attributes("data-tone")).toBe("fail");
    expect(view.find("[data-test=row-note]").exists()).toBe(false);
  });

  it("缺失核验项保持黄色缺失且不影响对比通过", async () => {
    const view = mountTree(
      report({
        hops: [
          hop({
            verdict: "pass",
            counts: counts({ total: 1, missing_claim: 1 }),
            layers: [
              layer("application", [
                check({
                  name: "legacy:1",
                  layer: "application",
                  verdict: "missing_claim",
                  claim_matched: false,
                  reference_matched: false,
                }),
              ]),
            ],
          }),
        ],
        overall: { verdict: "pass", counts: counts({ total: 1, missing_claim: 1 }) },
      }),
    );
    expect(view.get("[data-test=headline]").text()).toBe("对比通过");
    await view.get("[data-test=group-row]").trigger("click");
    expect(view.get("[data-test=item-row] .pill").text()).toBe("缺失核验项");
    expect(view.get("[data-test=item-row] .pill").attributes("data-tone")).toBe("warn");
    expect(view.find("[data-test=row-note]").exists()).toBe(false);
  });

  it("证明值与参考值都无宿主层时显示宿主白盒模式占位", () => {
    const view = mountTree(
      report({
        hops: [hop({ layers: [layer("platform", [check({ name: "mrtd" })]), layer("host", [])] })],
      }),
    );
    const placeholder = view.get("[data-test=host-placeholder]");
    expect(placeholder.text()).toBe("宿主白盒模式，未度量");
  });

  it("参考值存在宿主条目时正常显示缺失核验项而非占位", () => {
    const view = mountTree(
      report({
        hops: [
          hop({
            layers: [
              layer("platform", [check({ name: "mrtd" })]),
              layer("host", [
                check({
                  name: "pcr_0",
                  layer: "host",
                  verdict: "missing_claim",
                  claim_matched: false,
                  reference_matched: false,
                }),
              ]),
            ],
          }),
        ],
      }),
    );
    expect(view.find("[data-test=host-placeholder]").exists()).toBe(false);
    const layers = view.findAll("[data-test=layer]").map((node) => node.text());
    expect(layers.some((text) => text.includes("宿主层"))).toBe(true);
  });
});
