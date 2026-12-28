import { flushPromises, mount } from "@vue/test-utils";
import { Button, InputPassword, Modal, Select, Tooltip } from "ant-design-vue";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useInferenceConfig } from "../composables/useInferenceConfig";
import { useAttestationReport } from "../composables/useAttestationReport";
import { formatTraceTime } from "../traceTime";
import { resetModelDiscovery } from "../composables/useModelDiscovery";
import { useTraceRecheckConfig } from "../composables/useTraceRecheckConfig";
import { useTngConfig } from "../composables/useTngConfig";
import { useAttestationSchedule } from "../composables/useAttestationSchedule";
import { useAttestationComparison } from "../composables/useAttestationComparison";
import { DEFAULT_ATTESTATION_SCHEDULE } from "../attestationSchedule";
import {
  DEFAULT_TENANT_ID,
  DEFAULT_TRACE_RECHECK,
  restoredTraceRecheck,
} from "../traceRecheckConfig";
import RemoteAttestationReportView from "./RemoteAttestationReportView.vue";

const api = vi.hoisted(() => ({
  getStatus: vi.fn(),
  pickRemoteAttestationReportPath: vi.fn(),
  exportRemoteAttestationReport: vi.fn(),
  pickImportPath: vi.fn(),
  pickTraceBundlePath: vi.fn(),
  proxyEndpoint: vi.fn(),
  traceBegin: vi.fn(),
  traceProbe: vi.fn(),
  traceReport: vi.fn(),
  setTraceProgressListener: vi.fn(),
  traceInspectBundle: vi.fn(),
  discoverModels: vi.fn(),
  flushSettingsCache: vi.fn(),
  traceHistoryList: vi.fn(),
  traceHistoryTotal: vi.fn(),
  traceHistoryLatest: vi.fn(),
  traceHistoryGet: vi.fn(),
  traceHistoryDelete: vi.fn(),
  traceHistoryReplay: vi.fn(),
  traceHistoryRecheck: vi.fn(),
}));
vi.mock("../tauri", () => api);

const global = {
  components: {
    "a-button": Button,
    "a-input-password": InputPassword,
    "a-tooltip": Tooltip,
    "a-select": Select,
  },
};

const readySettings = {
  ...DEFAULT_TRACE_RECHECK,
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
  api.traceProbe.mockResolvedValue({ status: 200, bodyExcerpt: "" });
  api.traceReport.mockResolvedValue(report());
  const view = mount(RemoteAttestationReportView, { global });
  await flushPromises();
  return view;
}

/** 关闭配置弹窗（等价于点 X、遮罩或按 Esc），触发关闭即保存。 */
async function closeSchedulePanel(view: Awaited<ReturnType<typeof mountView>>) {
  const modal = view.findAllComponents(Modal).find((item) => item.props("title") === "对比设置");
  if (!modal) throw new Error("未找到对比设置弹窗");
  modal.vm.$emit("cancel");
  await flushPromises();
}

/** 存档记录摘要：与后端 `trace_history_*` 返回结构一致。 */
function summary(overrides: Record<string, unknown> = {}) {
  return {
    id: 7,
    started_at_epoch_ms: 1_766_000_000_000,
    finished_at_epoch_ms: 1_766_000_003_000,
    trigger: "manual" as const,
    reference_mode: "bundle",
    reference_source: "/tmp/bundle.tar.gz",
    expected_hops: 1,
    observed_hops: 1,
    verdict: "pass" as const,
    derived_from: null,
    recheck_kind: null,
    replayable: true,
    ...overrides,
  };
}

describe("远程证明报告", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    useTraceRecheckConfig().initializeTraceRecheck({ ...DEFAULT_TRACE_RECHECK });
    useTngConfig().model.value.rvsUrl = "https://rvs.test";
    useTngConfig().markSaved();
    useTngConfig().initializeRvsApiKey("shared-rvs-key");
    // 最新对比是模块级状态：用例之间必须显式清空。
    useAttestationReport().resetAttestationReport();
    useAttestationSchedule().resetAttestationSchedule();
    resetModelDiscovery();
    api.discoverModels.mockResolvedValue(["qwen3-8-27b-fp8"]);
    api.traceHistoryLatest.mockResolvedValue(null);
    api.traceHistoryList.mockResolvedValue([]);
    api.traceHistoryTotal.mockResolvedValue(0);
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

  it("模型清单为空时禁止发起对比，并给出可操作提示", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.discoverModels.mockResolvedValue([]);
    const inference = useInferenceConfig();
    inference.replaceModelList([]);
    inference.initializeApiKey("business-key");
    const view = mount(RemoteAttestationReportView, { global });
    await flushPromises();

    expect(view.get("[data-test=compare-now]").attributes("disabled")).toBeDefined();
    expect(view.get("[data-test=compare-hint]").text()).toContain("未检测到密态模型");
    expect(view.find("[data-test=retry-discovery]").exists()).toBe(true);
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();
    expect(api.traceProbe).not.toHaveBeenCalled();
    view.unmount();
  });

  it("进入页面即完成模型发现，无需先访问推理页", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const inference = useInferenceConfig();
    inference.replaceModelList([]);
    inference.initializeApiKey("business-key");
    const view = mount(RemoteAttestationReportView, { global });
    await flushPromises();

    expect(api.discoverModels).toHaveBeenCalled();
    expect(inference.modelDiscoveryState.value).toBe("loaded-nonempty");
    expect(inference.model.value).toBe("qwen3-8-27b-fp8");
    expect(view.get("[data-test=compare-now]").attributes("disabled")).toBeUndefined();
    view.unmount();
  });

  it("模型发现失败时给出重试入口，且不伪装成空清单", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.discoverModels.mockRejectedValue("入口不可达");
    const view = mount(RemoteAttestationReportView, { global });
    await flushPromises();

    const hint = view.get("[data-test=compare-hint]").text();
    expect(hint).toContain("模型清单加载失败");
    expect(hint).not.toContain("未检测到密态模型");
    const calls = api.discoverModels.mock.calls.length;
    await view.get("[data-test=retry-discovery]").trigger("click");
    await flushPromises();
    expect(api.discoverModels.mock.calls.length).toBeGreaterThan(calls);
    view.unmount();
  });

  it("报告页沿用推理页已选中的模型，不重置为清单首项", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.discoverModels.mockResolvedValue(["model-a", "model-b"]);
    const inference = useInferenceConfig();
    inference.replaceModelList(["model-a", "model-b"]);
    inference.selectModel("model-b");
    inference.initializeApiKey("business-key");
    const view = mount(RemoteAttestationReportView, { global });
    await flushPromises();

    expect(inference.model.value).toBe("model-b");
    // 发现状态只存在于 GUI 会话内存，绝不写设置缓存。
    expect(api.flushSettingsCache).not.toHaveBeenCalled();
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

    expect(view.get("[data-test=comparison-notice]").text()).toContain("推理请求被拒绝：401");
    expect(view.text()).not.toContain("对比通过");

    api.traceProbe.mockResolvedValue({ status: 200, bodyExcerpt: "" });
    await view.get("[data-test=retry-run]").trigger("click");
    await flushPromises();
    expect(view.find("[data-test=comparison-notice]").exists()).toBe(false);
    expect(view.get("[data-test=headline]").text()).toBe("对比通过");
    view.unmount();
  });

  it("探针返回非 2xx 时展示状态码与上游原因且不写历史", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    api.traceHistoryLatest.mockClear();
    api.traceProbe.mockResolvedValue({
      status: 402,
      bodyExcerpt: JSON.stringify({ error: { message: "余额不足" } }),
    });
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    const error = view.get("[data-test=comparison-notice]").text();
    expect(error).toContain("HTTP 402");
    expect(error).toContain("余额不足");
    expect(api.traceReport).not.toHaveBeenCalled();
    expect(api.traceHistoryLatest).not.toHaveBeenCalled();
    expect(view.text()).not.toContain("对比通过");
    expect(view.find("[data-test=retry-run]").exists()).toBe(true);
    view.unmount();
  });

  it("探针返回 401 且无摘要时展示状态码兜底原因", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    api.traceHistoryLatest.mockClear();
    api.traceProbe.mockResolvedValue({ status: 401, bodyExcerpt: "" });
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    const error = view.get("[data-test=comparison-notice]").text();
    expect(error).toContain("HTTP 401");
    expect(error).toContain("凭据无效");
    expect(api.traceReport).not.toHaveBeenCalled();
    expect(api.traceHistoryLatest).not.toHaveBeenCalled();
    view.unmount();
  });

  it("探针成功但零证明记录时展示原因且不落库", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    api.traceHistoryLatest.mockClear();
    api.traceReport.mockRejectedValue("invalid response: 未采集到任何证明记录");
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    expect(view.get("[data-test=comparison-notice]").text()).toContain("未采集到任何证明记录");
    expect(api.traceHistoryLatest).not.toHaveBeenCalled();
    expect(view.text()).not.toContain("对比通过");
    view.unmount();
  });

  it("定期失败与手动失败共用横幅，手动成功清除", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    api.traceProbe.mockResolvedValueOnce({ status: 402, bodyExcerpt: '{"detail":"余额不足"}' });

    await useAttestationComparison().runComparison("scheduled");
    await flushPromises();

    const notice = view.get("[data-test=comparison-notice]").text();
    expect(notice).toContain("HTTP 402");
    expect(notice).not.toContain("手动");
    expect(notice).not.toContain("定期");

    await view.get("[data-test=retry-run]").trigger("click");
    await flushPromises();
    expect(view.find("[data-test=comparison-notice]").exists()).toBe(false);
    view.unmount();
  });

  it("手动失败后定期成功清除共享横幅", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    api.traceProbe.mockResolvedValueOnce({ status: 401, bodyExcerpt: "" });

    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();
    expect(view.get("[data-test=comparison-notice]").text()).toContain("HTTP 401");

    await useAttestationComparison().runComparison("scheduled");
    await flushPromises();
    expect(view.find("[data-test=comparison-notice]").exists()).toBe(false);
    view.unmount();
  });

  it("跳过原因与失败共用横幅，手动成功清除", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const schedule = useAttestationSchedule();
    schedule.apply({ enabled: true, mode: "interval", intervalMinutes: 30, dailyTime: "09:00" });
    schedule.lastSkipReason.value = "网关未运行";
    const view = await mountView();

    expect(view.get("[data-test=comparison-notice]").text()).toContain("网关未运行");
    expect(view.get("[data-test=comparison-notice]").text()).not.toContain("定期");

    await view.get("[data-test=retry-run]").trigger("click");
    await flushPromises();
    expect(view.find("[data-test=comparison-notice]").exists()).toBe(false);
    view.unmount();
    schedule.stop();
  });

  it("关闭定期开关隐藏跳过原因，但保留失败横幅", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const schedule = useAttestationSchedule();
    schedule.lastSkipReason.value = "网关未运行";
    const view = await mountView();
    expect(view.find("[data-test=comparison-notice]").exists()).toBe(false);

    api.traceProbe.mockResolvedValueOnce({ status: 401, bodyExcerpt: "" });
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();
    expect(view.get("[data-test=comparison-notice]").text()).toContain("HTTP 401");
    view.unmount();
    schedule.stop();
  });

  it("切换历史记录选项卡后共享横幅保持可见", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    api.traceProbe.mockResolvedValueOnce({ status: 401, bodyExcerpt: "" });
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    await view.get("[data-test=report-history]").trigger("click");
    await flushPromises();

    expect(view.find("[data-test=comparison-notice]").exists()).toBe(true);
    expect(view.get("[data-test=comparison-notice]").text()).toContain("HTTP 401");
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

  it("对比过程中展示四阶段进度横幅，完成后收起", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    let finish!: (value: ReturnType<typeof report>) => void;
    api.traceReport.mockImplementationOnce(
      () =>
        new Promise<ReturnType<typeof report>>((resolve) => {
          finish = resolve;
        }),
    );
    const view = await mountView();
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    const banner = view.get("[data-test=compare-progress]");
    expect(banner.text()).toContain("发送追踪请求");
    expect(banner.text()).toContain("采集证明记录");
    expect(banner.text()).toContain("加载参考值");
    expect(banner.text()).toContain("度量对比");
    expect(banner.text()).not.toContain("追踪请求返回");
    expect(banner.text()).not.toContain("对比完成");

    finish(report());
    await flushPromises();
    expect(view.find("[data-test=compare-progress]").exists()).toBe(false);
    view.unmount();
  });

  it("在线参考值对比也使用同一组四阶段进度", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({
      ...readySettings,
      referenceMode: "rvs",
      bundlePath: "",
    });
    let finish!: (value: ReturnType<typeof report>) => void;
    api.traceReport.mockImplementationOnce(
      () =>
        new Promise<ReturnType<typeof report>>((resolve) => {
          finish = resolve;
        }),
    );
    const view = await mountView();
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    const banner = view.get("[data-test=compare-progress]");
    expect(banner.text()).toContain("发送追踪请求");
    expect(banner.text()).toContain("采集证明记录");
    expect(banner.text()).toContain("加载参考值");
    expect(banner.text()).toContain("度量对比");
    finish(report());
    await flushPromises();
    view.unmount();
  });

  it("手动对比在采集请求里标明触发方式", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    expect(api.traceReport).toHaveBeenCalledWith(expect.objectContaining({ trigger: "manual" }));
    view.unmount();
  });

  it("手动对比使用固定采集参数，界面不提供证书校验与采集参数控件", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    expect(api.traceReport).toHaveBeenCalledWith(
      expect.objectContaining({
        acceptAnyCert: true,
        tenantId: DEFAULT_TENANT_ID,
        expectedHops: 2,
        pollTimeoutSeconds: 10,
        pollIntervalMs: 500,
      }),
    );
    expect(view.find("[data-test=trace-accept-any-cert]").exists()).toBe(false);
    expect(view.find("[data-test=trace-poll-timeout]").exists()).toBe(false);
    expect(view.find("[data-test=trace-poll-interval]").exists()).toBe(false);
    view.unmount();
  });

  it("旧缓存中的证书校验与租户字段被忽略，对比请求固定使用放行证书与默认租户", async () => {
    const restored = restoredTraceRecheck({
      ...readySettings,
      tenantId: "custom-tenant",
      acceptAnyCert: false,
    });
    expect(restored).not.toHaveProperty("tenantId");
    expect(restored).not.toHaveProperty("acceptAnyCert");
    useTraceRecheckConfig().initializeTraceRecheck(restored);
    const view = await mountView();
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    expect(api.traceReport).toHaveBeenCalledWith(
      expect.objectContaining({
        acceptAnyCert: true,
        tenantId: DEFAULT_TENANT_ID,
      }),
    );
    expect(view.text()).not.toContain("租户");
    expect(view.find("[data-test=trace-accept-any-cert]").exists()).toBe(false);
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

  it("当前启用基线展示实际参考值文档，导入成功后切换来源并刷新文档清单", async () => {
    const config = useTraceRecheckConfig();
    config.initializeTraceRecheck({
      ...readySettings,
      referenceMode: "rvs",
    });
    api.pickTraceBundlePath.mockResolvedValue("/tmp/other.tar.gz");
    api.traceInspectBundle.mockResolvedValue({
      verified: false,
      corims: [
        { corim_id: "corim-a", layer: "platform", entries: 3 },
        { corim_id: "corim-b", layer: "host", entries: 2 },
      ],
    });
    const view = await mountView();

    // 导入入口只在参考值配置的本地容器选项卡里，点击后直接打开系统文件选择。
    await view.get("[data-test=reference-tab-bundle]").trigger("click");
    expect(view.findAll("[data-test=trace-bundle-import]")).toHaveLength(1);
    await view.get("[data-test=trace-bundle-import]").trigger("click");
    await flushPromises();

    expect(api.pickTraceBundlePath).toHaveBeenCalledTimes(1);
    expect(api.traceInspectBundle).toHaveBeenCalledWith("/tmp/other.tar.gz");
    // 成功提示不再单独一行，由来源文本与清单刷新体现。
    expect(view.find("[data-test=import-success]").exists()).toBe(false);
    // 导入即切换来源，下一次对比才会真正读取本地容器而不是 RVS。
    expect(config.traceRecheck.value.referenceMode).toBe("bundle");
    expect(config.traceRecheck.value.bundlePath).toBe("/tmp/other.tar.gz");
    expect(view.get("[data-test=baseline-source]").text()).toContain("/tmp/other.tar.gz");
    const corims = view
      .findAll("[data-test=baseline-corim]")
      .map((node) => node.findAll("td").map((c) => c.text()));
    expect(corims).toEqual([
      ["corim-a", "平台层", "3"],
      ["corim-b", "宿主层", "2"],
    ]);
    view.unmount();
  });

  it("导入参考值容器成功后立即落盘来源切换", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({
      ...readySettings,
      referenceMode: "rvs",
      bundlePath: "",
    });
    api.pickTraceBundlePath.mockResolvedValue("/tmp/new-bundle.tar.gz");
    api.traceInspectBundle.mockResolvedValue({ verified: false, corims: [] });
    api.flushSettingsCache.mockResolvedValue(undefined);
    const view = await mountView();

    await view.get("[data-test=reference-tab-bundle]").trigger("click");
    await flushPromises();
    api.flushSettingsCache.mockClear();
    await view.get("[data-test=trace-bundle-import]").trigger("click");
    await flushPromises();

    expect(api.flushSettingsCache).toHaveBeenCalledTimes(1);
    expect(api.flushSettingsCache).toHaveBeenCalledWith(
      expect.objectContaining({
        tng: expect.objectContaining({
          traceRecheck: expect.objectContaining({
            referenceMode: "bundle",
            bundlePath: "/tmp/new-bundle.tar.gz",
          }),
        }),
      }),
    );
    expect(useTraceRecheckConfig().traceRecheck.value.referenceMode).toBe("bundle");
    expect(useTraceRecheckConfig().traceRecheck.value.bundlePath).toBe("/tmp/new-bundle.tar.gz");
    view.unmount();
  });

  it("导入参考值容器落盘失败时回滚来源并显示保存失败原因", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({
      ...readySettings,
      referenceMode: "bundle",
      bundlePath: "/tmp/original.tar.gz",
    });
    api.traceInspectBundle
      .mockResolvedValueOnce({
        verified: false,
        corims: [{ corim_id: "corim-orig", layer: "platform", entries: 1 }],
      })
      .mockResolvedValueOnce({
        verified: false,
        corims: [{ corim_id: "corim-new", layer: "platform", entries: 1 }],
      });
    api.pickTraceBundlePath.mockResolvedValue("/tmp/new-bundle.tar.gz");
    api.flushSettingsCache.mockRejectedValue("磁盘只读");
    const view = await mountView();

    await view.get("[data-test=trace-bundle-import]").trigger("click");
    await flushPromises();

    expect(useTraceRecheckConfig().traceRecheck.value.referenceMode).toBe("bundle");
    expect(useTraceRecheckConfig().traceRecheck.value.bundlePath).toBe("/tmp/original.tar.gz");
    expect(view.get("[data-test=baseline-source]").text()).toContain("/tmp/original.tar.gz");
    expect(view.get("[data-test=bundle-error]").text()).toContain("保存设置失败");
    expect(view.text()).toContain("corim-orig");
    expect(view.text()).not.toContain("corim-new");
    view.unmount();
  });

  it("导入失败时在基线卡片内显示失败原因且不伪造基线", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.pickTraceBundlePath.mockResolvedValue("/tmp/broken.tar.gz");
    api.traceInspectBundle.mockRejectedValue("参考值容器中没有可解析的 CoRIM");
    const view = await mountView();

    await view.get("[data-test=trace-bundle-import]").trigger("click");
    await flushPromises();

    const config = view.get('[aria-label="参考值配置"]');
    expect(config.get("[data-test=bundle-error]").text()).toContain("没有可解析的 CoRIM");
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

  it("切换页面后返回仍展示上次对比结果", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.traceHistoryLatest.mockResolvedValue(summary());
    const view = await mountView();
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();
    expect(view.get("[data-test=headline]").text()).toBe("对比通过");
    view.unmount();

    const again = mount(RemoteAttestationReportView, { global });
    await flushPromises();
    expect(again.get("[data-test=headline]").text()).toBe("对比通过");
    expect(again.text()).not.toContain("尚未发起对比");
    expect(api.traceReport).toHaveBeenCalledTimes(1);
    again.unmount();
  });

  it("启动后从历史恢复最新一条，不需要重新发起对比", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const stored = summary({ finished_at_epoch_ms: 1_766_000_123_000 });
    api.traceHistoryLatest.mockResolvedValue(stored);
    api.traceHistoryGet.mockResolvedValue({
      ...stored,
      nonce: "ab".repeat(32),
      ears: [],
      report: report(),
    });
    const view = mount(RemoteAttestationReportView, { global });
    await flushPromises();

    expect(api.traceReport).not.toHaveBeenCalled();
    expect(api.traceHistoryGet).toHaveBeenCalledWith(stored.id);
    expect(view.get("[data-test=headline]").text()).toBe("对比通过");
    // 展示的是记录保存时的完成时间，不是恢复时刻。
    expect(view.get("[data-test=report-time]").text()).toContain(
      `完成时间 ${formatTraceTime(stored.finished_at_epoch_ms)}`,
    );
    view.unmount();
  });

  it("打开页面即解析本地容器并列出清单", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.traceInspectBundle.mockResolvedValue({
      verified: false,
      corims: [{ corim_id: "corim-cached", layer: "platform", entries: 4 }],
    });
    const view = await mountView();

    expect(api.traceInspectBundle).toHaveBeenCalledWith("/tmp/bundle.tar.gz");
    expect(view.get("[data-test=baseline-corim]").text()).toContain("corim-cached");
    view.unmount();
  });

  it("本地容器文件不存在时显示不存在", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.traceInspectBundle.mockRejectedValue("No such file or directory (os error 2)");
    const view = await mountView();

    expect(view.get("[data-test=bundle-error]").text()).toContain("参考值容器不存在");
    expect(view.find("[data-test=baseline-corim]").exists()).toBe(false);
    view.unmount();
  });

  it("本地容器解析失败但文件存在时原样报出原因", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.traceInspectBundle.mockRejectedValue("参考值容器中没有可解析的 CoRIM");
    const view = await mountView();

    expect(view.get("[data-test=bundle-error]").text()).toContain("没有可解析的 CoRIM");
    view.unmount();
  });

  it("本地容器错误在切换到在线参考值服务后不再显示", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.traceInspectBundle.mockRejectedValue("No such file or directory (os error 2)");
    const view = await mountView();

    expect(view.get("[data-test=bundle-error]").text()).toContain("参考值容器不存在");

    await view.get("[data-test=reference-tab-rvs]").trigger("click");
    await flushPromises();

    expect(useTraceRecheckConfig().traceRecheck.value.referenceMode).toBe("rvs");
    expect(view.find("[data-test=bundle-error]").exists()).toBe(false);
    view.unmount();
  });

  it("RVS 基线不跨进程恢复，重启后仍显示尚未拉取", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({
      ...readySettings,
      referenceMode: "rvs",
    });
    const stored = summary({ reference_mode: "rvs", reference_source: "https://rvs.test" });
    api.traceHistoryLatest.mockResolvedValue(stored);
    api.traceHistoryGet.mockResolvedValue({
      ...stored,
      nonce: "ab".repeat(32),
      ears: [],
      report: report({
        references: {
          mode: "rvs",
          source: "https://rvs.test",
          verified: true,
          corims: [{ corim_id: "corim-old", layer: "platform", entries: 9 }],
        },
      }),
    });
    const view = mount(RemoteAttestationReportView, { global });
    await flushPromises();

    expect(view.find("[data-test=baseline-pending]").exists()).toBe(true);
    expect(view.find("[data-test=baseline-corim]").exists()).toBe(false);
    view.unmount();
  });

  it("最新对比展示完成时间与报告生成时间", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.traceHistoryLatest.mockResolvedValue(summary({ finished_at_epoch_ms: 1_766_000_123_000 }));
    const view = await mountView();
    api.traceReport.mockResolvedValue(report({ generated_at: "2026-12-14T02:03:04Z" }));
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    const text = view.get("[data-test=report-time]").text();
    expect(text).toContain(`完成时间 ${formatTraceTime(1_766_000_123_000)}`);
    expect(text).toContain(`报告生成时间 ${formatTraceTime(Date.parse("2026-12-14T02:03:04Z"))}`);
    expect(text).not.toContain("—");
    // 摘要区同样显示对比时间，不需要切到历史记录页。
    expect(view.get("[data-test=verdict-time]").text()).toBe(formatTraceTime(1_766_000_123_000));
    view.unmount();
  });

  it("没有结果时不显示时间占位", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    expect(view.find("[data-test=report-time]").exists()).toBe(false);
    expect(view.text()).not.toContain("签发时间");
    view.unmount();
  });

  async function openHistoryTab(view: ReturnType<typeof mount>) {
    await view.get("[data-test=report-history]").trigger("click");
    await flushPromises();
  }

  it("历史记录列出已保存的对比并显示中文结果", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.traceHistoryList.mockResolvedValue([
      summary({ id: 9, finished_at_epoch_ms: 1_766_000_123_000, verdict: "fail" }),
      summary({
        id: 8,
        finished_at_epoch_ms: 1_766_000_000_000,
        recheck_kind: "replay",
        derived_from: 5,
      }),
    ]);
    api.traceHistoryTotal.mockResolvedValue(2);
    const view = await mountView();
    await openHistoryTab(view);

    const rows = view.findAll("[data-test=history-row]");
    expect(rows).toHaveLength(2);
    expect(rows[0].text()).toContain(formatTraceTime(1_766_000_123_000));
    expect(rows[0].text()).toContain("手动");
    expect(rows[0].text()).toContain("不一致");
    expect(rows[1].text()).toContain("（重放 #5）");
    view.unmount();
  });

  it("历史详情展示该次时间与完整报告，并可导出该记录", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const stored = summary({
      id: 9,
      started_at_epoch_ms: 1_766_000_000_000,
      finished_at_epoch_ms: 1_766_000_003_000,
    });
    api.traceHistoryList.mockResolvedValue([stored]);
    api.traceHistoryTotal.mockResolvedValue(1);
    api.traceHistoryGet.mockResolvedValue({
      ...stored,
      nonce: "ab".repeat(32),
      ears: [],
      report: report(),
    });
    api.pickRemoteAttestationReportPath.mockResolvedValue("/tmp/history.json");
    const view = await mountView();
    await openHistoryTab(view);
    await view.get("[data-test=history-open]").trigger("click");
    await flushPromises();

    expect(view.get("[data-test=detail-started]").text()).toBe(formatTraceTime(1_766_000_000_000));
    expect(view.get("[data-test=detail-finished]").text()).toBe(formatTraceTime(1_766_000_003_000));
    await view.get("[data-test=detail-export]").trigger("click");
    await flushPromises();
    expect(api.exportRemoteAttestationReport).toHaveBeenCalledWith("/tmp/history.json", report());
    view.unmount();
  });

  it("详情里可重放存档证据，也可用当前基线复核", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const stored = summary({ id: 9 });
    api.traceHistoryList.mockResolvedValue([stored]);
    api.traceHistoryTotal.mockResolvedValue(1);
    api.traceHistoryGet.mockResolvedValue({
      ...stored,
      nonce: "ab".repeat(32),
      ears: [],
      report: report(),
    });
    api.traceHistoryReplay.mockResolvedValue(report());
    api.traceHistoryRecheck.mockResolvedValue(report());
    const view = await mountView();
    await openHistoryTab(view);
    await view.get("[data-test=history-open]").trigger("click");
    await flushPromises();

    await view.get("[data-test=detail-replay]").trigger("click");
    await flushPromises();
    expect(api.traceHistoryReplay).toHaveBeenCalledWith(9);
    expect(view.get("[data-test=history-notice]").text()).toContain("重放");
    expect(view.get("[data-test=detail-action-notice]").text()).toContain("重放");
    expect(view.get("[data-test=detail-action-notice]").text()).toContain("新记录");
    expect(view.get("[data-test=detail-action-notice]").text()).toContain("通过");

    await view.get("[data-test=detail-recheck]").trigger("click");
    await flushPromises();
    expect(view.get("[data-test=detail-action-notice]").text()).toContain("复核");
    expect(view.get("[data-test=detail-action-notice]").text()).toContain("新记录");
    expect(api.traceHistoryRecheck).toHaveBeenCalledWith(
      expect.objectContaining({
        id: 9,
        referenceMode: "bundle",
        bundlePath: "/tmp/bundle.tar.gz",
        tenantId: DEFAULT_TENANT_ID,
        acceptAnyCert: true,
      }),
    );
    useTraceRecheckConfig().patchTraceRecheck({ referenceMode: "rvs" });
    useTngConfig().model.value.rvsUrl = "https://updated-rvs.test";
    useTngConfig().markSaved();
    useTngConfig().initializeRvsApiKey("updated-rvs-key");
    await view.get("[data-test=detail-recheck]").trigger("click");
    await flushPromises();
    expect(api.traceHistoryRecheck).toHaveBeenLastCalledWith(
      expect.objectContaining({
        id: 9,
        referenceMode: "rvs",
        rvsUrl: "https://updated-rvs.test",
        rvsApiKey: "updated-rvs-key",
      }),
    );
    view.unmount();
  });

  it("复核成功但响应缺少 references 时不误报失败", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const stored = summary({ id: 9 });
    api.traceHistoryList.mockResolvedValue([stored]);
    api.traceHistoryTotal.mockResolvedValue(1);
    api.traceHistoryGet.mockResolvedValue({
      ...stored,
      nonce: "ab".repeat(32),
      ears: [],
      report: report(),
    });
    api.traceHistoryRecheck.mockResolvedValue({ ...report(), references: undefined });
    const view = await mountView();
    await openHistoryTab(view);
    await view.get("[data-test=history-open]").trigger("click");
    await flushPromises();

    await view.get("[data-test=detail-recheck]").trigger("click");
    await flushPromises();

    expect(view.get("[data-test=detail-action-notice]").text()).toContain("复核");
    expect(view.find("[data-test=detail-action-error]").exists()).toBe(false);
    view.unmount();
  });

  it("重放或复核失败时保留详情并显示原因", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const stored = summary({ id: 9 });
    api.traceHistoryList.mockResolvedValue([stored]);
    api.traceHistoryTotal.mockResolvedValue(1);
    api.traceHistoryGet.mockResolvedValue({
      ...stored,
      nonce: "ab".repeat(32),
      ears: [],
      report: report(),
    });
    api.traceHistoryReplay.mockRejectedValue("证明服务不可达");
    api.traceHistoryRecheck.mockRejectedValue("基线文件不存在");
    const view = await mountView();
    await openHistoryTab(view);
    await view.get("[data-test=history-open]").trigger("click");
    await flushPromises();

    await view.get("[data-test=detail-replay]").trigger("click");
    await flushPromises();
    expect(view.get("[data-test=detail-action-error]").text()).toContain("证明服务不可达");
    expect(view.find("[data-test=detail-started]").exists()).toBe(true);
    expect(view.find("[data-test=history-detail-error]").exists()).toBe(false);
    expect(view.find("[data-test=detail-action-notice]").exists()).toBe(false);

    await view.get("[data-test=detail-recheck]").trigger("click");
    await flushPromises();
    expect(view.get("[data-test=detail-action-error]").text()).toContain("基线文件不存在");
    expect(view.find("[data-test=detail-started]").exists()).toBe(true);
    view.unmount();
  });

  it("重放或复核进行中两个按钮均禁用且不重复提交", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const stored = summary({ id: 9 });
    api.traceHistoryList.mockResolvedValue([stored]);
    api.traceHistoryTotal.mockResolvedValue(1);
    api.traceHistoryGet.mockResolvedValue({
      ...stored,
      nonce: "ab".repeat(32),
      ears: [],
      report: report(),
    });
    let resolveReplay!: (value: unknown) => void;
    api.traceHistoryReplay.mockReturnValue(
      new Promise((resolve) => {
        resolveReplay = resolve;
      }),
    );
    const view = await mountView();
    await openHistoryTab(view);
    await view.get("[data-test=history-open]").trigger("click");
    await flushPromises();

    await view.get("[data-test=detail-replay]").trigger("click");
    await flushPromises();
    expect(view.get("[data-test=detail-replay]").attributes("disabled")).toBeDefined();
    expect(view.get("[data-test=detail-recheck]").attributes("disabled")).toBeDefined();

    await view.get("[data-test=detail-replay]").trigger("click");
    await view.get("[data-test=detail-recheck]").trigger("click");
    await flushPromises();
    expect(api.traceHistoryReplay).toHaveBeenCalledTimes(1);
    expect(api.traceHistoryRecheck).not.toHaveBeenCalled();

    resolveReplay(report());
    await flushPromises();
    expect(view.get("[data-test=detail-replay]").attributes("disabled")).toBeUndefined();
    expect(view.get("[data-test=detail-recheck]").attributes("disabled")).toBeUndefined();
    view.unmount();
  });

  it("用当前基线复核走 RVS 时把最新基线同步到当前基线区", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({
      ...readySettings,
      referenceMode: "rvs",
      bundlePath: "",
    });
    const stored = summary({ id: 9, reference_mode: "rvs", reference_source: "https://rvs.test" });
    api.traceHistoryList.mockResolvedValue([stored]);
    api.traceHistoryTotal.mockResolvedValue(1);
    api.traceHistoryGet.mockResolvedValue({
      ...stored,
      nonce: "ab".repeat(32),
      ears: [],
      report: report(),
    });
    api.traceHistoryRecheck.mockResolvedValue(
      report({
        references: {
          mode: "rvs",
          source: "https://rvs.test",
          verified: true,
          corims: [{ corim_id: "corim-rvs-new", layer: "platform", entries: 7 }],
        },
      }),
    );
    const view = await mountView();
    expect(view.find("[data-test=baseline-pending]").exists()).toBe(true);

    await openHistoryTab(view);
    await view.get("[data-test=history-open]").trigger("click");
    await flushPromises();
    await view.get("[data-test=detail-recheck]").trigger("click");
    await flushPromises();

    expect(api.traceHistoryRecheck).toHaveBeenCalledWith(
      expect.objectContaining({
        id: 9,
        referenceMode: "rvs",
        rvsUrl: "https://rvs.test",
      }),
    );
    expect(view.find("[data-test=baseline-pending]").exists()).toBe(false);
    expect(view.get("[data-test=baseline-corim]").text()).toContain("corim-rvs-new");
    view.unmount();
  });

  it("未留存原文的记录禁用重放并说明原因", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const stored = summary({ id: 9, replayable: false });
    api.traceHistoryList.mockResolvedValue([stored]);
    api.traceHistoryTotal.mockResolvedValue(1);
    api.traceHistoryGet.mockResolvedValue({
      ...stored,
      nonce: "ab".repeat(32),
      ears: [],
      report: report(),
    });
    const view = await mountView();
    await openHistoryTab(view);
    await view.get("[data-test=history-open]").trigger("click");
    await flushPromises();

    expect(view.get("[data-test=detail-replay]").attributes("disabled")).toBeDefined();
    expect(view.get("[data-test=detail-not-replayable]").text()).toContain("无法重放");
    expect(view.get("[data-test=detail-recheck]").attributes("disabled")).toBeUndefined();
    view.unmount();
  });

  it("删除单条记录需要二次确认，且不提供清空与刷新入口", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.traceHistoryList.mockResolvedValue([summary({ id: 9 })]);
    api.traceHistoryTotal.mockResolvedValue(1);
    api.traceHistoryDelete.mockResolvedValue(undefined);
    const view = await mountView();
    await openHistoryTab(view);

    expect(view.find("[data-test=history-clear]").exists()).toBe(false);
    expect(view.find("[data-test=history-refresh]").exists()).toBe(false);

    await view.get("[data-test=history-delete]").trigger("click");
    await flushPromises();
    expect(api.traceHistoryDelete).not.toHaveBeenCalled();
    const confirm = view
      .findAll("button")
      .find((button) => button.text().replace(/\s/g, "") === "确认");
    expect(confirm).toBeDefined();
    await confirm!.trigger("click");
    await flushPromises();
    expect(api.traceHistoryDelete).toHaveBeenCalledWith(9);
    view.unmount();
  });

  it("对比完成后历史列表自动刷新", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.traceHistoryList.mockResolvedValue([summary({ id: 9 })]);
    api.traceHistoryTotal.mockResolvedValue(1);
    const view = await mountView();
    await openHistoryTab(view);
    const callsBefore = api.traceHistoryList.mock.calls.length;

    // 手动对比完成：不需要点任何刷新按钮，历史就应重新读取。
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();

    expect(api.traceHistoryList.mock.calls.length).toBeGreaterThan(callsBefore);
    expect(api.traceHistoryList.mock.calls.at(-1)?.[0]).toBe(0);
    view.unmount();
  });

  it("历史读取失败时显示错误而不是空态", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    api.traceHistoryList.mockRejectedValue("证明历史库已损坏");
    const view = await mountView();
    await openHistoryTab(view);

    expect(view.get("[data-test=history-error]").text()).toContain("证明历史库已损坏");
    expect(view.text()).not.toContain("暂无对比记录");
    view.unmount();
  });

  it("目标模型是可独立选择的下拉，与推理页共用选中模型", async () => {
    api.discoverModels.mockResolvedValue(["qwen3-8-27b-fp8", "glm-4-9b"]);
    const view = await mountView();
    const inference = useInferenceConfig();

    expect(view.find("[data-test=schedule-model-select]").exists()).toBe(true);
    const select = view.findComponent(Select);
    expect(select.props("value")).toBe("qwen3-8-27b-fp8");
    expect(select.props("options")).toEqual([
      { value: "qwen3-8-27b-fp8", label: "qwen3-8-27b-fp8" },
      { value: "glm-4-9b", label: "glm-4-9b" },
    ]);

    select.vm.$emit("update:value", "glm-4-9b");
    await flushPromises();
    expect(inference.model.value).toBe("glm-4-9b");
    view.unmount();
  });

  it("未启用定期对比时开关未勾选，频率与下次执行显示占位", async () => {
    const view = await mountView();

    const toggle = view.get("[data-test=schedule-enabled]");
    expect((toggle.element as HTMLInputElement).checked).toBe(false);
    expect(view.get("[data-test=schedule-frequency]").text()).toContain("—");
    expect(view.get("[data-test=schedule-next]").text()).toContain("—");
    expect(view.find("[data-test=schedule-last]").exists()).toBe(false);
    view.unmount();
  });

  it("勾选启用定期对比后立即生效并落盘", async () => {
    const view = await mountView();
    await view.get("[data-test=schedule-enabled]").setValue(true);
    await flushPromises();

    expect(useAttestationSchedule().schedule.value).toEqual({
      enabled: true,
      mode: "interval",
      intervalMinutes: 30,
      dailyTime: "09:00",
    });
    expect(api.flushSettingsCache).toHaveBeenCalledWith(
      expect.objectContaining({
        tng: expect.objectContaining({
          attestationSchedule: expect.objectContaining({ enabled: true, intervalMinutes: 30 }),
        }),
      }),
    );
    expect((view.get("[data-test=schedule-enabled]").element as HTMLInputElement).checked).toBe(
      true,
    );
    view.unmount();
    useAttestationSchedule().stop();
  });

  it("启用开关落盘失败时回滚勾选并提示", async () => {
    const view = await mountView();
    api.flushSettingsCache.mockRejectedValue("磁盘只读");

    await view.get("[data-test=schedule-enabled]").setValue(true);
    await flushPromises();

    expect(useAttestationSchedule().schedule.value.enabled).toBe(false);
    expect((view.get("[data-test=schedule-enabled]").element as HTMLInputElement).checked).toBe(
      false,
    );
    expect(view.get("[data-test=schedule-toggle-error]").text()).toContain("磁盘只读");
    view.unmount();
  });

  it("关闭配置弹窗即保存参数", async () => {
    const view = await mountView();
    await view.get("[data-test=open-schedule]").trigger("click");
    await view.get("[data-test=schedule-custom-interval]").setValue("45");
    await closeSchedulePanel(view);

    expect(useAttestationSchedule().schedule.value).toEqual({
      enabled: false,
      mode: "interval",
      intervalMinutes: 45,
      dailyTime: "09:00",
    });
    expect(api.flushSettingsCache).toHaveBeenCalledWith(
      expect.objectContaining({
        tng: expect.objectContaining({
          attestationSchedule: expect.objectContaining({ intervalMinutes: 45 }),
        }),
      }),
    );
    // 配置参数不改变启用状态。
    expect(useAttestationSchedule().schedule.value.enabled).toBe(false);
    view.unmount();
  });

  it("周期非法时拦住不关弹窗且不保存", async () => {
    const view = await mountView();
    await view.get("[data-test=open-schedule]").trigger("click");
    await view.get("[data-test=schedule-custom-interval]").setValue("0");
    await closeSchedulePanel(view);

    expect(view.get("[data-test=schedule-error]").text()).toContain("周期需为");
    const modal = view.findAllComponents(Modal).find((item) => item.props("title") === "对比设置");
    expect(modal?.props("open")).toBe(true);
    expect(api.flushSettingsCache).not.toHaveBeenCalled();
    expect(useAttestationSchedule().schedule.value).toEqual(DEFAULT_ATTESTATION_SCHEDULE);
    view.unmount();
  });

  it("关闭时落盘失败保持弹窗打开", async () => {
    const view = await mountView();
    await view.get("[data-test=open-schedule]").trigger("click");
    api.flushSettingsCache.mockRejectedValue("磁盘只读");
    await closeSchedulePanel(view);

    const modal = view.findAllComponents(Modal).find((item) => item.props("title") === "对比设置");
    expect(modal?.props("open")).toBe(true);
    expect(view.get("[data-test=schedule-error]").text()).toContain("磁盘只读");
    view.unmount();
  });

  it("配置弹窗不含启用开关与预设频率，只提供分钟输入", async () => {
    const view = await mountView();
    await view.get("[data-test=open-schedule]").trigger("click");

    const modal = view.findAllComponents(Modal).find((item) => item.props("title") === "对比设置");
    expect(modal?.props("open")).toBe(true);
    // 启用状态只由执行设置行的开关决定。
    expect(modal?.findAll("[data-test=schedule-enabled]")).toHaveLength(0);
    expect(modal?.find("[data-test=schedule-interval]").exists()).toBe(false);
    const minutes = modal?.get("[data-test=schedule-custom-interval]");
    expect(minutes?.attributes("min")).toBe("1");
    expect(minutes?.attributes("max")).toBe("1440");
    expect(modal?.text()).not.toContain("核验模式");
    view.unmount();
  });

  it("启用后状态栏显示频率、下次执行与上次定期结论", async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 11, 14, 8, 0, 0, 0));
    const schedule = useAttestationSchedule();
    schedule.apply({ enabled: true, mode: "interval", intervalMinutes: 30, dailyTime: "09:00" });
    schedule.start();
    schedule.lastOutcome.value = { verdict: "pass", finishedAtEpochMs: Date.now() };

    const view = await mountView();
    expect((view.get("[data-test=schedule-enabled]").element as HTMLInputElement).checked).toBe(
      true,
    );
    expect(view.get("[data-test=schedule-frequency]").text()).toContain("每 30 分钟");
    expect(view.get("[data-test=schedule-next]").text()).toContain("08:30:00");
    expect(view.get("[data-test=schedule-last]").text()).toContain("通过");

    // 非通过结论只做视觉标注，不弹窗。
    schedule.lastOutcome.value = { verdict: "fail", finishedAtEpochMs: Date.now() };
    await flushPromises();
    const last = view.get("[data-test=schedule-last]");
    expect(last.text()).toContain("不一致");
    expect(last.classes()).toContain("schedule-outcome-warn");

    view.unmount();
    schedule.stop();
    vi.useRealTimers();
  });

  it("跳过原因显示在共享横幅中", async () => {
    const schedule = useAttestationSchedule();
    schedule.apply({ enabled: true, mode: "interval", intervalMinutes: 30, dailyTime: "09:00" });
    schedule.lastSkipReason.value = "网关未运行";

    const view = await mountView();
    expect(view.get("[data-test=comparison-notice]").text()).toContain("网关未运行");
    view.unmount();
    schedule.stop();
  });

  it("三块配置区按证明服务、参考值、执行排列且都不带标题", async () => {
    const view = await mountView();

    const labels = view
      .findAll(".config-card")
      .map((node) => node.attributes("aria-label"))
      .filter((label) => label !== undefined);
    expect(labels).toEqual(["证明服务配置", "参考值配置", "执行配置"]);
    for (const label of labels) {
      // 卡片本身不带标题；参考值配置里嵌的基线子块有自己的小标题，不算卡片标题。
      const directHeadings = Array.from(
        view.get(`[aria-label="${label}"]`).element.children,
      ).filter((child) => child.tagName === "H2");
      expect(directHeadings).toHaveLength(0);
    }
    view.unmount();
  });

  it("证明服务配置区拆分显示域名与端口并保存端口", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({
      ...readySettings,
      infravsUrl: "http://attestation-service.example:3893",
    });
    const config = useTraceRecheckConfig();
    const view = await mountView();

    const host = view.get("[data-test=trace-infravs-url]");
    const port = view.get('[data-test="trace-infravs-port"] input');
    expect((host.element as HTMLInputElement).value).toBe("http://attestation-service.example");
    expect((port.element as HTMLInputElement).value).toBe("3893");

    await host.setValue("http://attestation-service.example:4444");
    await flushPromises();
    expect((port.element as HTMLInputElement).value).toBe("4444");
    expect(config.traceRecheck.value.infravsUrl).toBe("http://attestation-service.example:4444");

    await host.trigger("blur");
    await flushPromises();
    expect((host.element as HTMLInputElement).value).toBe("http://attestation-service.example");

    await host.setValue("http://attestation-service.example");
    await flushPromises();
    await port.setValue("8443");
    await flushPromises();
    expect(config.traceRecheck.value.infravsUrl).toBe("http://attestation-service.example:8443");
    view.unmount();
  });

  it("证明服务端口错误显示在字段覆盖层内且不改变配置行结构", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();
    const row = view.get(".config-row");
    const port = view.get('[data-test="trace-infravs-port"] input');

    await port.setValue("0");
    await flushPromises();

    expect(view.get('[data-test="trace-infravs-port"] .port-input-error').text()).toContain(
      "端口范围",
    );
    expect(row.findAll(".config-field")).toHaveLength(2);
    view.unmount();
  });

  it("证明服务地址逐键输入带端口的地址时不改写草稿", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings, infravsUrl: "" });
    const config = useTraceRecheckConfig();
    const view = await mountView();
    const host = view.get("[data-test=trace-infravs-url]");
    const input = host.element as HTMLInputElement;
    const target = "https://127.0.0.1:19443";

    for (let index = 1; index <= target.length; index += 1) {
      input.value = target.slice(0, index);
      await host.trigger("input");
    }
    await flushPromises();

    expect((host.element as HTMLInputElement).value).toBe(target);
    expect(config.traceRecheck.value.infravsUrl).toBe(target);
    expect(
      (view.get('[data-test="trace-infravs-port"] input').element as HTMLInputElement).value,
    ).toBe("19443");

    await host.trigger("blur");
    await flushPromises();
    expect((host.element as HTMLInputElement).value).toBe("https://127.0.0.1");
    view.unmount();
  });

  it("证明服务地址失焦落盘，不逐键写缓存", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({
      ...readySettings,
      infravsUrl: "http://attestation-service.example",
    });
    const config = useTraceRecheckConfig();
    const view = await mountView();
    api.flushSettingsCache.mockClear();
    const host = view.get("[data-test=trace-infravs-url]");
    const port = view.get('[data-test="trace-infravs-port"] input');

    await port.setValue("8443");
    await flushPromises();
    expect(config.traceRecheck.value.infravsUrl).toBe("http://attestation-service.example:8443");
    expect(api.flushSettingsCache).not.toHaveBeenCalled();

    await view.get('[data-test="trace-infravs-port"]').trigger("focusout");
    await flushPromises();
    expect(api.flushSettingsCache).toHaveBeenCalledTimes(1);

    api.flushSettingsCache.mockClear();
    await host.setValue("http://attestation-service.example");
    await flushPromises();
    expect(api.flushSettingsCache).not.toHaveBeenCalled();
    await host.trigger("blur");
    await flushPromises();
    expect(api.flushSettingsCache).toHaveBeenCalledTimes(1);
    view.unmount();
  });

  it("证明服务凭据失焦落盘，不逐键写缓存", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const config = useTraceRecheckConfig();
    const view = await mountView();
    api.flushSettingsCache.mockClear();
    const key = view.get("input[data-test=trace-infravs-key]");

    await key.setValue("new-secret");
    await flushPromises();
    expect(config.traceRecheck.value.infravsApiKey).toBe("new-secret");
    expect(api.flushSettingsCache).not.toHaveBeenCalled();

    await key.trigger("blur");
    await flushPromises();
    expect(api.flushSettingsCache).toHaveBeenCalledTimes(1);
    view.unmount();
  });

  it("证明服务地址非法时不保存、显示格式错误并阻止对比", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings, infravsUrl: "" });
    const config = useTraceRecheckConfig();
    const view = await mountView();
    const host = view.get("[data-test=trace-infravs-url]");

    for (const invalid of [
      "ht tp://bad host!!",
      "capi.tsk.com",
      "https://",
      "https://capi.tsk.com@evil.com",
    ]) {
      await host.setValue(invalid);
      await flushPromises();
      expect(config.traceRecheck.value.infravsUrl).toBe("");
      expect(view.find("[data-test=trace-infravs-url-error]").exists()).toBe(true);
      expect(view.get("[data-test=compare-now]").attributes("disabled")).toBeDefined();
      expect(view.get("[data-test=compare-hint]").text()).toContain("格式非法");
    }
    view.unmount();
  });

  it("证明服务地址非法时输入框标红，失焦后恢复已保存配置", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({
      ...readySettings,
      infravsUrl: "http://attestation-service.example:3893",
    });
    const config = useTraceRecheckConfig();
    const view = await mountView();
    const host = view.get("[data-test=trace-infravs-url]");
    const port = view.get('[data-test="trace-infravs-port"] input');

    await host.setValue("capi.tsk.com");
    await flushPromises();
    expect(host.classes()).toContain("ant-input-status-error");
    expect(view.find("[data-test=trace-infravs-url-error]").exists()).toBe(true);
    expect(config.traceRecheck.value.infravsUrl).toBe("http://attestation-service.example:3893");

    await host.trigger("blur");
    await flushPromises();
    expect((host.element as HTMLInputElement).value).toBe("http://attestation-service.example");
    expect((port.element as HTMLInputElement).value).toBe("3893");
    expect(host.classes()).not.toContain("ant-input-status-error");
    expect(view.find("[data-test=trace-infravs-url-error]").exists()).toBe(false);
    view.unmount();
  });

  it("证明服务地址不校验 scheme 与回环语义", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings, infravsUrl: "" });
    const config = useTraceRecheckConfig();
    const view = await mountView();
    const host = view.get("[data-test=trace-infravs-url]");

    await host.setValue("http://capi.tsk.com:30524");
    await flushPromises();
    expect(config.traceRecheck.value.infravsUrl).toBe("http://capi.tsk.com:30524");
    expect(view.find("[data-test=trace-infravs-url-error]").exists()).toBe(false);

    await host.setValue("https://127.0.0.1:19443");
    await flushPromises();
    expect(config.traceRecheck.value.infravsUrl).toBe("https://127.0.0.1:19443");
    expect(view.find("[data-test=trace-infravs-url-error]").exists()).toBe(false);
    view.unmount();
  });

  it("证明服务配置区绑定地址与凭据，并支持切换明文", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings, infravsUrl: "" });
    const config = useTraceRecheckConfig();
    const view = await mountView();

    const url = view.get("[data-test=trace-infravs-url]");
    await url.setValue("http://infravs.new");
    await flushPromises();
    expect(config.traceRecheck.value.infravsUrl).toBe("http://infravs.new");
    await view.get('[data-test="trace-infravs-port"] input').setValue("3893");
    await flushPromises();
    expect(config.traceRecheck.value.infravsUrl).toBe("http://infravs.new:3893");
    api.flushSettingsCache.mockClear();
    await url.trigger("blur");
    await flushPromises();
    expect(api.flushSettingsCache).toHaveBeenCalledTimes(1);

    const key = view.get("input[data-test=trace-infravs-key]");
    expect(key.attributes("type")).toBe("password");
    await view.get(".ant-input-password-icon").trigger("click");
    expect(key.attributes("type")).toBe("text");
    view.unmount();
  });

  it("在线参考值服务只给一行指向设置页的提示，不再提供输入", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const config = useTraceRecheckConfig();
    const view = await mountView();

    expect(view.find("[data-test=trace-bundle-path]").exists()).toBe(true);
    expect(view.find("[data-test=rvs-config-hint]").exists()).toBe(false);

    await view.get("[data-test=reference-tab-rvs]").trigger("click");
    await flushPromises();

    expect(config.traceRecheck.value.referenceMode).toBe("rvs");
    expect(view.get("[data-test=rvs-config-hint]").text()).toContain("设置");
    // 报告页不再重复提供 RVS 配置输入：地址与凭据只有设置页那一份。
    expect(view.find("[data-test=trace-rvs-url]").exists()).toBe(false);
    expect(view.find("[data-test=trace-rvs-key]").exists()).toBe(false);
    expect(view.find("[data-test=trace-tenant]").exists()).toBe(false);

    await view.get("[data-test=reference-tab-bundle]").trigger("click");
    expect(view.find("[data-test=trace-bundle-path]").exists()).toBe(true);
    expect(view.find("[data-test=rvs-config-hint]").exists()).toBe(false);
    view.unmount();
  });

  it("执行配置行按模型、定期对比排列，跳数不再提供输入", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...readySettings });
    const view = await mountView();

    const row = view.get('[aria-label="执行配置"]');
    const order = row.findAll("[data-test]").map((node) => node.attributes("data-test"));
    expect(order.indexOf("schedule-model-select")).toBeLessThan(order.indexOf("schedule-enabled"));
    // 期望跳数固定 2 跳，界面不再提供调整入口。
    expect(view.find("[data-test=trace-expected-hops]").exists()).toBe(false);
    view.unmount();
  });

  it("基线清单跟随来源，在线来源对比前显示尚未拉取", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({
      ...readySettings,
      referenceMode: "rvs",
      bundlePath: "",
    });
    const view = await mountView();

    expect(view.find("[data-test=baseline-pending]").exists()).toBe(true);
    expect(view.findAll("[data-test=baseline-corim]")).toHaveLength(0);
    expect(view.get("[data-test=compare-now]").attributes("disabled")).toBeUndefined();
    expect(view.get("[data-test=baseline-source]").text()).toContain("https://rvs.test");

    api.traceReport.mockResolvedValue(
      report({
        references: {
          mode: "rvs",
          source: "https://rvs.test",
          verified: true,
          corims: [{ corim_id: "corim-rvs", layer: "platform", entries: 5 }],
        },
      }),
    );
    await view.get("[data-test=compare-now]").trigger("click");
    await flushPromises();
    expect(view.find("[data-test=baseline-pending]").exists()).toBe(false);
    expect(view.get("[data-test=baseline-corim]").text()).toContain("corim-rvs");
    expect(api.traceReport).toHaveBeenCalledWith(
      expect.objectContaining({
        referenceMode: "rvs",
        rvsUrl: "https://rvs.test",
        rvsApiKey: "shared-rvs-key",
      }),
    );

    // 切回本地再切回在线，重新回到未拉取。
    await view.get("[data-test=reference-tab-bundle]").trigger("click");
    await view.get("[data-test=reference-tab-rvs]").trigger("click");
    await flushPromises();
    expect(view.find("[data-test=baseline-pending]").exists()).toBe(true);
    view.unmount();
  });

  it("配置弹窗底部只保留一行说明", async () => {
    const view = await mountView();
    await view.get("[data-test=open-schedule]").trigger("click");

    const modal = view.findAllComponents(Modal).find((item) => item.props("title") === "对比设置");
    const notes = modal?.findAll(".panel-note") ?? [];
    expect(notes).toHaveLength(1);
    expect(notes[0].text()).toContain("关闭即保存");
    expect(notes[0].text()).toContain("不补跑");
    view.unmount();
  });
});
