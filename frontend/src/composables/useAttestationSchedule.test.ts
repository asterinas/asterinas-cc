import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useAttestationComparison } from "./useAttestationComparison";
import { useAttestationReport } from "./useAttestationReport";
import { useAttestationSchedule } from "./useAttestationSchedule";
import { useInferenceConfig } from "./useInferenceConfig";
import { resetModelDiscovery } from "./useModelDiscovery";
import { useTraceRecheckConfig } from "./useTraceRecheckConfig";
import { useTngConfig } from "./useTngConfig";
import { DEFAULT_ATTESTATION_SCHEDULE } from "../attestationSchedule";
import { DEFAULT_TENANT_ID, DEFAULT_TRACE_RECHECK } from "../traceRecheckConfig";

const api = vi.hoisted(() => ({
  proxyEndpoint: vi.fn(),
  traceBegin: vi.fn(),
  traceProbe: vi.fn(),
  traceReport: vi.fn(),
  setTraceProgressListener: vi.fn(),
  traceHistoryLatest: vi.fn(),
  traceHistoryLatestScheduled: vi.fn(),
  discoverModels: vi.fn(),
}));
vi.mock("../tauri", () => api);

const readyTraceRecheck = {
  ...DEFAULT_TRACE_RECHECK,
  infravsUrl: "http://infravs.test",
  referenceMode: "bundle" as const,
  bundlePath: "/tmp/bundle.tar.gz",
};

const report = {
  schema: "tng-trace-report/v1",
  probe: { nonce: "ab".repeat(32) },
  coverage: { observed: 1 },
  hops: [],
  overall: { verdict: "pass", counts: {} },
  references: { mode: "bundle", source: "/tmp/bundle.tar.gz", verified: false, corims: [] },
  diagnostics: [],
};

const summary = {
  id: 3,
  started_at_epoch_ms: 1_766_000_000_000,
  finished_at_epoch_ms: 1_766_000_002_000,
  trigger: "scheduled" as const,
  reference_mode: "bundle",
  reference_source: "/tmp/bundle.tar.gz",
  expected_hops: null,
  observed_hops: 1,
  verdict: "pass" as const,
  derived_from: null,
  recheck_kind: null,
  replayable: true,
};

const START = new Date(2026, 11, 14, 8, 0, 0, 0);

function prepareInference(): void {
  const inference = useInferenceConfig();
  inference.replaceModelList(["qwen3-8-27b-fp8"]);
  inference.selectModel("qwen3-8-27b-fp8");
  inference.initializeApiKey("business-key");
}

function settings(patch: Partial<typeof DEFAULT_ATTESTATION_SCHEDULE> = {}) {
  return { ...DEFAULT_ATTESTATION_SCHEDULE, enabled: true, ...patch };
}

describe("定期对比调度器", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(START);
    vi.resetAllMocks();
    resetModelDiscovery();
    useAttestationReport().resetAttestationReport();
    useAttestationComparison().resetAttestationComparison();
    useAttestationSchedule().resetAttestationSchedule();
    prepareInference();
    useTraceRecheckConfig().initializeTraceRecheck({ ...readyTraceRecheck });
    useTngConfig().model.value.rvsUrl = "https://shared-rvs.test";
    useTngConfig().markSaved();
    useTngConfig().initializeRvsApiKey("shared-rvs-key");
    api.proxyEndpoint.mockResolvedValue([{ port: 18080 }]);
    api.traceBegin.mockResolvedValue({
      nonce: "ab".repeat(32),
      header_name: "x-tng-trace-nonce",
      header_value: "ab".repeat(32),
    });
    api.traceProbe.mockResolvedValue({ status: 200, bodyExcerpt: "" });
    api.traceReport.mockResolvedValue(report);
    api.traceHistoryLatest.mockResolvedValue(summary);
    api.traceHistoryLatestScheduled.mockResolvedValue(null);
    api.discoverModels.mockResolvedValue(["qwen3-8-27b-fp8"]);
  });

  afterEach(() => {
    useAttestationSchedule().stop();
    vi.useRealTimers();
  });

  it("按间隔触发一次并以定期方式重排", async () => {
    const schedule = useAttestationSchedule();
    schedule.apply(settings({ intervalMinutes: 30 }));
    schedule.start();

    expect(schedule.nextDueAt.value).toBe(new Date(2026, 11, 14, 8, 30).getTime());

    await vi.advanceTimersByTimeAsync(30 * 60_000);

    expect(api.traceReport).toHaveBeenCalledTimes(1);
    expect(api.traceReport).toHaveBeenCalledWith(expect.objectContaining({ trigger: "scheduled" }));
    expect(schedule.lastOutcome.value).toEqual({
      verdict: "pass",
      finishedAtEpochMs: summary.finished_at_epoch_ms,
    });
    expect(schedule.nextDueAt.value).toBe(new Date(2026, 11, 14, 9, 0).getTime());
  });

  it("在线定期对比使用设置页共享的 RVS 地址与凭据", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({
      ...readyTraceRecheck,
      referenceMode: "rvs",
      bundlePath: "",
    });
    const schedule = useAttestationSchedule();
    schedule.apply(settings({ intervalMinutes: 30 }));
    schedule.start();

    await vi.advanceTimersByTimeAsync(30 * 60_000);

    expect(api.traceReport).toHaveBeenCalledWith(
      expect.objectContaining({
        trigger: "scheduled",
        expectedHops: 2,
        pollTimeoutSeconds: 10,
        pollIntervalMs: 500,
        referenceMode: "rvs",
        rvsUrl: "https://shared-rvs.test",
        rvsApiKey: "shared-rvs-key",
        tenantId: DEFAULT_TENANT_ID,
        acceptAnyCert: true,
      }),
    );
  });

  it("前置条件不满足时跳过且不发起对比", async () => {
    useTraceRecheckConfig().initializeTraceRecheck({ ...DEFAULT_TRACE_RECHECK });
    const schedule = useAttestationSchedule();
    schedule.apply(settings({ intervalMinutes: 30 }));
    schedule.start();

    await vi.advanceTimersByTimeAsync(30 * 60_000);

    expect(api.traceProbe).not.toHaveBeenCalled();
    expect(api.traceReport).not.toHaveBeenCalled();
    expect(schedule.lastSkipReason.value).toBe("请填写证明服务地址");
    expect(schedule.nextDueAt.value).toBe(new Date(2026, 11, 14, 9, 0).getTime());
  });

  it("网关未运行时跳过并说明原因", async () => {
    api.proxyEndpoint.mockResolvedValue([]);
    const schedule = useAttestationSchedule();
    schedule.apply(settings({ intervalMinutes: 30 }));
    schedule.start();

    await vi.advanceTimersByTimeAsync(30 * 60_000);

    expect(api.traceReport).not.toHaveBeenCalled();
    expect(schedule.lastSkipReason.value).toBe("网关未运行");
  });

  it("探针返回非 2xx 时中止对比并展示状态码与上游原因", async () => {
    api.traceProbe.mockResolvedValue({
      status: 402,
      bodyExcerpt: JSON.stringify({ error: { message: "Insufficient balance" } }),
    });
    const schedule = useAttestationSchedule();
    schedule.apply(settings({ intervalMinutes: 30 }));
    schedule.start();

    await vi.advanceTimersByTimeAsync(30 * 60_000);

    expect(api.traceReport).not.toHaveBeenCalled();
    expect(api.traceHistoryLatest).not.toHaveBeenCalled();
    expect(useAttestationComparison().runError.value).toContain("HTTP 402");
    expect(useAttestationComparison().runError.value).toContain("Insufficient balance");
    expect(schedule.lastOutcome.value).toBeUndefined();
    expect(schedule.nextDueAt.value).toBe(new Date(2026, 11, 14, 9, 0).getTime());
  });

  it("探针返回 401 且无摘要时展示状态码兜底原因", async () => {
    api.traceProbe.mockResolvedValue({ status: 401, bodyExcerpt: "" });
    const schedule = useAttestationSchedule();
    schedule.apply(settings({ intervalMinutes: 30 }));
    schedule.start();

    await vi.advanceTimersByTimeAsync(30 * 60_000);

    expect(api.traceReport).not.toHaveBeenCalled();
    expect(useAttestationComparison().runError.value).toContain("HTTP 401");
    expect(useAttestationComparison().runError.value).toContain("凭据无效");
  });

  it("定时对比遇到零证明记录时展示原因且不新增历史", async () => {
    api.traceReport.mockRejectedValue("invalid response: 未采集到任何证明记录");
    const schedule = useAttestationSchedule();
    schedule.apply(settings({ intervalMinutes: 30 }));
    schedule.start();

    await vi.advanceTimersByTimeAsync(30 * 60_000);

    expect(api.traceReport).toHaveBeenCalledTimes(1);
    expect(api.traceHistoryLatest).not.toHaveBeenCalled();
    expect(useAttestationComparison().runError.value).toContain("未采集到任何证明记录");
    expect(schedule.lastOutcome.value).toBeUndefined();
    expect(schedule.nextDueAt.value).toBe(new Date(2026, 11, 14, 9, 0).getTime());
  });

  it("已有对比在跑时跳过本次并顺延", async () => {
    let release: (value: unknown) => void = () => {};
    api.traceReport.mockImplementation(
      () =>
        new Promise((resolve) => {
          release = resolve;
        }),
    );

    const schedule = useAttestationSchedule();
    schedule.apply(settings({ intervalMinutes: 30 }));
    schedule.start();

    // 手动对比在途：定时到点后必须让路，而不是并发再跑一次。
    const manual = useAttestationComparison().runComparison("manual");
    await vi.advanceTimersByTimeAsync(30 * 60_000);

    expect(api.traceReport).toHaveBeenCalledTimes(1);
    expect(schedule.lastSkipReason.value).toBe("已有对比正在进行");

    release(report);
    await manual;
  });

  it("停止后不再触发", async () => {
    const schedule = useAttestationSchedule();
    schedule.apply(settings({ intervalMinutes: 30 }));
    schedule.start();
    schedule.stop();

    await vi.advanceTimersByTimeAsync(3 * 60 * 60_000);

    expect(api.traceReport).not.toHaveBeenCalled();
    expect(schedule.nextDueAt.value).toBeUndefined();
  });

  it("重启后从历史恢复上次定期结论", async () => {
    api.traceHistoryLatestScheduled.mockResolvedValue(summary);
    const schedule = useAttestationSchedule();
    schedule.apply(settings({ intervalMinutes: 30 }));
    schedule.start();
    await vi.advanceTimersByTimeAsync(0);

    expect(schedule.lastOutcome.value).toEqual({
      verdict: "pass",
      finishedAtEpochMs: summary.finished_at_epoch_ms,
    });
  });

  it("清除跳过原因入口可清空跳过原因", () => {
    const schedule = useAttestationSchedule();
    schedule.lastSkipReason.value = "网关未运行";

    schedule.clearSkipReason();

    expect(schedule.lastSkipReason.value).toBeUndefined();
  });

  it("定期失败后手动成功清除失败原因", async () => {
    api.traceProbe.mockResolvedValue({ status: 402, bodyExcerpt: '{"detail":"余额不足"}' });
    const schedule = useAttestationSchedule();
    schedule.apply(settings({ intervalMinutes: 30 }));
    schedule.start();
    await vi.advanceTimersByTimeAsync(30 * 60_000);
    const comparison = useAttestationComparison();
    expect(comparison.runError.value).toContain("HTTP 402");

    api.traceProbe.mockResolvedValue({ status: 200, bodyExcerpt: "" });
    await comparison.runComparison("manual");

    expect(comparison.runError.value).toBeUndefined();
  });

  it("手动失败后定期成功清除失败原因", async () => {
    api.traceProbe.mockResolvedValueOnce({ status: 401, bodyExcerpt: "" });
    const comparison = useAttestationComparison();
    await comparison.runComparison("manual");
    expect(comparison.runError.value).toContain("HTTP 401");

    const schedule = useAttestationSchedule();
    schedule.apply(settings({ intervalMinutes: 30 }));
    schedule.start();
    await vi.advanceTimersByTimeAsync(30 * 60_000);

    expect(comparison.runError.value).toBeUndefined();
  });

  it("新的失败覆盖旧的失败原因", async () => {
    api.traceProbe.mockResolvedValueOnce({ status: 401, bodyExcerpt: "" });
    const comparison = useAttestationComparison();
    await comparison.runComparison("manual");
    expect(comparison.runError.value).toContain("HTTP 401");

    api.traceProbe.mockResolvedValueOnce({ status: 402, bodyExcerpt: '{"detail":"余额不足"}' });
    await comparison.runComparison("manual");

    expect(comparison.runError.value).toContain("HTTP 402");
    expect(comparison.runError.value).not.toContain("HTTP 401");
  });
});
