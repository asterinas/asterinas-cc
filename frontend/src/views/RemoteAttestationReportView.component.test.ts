import { flushPromises, mount } from "@vue/test-utils";
import { Button, Tooltip } from "ant-design-vue";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useInferenceConfig } from "../composables/useInferenceConfig";
import { useTraceRecheckConfig } from "../composables/useTraceRecheckConfig";
import { DEFAULT_TRACE_RECHECK } from "../traceRecheckConfig";
import RemoteAttestationReportView from "./RemoteAttestationReportView.vue";

const api = vi.hoisted(() => ({
  getStatus: vi.fn(),
  pickRemoteAttestationReportPath: vi.fn(),
  exportRemoteAttestationReport: vi.fn(),
  pickImportPath: vi.fn(),
  proxyEndpoint: vi.fn(),
  traceBegin: vi.fn(),
  traceProbe: vi.fn(),
  traceReport: vi.fn(),
  traceInspectBundle: vi.fn(),
}));
vi.mock("../tauri", () => api);

const global = { components: { "a-button": Button, "a-tooltip": Tooltip } };

const readySettings = {
  ...DEFAULT_TRACE_RECHECK,
  enabled: true,
  infravsUrl: "http://infravs.test",
  infravsApiKey: "infravs-key",
  referenceMode: "bundle" as const,
  bundlePath: "/tmp/bundle.tar.gz",
};

function check(overrides: Record<string, unknown> = {}) {
  return {
    id: "platform/mrtd",
    layer: "platform",
    rule: "digest_eq",
    name: "mrtd",
    claim_value: "aaaa",
    cluster_expected: "aaaa",
    local_expected: "aaaa",
    claim_matched: true,
    reference_matched: true,
    self_matched: true,
    verdict: "pass",
    source: { corim_id: "corim-test", class_id: "hypercvm/mrtd" },
    ...overrides,
  };
}

function report(overrides: Record<string, unknown> = {}) {
  const rows = [check()];
  return {
    schema: "tng-trace-report/v1",
    probe: { nonce: "ab".repeat(32), expected_hops: 1 },
    coverage: { expected: 1, observed: 1, complete: true },
    hops: [
      {
        attestation_id: "hop-1",
        app_name: "tng",
        created_at: "2026-12-11T00:00:01Z",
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
        layers: [{ layer: "platform", corim_ids: ["corim-test"], checks: rows }],
      },
    ],
    overall: {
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
    },
    references: {
      mode: "bundle",
      source: "/tmp/bundle.tar.gz",
      verified: false,
      corims: [{ corim_id: "corim-test", layer: "platform", entries: 1 }],
    },
    diagnostics: [],
    ...overrides,
  };
}

function withRows(rows: unknown[], extra: Record<string, unknown> = {}) {
  const base = report();
  return report({
    hops: [
      { ...base.hops[0], layers: [{ layer: "platform", corim_ids: ["corim-test"], checks: rows }] },
    ],
    ...extra,
  });
}

/** 探针由业务层发出：模型与凭据就绪后才允许发起对比。 */
function prepareProbeConfig() {
  const inference = useInferenceConfig();
  inference.replaceModelList(["qwen3-8-27b-fp8"]);
  inference.selectModel("qwen3-8-27b-fp8");
  inference.initializeApiKey("business-key");
}

async function mountView() {
  prepareProbeConfig();
  api.getStatus.mockResolvedValue({ reachable: false });
  api.proxyEndpoint.mockResolvedValue([{ port: 18080 }]);
  api.traceBegin.mockResolvedValue({
    nonce: "ab".repeat(32),
    header_name: "x-tng-trace-nonce",
    header_value: "ab".repeat(32),
  });
  api.traceProbe.mockResolvedValue({ status: 200 });
  api.traceReport.mockResolvedValue(report());
  const view = mount(RemoteAttestationReportView, { global });
  await flushPromises();
  return view;
}

describe("远程证明报告", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    useTraceRecheckConfig().initializeTraceRecheck({ ...DEFAULT_TRACE_RECHECK });
  });

  it("未配置时展示空态，且不展示七项固定基线", async () => {
    const view = await mountView();
    expect(view.findAll("[data-test=baseline-field]")).toHaveLength(0);
    expect(view.text()).toContain("尚未加载参考值文档");
    expect(view.get("[data-test=compare-now]").attributes("disabled")).toBeDefined();
    expect(view.text()).toContain("尚未发起对比");
    await view.get("[data-test=report-history]").trigger("click");
    expect(view.text()).toContain("暂无对比记录");
    view.unmount();
  });

  it("模型或凭据缺失时禁止发起对比，并给出可操作提示", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const inference = useInferenceConfig();
    inference.replaceModelList([]);
    inference.initializeApiKey("business-key");
    const view = mount(RemoteAttestationReportView, { global });
    await flushPromises();

    expect(view.get("[data-test=compare-now]").attributes("disabled")).toBeDefined();
    expect(view.get("[data-test=compare-hint]").text()).toContain("密态推理调试");
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();
    expect(api.traceProbe).not.toHaveBeenCalled();
    view.unmount();
  });

  it("原样查看并导出当前快照，不将其显示为对比通过", async () => {
    const snapshot = { servers: [{ server_attestation: "<script>fixture</script>" }] };
    api.getStatus.mockResolvedValue({ reachable: true, ingress_keys: snapshot });
    api.pickRemoteAttestationReportPath.mockResolvedValue("user-selected.json");
    api.exportRemoteAttestationReport.mockResolvedValue(undefined);
    const view = mount(RemoteAttestationReportView, { global });
    await flushPromises();
    expect(view.text()).toContain("已获取 TNG 证明快照");
    expect(view.text()).not.toContain("对比通过");
    await view.get("[data-test=view-snapshot]").trigger("click");
    const raw = view.get("[data-test=snapshot-text]");
    expect(raw.text()).toContain("<script>fixture</script>");
    expect(raw.find("script").exists()).toBe(false);
    await view.get("button[aria-label=导出快照]").trigger("click");
    await flushPromises();
    expect(api.exportRemoteAttestationReport).toHaveBeenCalledWith("user-selected.json", snapshot);
    view.unmount();
  });

  it("探针失败时显示失败原因，并可重试", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    api.traceProbe.mockRejectedValueOnce("推理请求被拒绝：401");
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    expect(view.get("[data-test=run-error]").text()).toContain("推理请求被拒绝：401");
    expect(view.text()).not.toContain("对比通过");

    api.traceProbe.mockResolvedValue({ status: 200 });
    await view.get("[data-test=retry-run]").trigger("click");
    await flushPromises();
    expect(view.find("[data-test=run-error]").exists()).toBe(false);
    expect(view.get("[data-test=headline]").text()).toBe("对比通过");
    view.unmount();
  });

  it("探针带上探测标识头，并只用业务层凭据发起请求", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    expect(api.traceProbe).toHaveBeenCalledWith(
      expect.objectContaining({
        port: 18080,
        headerName: "x-tng-trace-nonce",
        headerValue: "ab".repeat(32),
      }),
    );
    expect(api.traceReport).toHaveBeenCalledWith(
      expect.objectContaining({ nonce: "ab".repeat(32), referenceMode: "bundle" }),
    );
    view.unmount();
  });

  it("默认校验证书，只有配置放行时才跳过校验", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();
    expect(api.traceReport.mock.calls[0][0].acceptAnyCert).toBe(false);

    useTraceRecheckConfig().initializeTraceRecheck({
      ...readySettings,
      acceptAnyCert: true,
    });
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();
    expect(api.traceReport.mock.calls[1][0].acceptAnyCert).toBe(true);
    view.unmount();
  });

  it("按层、分组、度量项展示，一致时合并取值", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    expect(view.get("[data-test=layer]").text()).toContain("平台层");
    const group = view.get("[data-test=group]");
    expect(group.text()).toContain("VMM 度量");
    expect(group.text()).toContain("mrtd");

    await group.get("[data-test=group-row]").trigger("click");
    const row = view.get("[data-test=item-row]");
    expect(row.findAll("td").map((cell) => cell.text())).toEqual(["mrtd", "aaaa", "一致"]);
    view.unmount();
  });

  it("区分度量不一致、参考值不一致、缺失核验项与不参与复核四种结果", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    api.traceReport.mockResolvedValue(
      withRows(
        [
          check({ id: "a", name: "mrtd", verdict: "claim_mismatch", claim_matched: false }),
          check({
            id: "b",
            name: "rtmr0",
            verdict: "reference_mismatch",
            reference_matched: false,
          }),
          check({ id: "c", name: "pcr0", verdict: "missing_claim", claim_value: undefined }),
          check({ id: "d", name: "svn", verdict: "unsupported" }),
        ],
        {
          overall: {
            verdict: "fail",
            counts: {
              total: 4,
              passed: 0,
              failed: 4,
              reference_mismatch: 1,
              self_inconsistent: 0,
              missing_claim: 1,
              unsupported: 1,
            },
          },
        },
      ),
    );
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    for (const groupRow of view.findAll("[data-test=group-row]")) {
      await groupRow.trigger("click");
    }
    const verdicts = view.findAll("[data-test=item-row] .pill").map((node) => node.text());
    expect(verdicts).toEqual(
      expect.arrayContaining(["度量不一致", "参考值不一致", "缺失核验项", "不参与复核"]),
    );
    expect(view.get("[data-test=headline]").text()).toBe("对比未通过");
    view.unmount();
  });

  it("链路不完整时不显示通过，且与未声明期望跳数使用不同措辞", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    api.traceReport.mockResolvedValue(
      report({ coverage: { expected: 3, observed: 1, complete: false } }),
    );
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    expect(view.get("[data-test=headline]").text()).toBe("链路不完整，无法判定通过");
    expect(view.get("[data-test=coverage]").text()).toContain("期望 3 跳，实际采集 1 跳");

    api.traceReport.mockResolvedValue(report({ coverage: { observed: 1 } }));
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();
    expect(view.get("[data-test=headline]").text()).toBe("对比通过");
    expect(view.get("[data-test=coverage]").text()).toContain("未声明期望跳数");
    view.unmount();
  });

  it("基线管理展示实际参考值文档，导入成功后刷新文档清单", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.pickImportPath.mockResolvedValue("/tmp/other.tar.gz");
    api.traceInspectBundle.mockResolvedValue({
      verified: false,
      corims: [
        { corim_id: "corim-a", layer: "platform", entries: 3 },
        { corim_id: "corim-b", layer: "host", entries: 2 },
      ],
    });
    const view = await mountView();

    await view
      .findAll("button")
      .find((b) => b.text() === "基线管理")!
      .trigger("click");
    await view.get("[data-test=open-import]").trigger("click");
    await view.get("[data-test=bundle-import]").trigger("click");
    await flushPromises();

    expect(api.traceInspectBundle).toHaveBeenCalledWith("/tmp/other.tar.gz");
    expect(view.get("[data-test=import-success]").text()).toContain("2 个参考值文档");
    const corims = view
      .findAll("[data-test=baseline-corim]")
      .map((node) => node.findAll("td").map((c) => c.text()));
    expect(corims).toEqual([
      ["corim-a", "平台层", "3"],
      ["corim-b", "宿主层", "2"],
    ]);
    view.unmount();
  });

  it("导入失败时显示失败原因且不伪造基线", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.pickImportPath.mockResolvedValue("/tmp/broken.tar.gz");
    api.traceInspectBundle.mockRejectedValue("参考值容器中没有可解析的 CoRIM");
    const view = await mountView();

    await view
      .findAll("button")
      .find((b) => b.text() === "基线管理")!
      .trigger("click");
    await view.get("[data-test=open-import]").trigger("click");
    await view.get("[data-test=bundle-import]").trigger("click");
    await flushPromises();

    expect(view.get("[data-test=bundle-error]").text()).toContain("没有可解析的 CoRIM");
    expect(view.find("[data-test=import-success]").exists()).toBe(false);
    view.unmount();
  });

  it("导出完整对比报告，导出内容与页面数据一致", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const built = report();
    api.traceReport.mockResolvedValue(built);
    api.pickRemoteAttestationReportPath.mockResolvedValue("/tmp/trace-report.json");
    api.exportRemoteAttestationReport.mockResolvedValue(undefined);
    const view = await mountView();
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    await view.get("[data-test=export-report]").trigger("click");
    await flushPromises();
    expect(api.exportRemoteAttestationReport).toHaveBeenCalledWith("/tmp/trace-report.json", built);
    view.unmount();
  });
});
