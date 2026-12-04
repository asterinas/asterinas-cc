import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import CallLogView from "./CallLogView.vue";

const mocks = vi.hoisted(() => ({
  listCalls: vi.fn(),
  listCallModels: vi.fn(),
  getCall: vi.fn(),
  getCallCollectionStatus: vi.fn(),
  getCallPerformance: vi.fn(),
}));
vi.mock("../tauri", () => mocks);
const record = {
  id: "local-123",
  source: "client_ui",
  model: "model-a",
  api_path: "/v1/chat/completions",
  stream: true,
  started_at_ms: 1730000000000,
  status: "success",
  finished_at_ms: 1730000001200,
  ttft_ms: 120,
  duration_ms: 1200,
  http_status: 200,
  input_tokens: 10,
  output_tokens: null,
  error_code: null,
  error_message: null,
};
describe("本机调用日志", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mocks.listCalls.mockResolvedValue({ items: [record], total: 1 });
    mocks.listCallModels.mockResolvedValue(["model-a", "model-ab"]);
    mocks.getCallPerformance.mockResolvedValue({
      success: 8,
      failure: 2,
      cancelled: 1,
      running: 1,
      unknown: 0,
      success_rate: 80,
      ttft: { samples: 1, p50: 120, p95: 120 },
      proxy_tps: { samples: 0, p50: null, p95: null },
      proxy_itl: { samples: 0, p50: null, p95: null },
      buckets: [],
    });
    mocks.getCall.mockResolvedValue(record);
  });
  it("从本机历史枚举模型并即时按选中模型精确筛选", async () => {
    const wrapper = mount(CallLogView);
    await flushPromises();
    const model = wrapper.get('select[aria-label="调用模型"]');
    expect(model.text()).toContain("model-a");
    expect(model.text()).toContain("model-ab");
    await model.setValue("model-a");
    await flushPromises();
    expect(mocks.getCallPerformance.mock.calls.at(-1)?.[0]).toMatchObject({
      model: "model-a",
      model_exact: true,
    });
    wrapper.unmount();
  });
  it("历史模型为空或查询失败时分别展示状态", async () => {
    mocks.listCallModels.mockResolvedValueOnce([]);
    const empty = mount(CallLogView);
    await flushPromises();
    expect(empty.text()).toContain("暂无历史模型");
    empty.unmount();
    mocks.listCallModels.mockRejectedValueOnce(new Error("unavailable"));
    const failed = mount(CallLogView);
    await flushPromises();
    expect(failed.text()).toContain("历史模型加载失败");
    failed.unmount();
  });
  it("在共享筛选下切换性能与记录，并由指标卡切换趋势", async () => {
    mocks.getCallCollectionStatus.mockResolvedValueOnce({ write_failures: 20, dropped_events: 0 });
    const wrapper = mount(CallLogView);
    await flushPromises();
    expect(wrapper.text()).not.toContain("日志可能不完整");
    expect(wrapper.get('[role="tab"][aria-selected="true"]').text()).toContain("性能概览");
    expect(wrapper.get('[data-test="metric-tps"]').get("span").text()).toBe("TPS单请求生成速率");
    expect(wrapper.get('[data-test="metric-itl"]').get("span").text()).toBe(
      "ITL（均摊）Token 间隔估算",
    );
    await wrapper.get('[data-test="metric-itl"]').trigger("click");
    expect(wrapper.get('[data-test="metric-itl"]').attributes("aria-pressed")).toBe("true");
    expect(wrapper.get(".history-chart").attributes("aria-label")).toContain("ITL");
    await wrapper.get('[role="tab"][data-test="records-tab"]').trigger("click");
    expect(wrapper.get('[data-test="records-tab"]').attributes("aria-selected")).toBe("true");
    expect(wrapper.find('input[placeholder="搜索请求 ID / 调用模型"]').exists()).toBe(true);
    wrapper.unmount();
  });
  it("在无样本时段断开 P50/P95 并标记每个有效聚合点", async () => {
    const now = Math.floor(Date.now() / 300_000) * 300_000;
    const first = now - 1_200_000;
    const older = now - 900_000;
    const empty = now - 600_000;
    const newer = now - 300_000;
    const p1 = { samples: 2, p50: 100, p95: 150 };
    const p2 = { samples: 2, p50: 200, p95: 300 };
    const mk = (start_ms: number, ttft: typeof p1) => ({
      start_ms,
      success: 2,
      failure: 0,
      cancelled: 0,
      running: 0,
      unknown: 0,
      success_rate: 100,
      ttft,
      proxy_tps: p1,
      proxy_itl: p2,
      rate_excluded: {},
    });
    mocks.getCallPerformance.mockResolvedValue({
      success: 6,
      failure: 0,
      cancelled: 0,
      running: 0,
      unknown: 0,
      success_rate: 100,
      ttft: p2,
      proxy_tps: p1,
      proxy_itl: p2,
      buckets: [mk(first, p1), mk(older, p1), mk(newer, p2)],
      rate_excluded: {},
    });
    const wrapper = mount(CallLogView);
    await flushPromises();
    const chart = wrapper.get(".history-chart");
    for (const path of [chart.get("path[stroke-linecap]"), chart.get("path[stroke-dasharray]")]) {
      const commands = (path.attributes("d") ?? "").trim().split(/\s+/);
      expect(commands.map((command) => command[0])).toEqual(["M", "L", "M"]);
    }
    expect(chart.findAll("circle")).toHaveLength(6);
    const latest = wrapper.get(`[data-bucket-start="${newer}"]`);
    const highlight = () => chart.get('[data-test="selected-bucket"]');
    expect(wrapper.get(".period-detail").text()).toContain("P50 200 ms");
    expect(highlight().attributes("x")).toBe(latest.attributes("x"));
    expect(highlight().attributes("width")).toBe(latest.attributes("width"));
    const midpoint =
      Number(highlight().attributes("x")) + Number(highlight().attributes("width")) / 2;
    expect(
      chart
        .findAll("circle")
        .some((circle) => Math.abs(Number(circle.attributes("cx")) - midpoint) < 0.001),
    ).toBe(true);
    expect(chart.findAll(".history-axis text")).toHaveLength(5);
    expect(chart.get(".history-axis text").attributes("x")).toBe(
      chart.get("g line").attributes("x1"),
    );
    await wrapper.get(`[data-bucket-start="${older}"]`).trigger("pointerenter");
    expect(wrapper.text()).toContain("P50 100 ms");
    expect(wrapper.text()).toContain("P95 150 ms");
    expect(
      Number(wrapper.get('[data-test="selected-bucket"]').attributes("width")),
    ).toBeGreaterThan(0);
    const filter = mocks.getCallPerformance.mock.calls.at(-1)![0];
    const range = wrapper.get('[data-test="period-range"]');
    expect(Number(range.attributes("data-start"))).toBe(Math.max(older, filter.from_ms));
    expect(Number(range.attributes("data-end"))).toBe(Math.min(empty, filter.to_ms));
    expect(range.text()).toMatch(/^\d{2}:\d{2}–\d{2}:\d{2}$/);
    await wrapper.get(`[data-bucket-start="${empty}"]`).trigger("pointerenter");
    expect(wrapper.get(".period-detail").text()).toContain("P50 无数据");
    expect(wrapper.get(".period-detail").text()).toContain("有效样本 0");
    await chart.trigger("pointerleave");
    expect(wrapper.get(".period-detail").text()).toContain("P50 200 ms");
    await wrapper.get('input[type="range"]').setValue("0");
    expect(wrapper.get(".period-detail").text()).toContain("有效样本 0");
    await wrapper.get('[data-test="records-tab"]').trigger("click");
    await wrapper.get('input[placeholder="搜索请求 ID / 调用模型"]').setValue("alpha");
    await new Promise((resolve) => setTimeout(resolve, 300));
    await flushPromises();
    expect(mocks.listCalls.mock.calls.at(-1)?.[0].list_query).toBe("alpha");
    wrapper.unmount();
  });
  it("页面停留时保持查询结果，切换页签后重新分桶并保留选中位置", async () => {
    const end = new Date(2026, 10, 30, 18, 27).getTime();
    const clock = vi.spyOn(Date, "now").mockReturnValue(end);
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    const wrapper = mount(CallLogView);
    const range = () => wrapper.get('[data-test="period-range"]');
    try {
      await flushPromises();
      expect(wrapper.findAll("[data-bucket-start]")).toHaveLength(12);
      expect(range().text()).toBe("18:22–18:27");
      await wrapper.get('input[type="range"]').setValue("0");
      expect(range().text()).toBe("17:27–17:32");
      clock.mockReturnValue(end + 15_000);
      await vi.advanceTimersByTimeAsync(15_000);
      await flushPromises();
      expect(mocks.listCalls).toHaveBeenCalledTimes(1);
      expect(mocks.getCallPerformance).toHaveBeenCalledTimes(1);
      expect(Number(range().attributes("data-start"))).toBe(end - 3_600_000);

      await wrapper.get("#call-records-tab").trigger("click");
      await flushPromises();
      expect(mocks.listCalls).toHaveBeenCalledTimes(2);
      await wrapper.get("#call-overview-tab").trigger("click");
      await flushPromises();
      expect(mocks.getCallPerformance).toHaveBeenCalledTimes(3);
      expect(Number(range().attributes("data-start"))).toBe(end + 15_000 - 3_600_000);
    } finally {
      wrapper.unmount();
      vi.useRealTimers();
      clock.mockRestore();
    }
  });
  it("标明外部程序经本地代理发起的调用", async () => {
    mocks.getCall.mockResolvedValueOnce({ ...record, source: "external_proxy" });
    const wrapper = mount(CallLogView);
    await flushPromises();
    await wrapper.get('[data-test="call-detail"]').trigger("click");
    await flushPromises();
    expect(wrapper.text()).toContain("外部程序（本地代理）");
    wrapper.unmount();
  });
  it("展示本机调用和未知用量，详情来自本地查询", async () => {
    const wrapper = mount(CallLogView);
    await flushPromises();
    expect(wrapper.text()).toContain("model-a");
    expect(wrapper.text()).toContain("未知");
    await wrapper.get('[data-test="call-detail"]').trigger("click");
    await flushPromises();
    expect(mocks.getCall).toHaveBeenCalledWith("local-123");
    expect(wrapper.text()).toContain("local-123");
    expect(wrapper.text()).toContain("120 ms");
    wrapper.unmount();
  });
  it("按全页筛选统一展示 TTFT", async () => {
    const wrapper = mount(CallLogView);
    await flushPromises();
    expect(wrapper.text()).toContain("80.00%");
    expect(wrapper.text()).toContain("TTFT · 首 Token 时延");
    expect(wrapper.text()).not.toContain("正式 TTFT");
    expect(wrapper.text()).toContain("120 ms");
    expect(mocks.getCallPerformance).toHaveBeenCalled();
    wrapper.unmount();
  });
  it("指标口径说明真实采样边界、速率估算和样本适用条件", async () => {
    const wrapper = mount(CallLogView);
    await flushPromises();
    await wrapper.get(".definitions-button").trigger("click");
    const dialog = wrapper.get('[role="dialog"][aria-labelledby="definition-title"]');
    expect(dialog.findAll("dt").map((item) => item.text())).toEqual([
      "采样位置",
      "TTFT · 首 Token 时延",
      "TPS · 单请求生成速率",
      "ITL（均摊估算）",
      "成功率",
      "统计与历史",
    ]);
    expect(dialog.text()).toContain("调用日志和性能指标由本地代理采集");
    expect(dialog.text()).toContain("代理完整接收请求后开始计时");
    expect(dialog.text()).toContain("读到本机 TNG 返回的有效正文或思考增量时采样");
    expect(dialog.text()).toContain("TTFT、TPS 和 ITL 共用此口径，工具参数不参与计时");
    expect(dialog.text()).toContain("Agent 重试沿用首次请求的计时起点");
    expect(dialog.text()).toContain("心跳、空块和角色字段");
    expect(dialog.text()).toContain("非流式不适用");
    expect(dialog.text()).toContain("首块按 1 Token 估算");
    expect(dialog.text()).toContain("排除首 Token 等待");
    expect(dialog.text()).toContain("包含上游计入的思考 Token");
    expect(dialog.text()).toContain("P95 是各请求均摊值的 P95");
    expect(dialog.text()).toContain("响应中断计入失败");
    expect(dialog.text()).toContain("Agent 同一轮的自动重试合为一次调用");
    expect(dialog.text()).toContain("分母为 0 时显示「无数据」");
    expect(dialog.text()).toContain("不平均各时段的分位数");
    await dialog.trigger("keydown", { key: "Escape" });
    expect(wrapper.find("#definition-title").exists()).toBe(false);
    wrapper.unmount();
  });
  it("展示并选择真实时间桶，列表筛选不作为性能统计口径", async () => {
    const now = Math.floor(Date.now() / 300_000) * 300_000;
    const percentiles = { samples: 1, p50: 100, p95: 100 };
    const bucket = {
      start_ms: now,
      success: 2,
      failure: 1,
      cancelled: 1,
      running: 0,
      unknown: 0,
      success_rate: 66.7,
      ttft: percentiles,
      proxy_tps: percentiles,
      proxy_itl: percentiles,
    };
    mocks.getCallPerformance.mockResolvedValue({
      success: 2,
      failure: 1,
      cancelled: 1,
      running: 0,
      unknown: 0,
      success_rate: 66.7,
      ttft: percentiles,
      proxy_tps: percentiles,
      proxy_itl: percentiles,
      buckets: [bucket],
    });
    const wrapper = mount(CallLogView);
    await flushPromises();
    await wrapper.get(`[data-bucket-start="${now}"]`).trigger("click");
    expect(wrapper.text()).toContain("成功 2 / 失败 1 / 取消 1");
    await wrapper.get('[data-test="metric-tps"]').trigger("click");
    expect(wrapper.text()).toContain("TPS P50 100.0 Token/s");
    await wrapper.get('[data-test="metric-proxy"]').trigger("click");
    expect(wrapper.get(".history-chart").attributes("aria-label")).toBe(
      "TTFT · 首 Token 时延历史趋势",
    );
    expect(wrapper.text()).toContain("P50 100 ms");

    await wrapper.get("#call-records-tab").trigger("click");
    await flushPromises();
    const listFilter = mocks.listCalls.mock.calls.at(-1)![0];
    const performanceRequests = mocks.getCallPerformance.mock.calls.length;
    await wrapper.get('select[aria-label="调用结果"]').setValue("running");
    await flushPromises();
    expect(mocks.listCalls.mock.calls.at(-1)?.[0]).toEqual({ ...listFilter, status: "running" });
    await wrapper.get('input[aria-label="搜索请求 ID 或调用模型"]').setValue("local-123");
    await wrapper.get(".list-tools").trigger("submit");
    await flushPromises();
    expect(mocks.listCalls.mock.calls.at(-1)?.[0]).toEqual({
      ...listFilter,
      status: "running",
      list_query: "local-123",
    });
    expect(mocks.getCallPerformance).toHaveBeenCalledTimes(performanceRequests);
    wrapper.unmount();
  });
  it("详情中缺少可靠计时不编造 TTFT", async () => {
    mocks.getCall.mockResolvedValueOnce({ ...record, ttft_ms: null });
    const wrapper = mount(CallLogView);
    await flushPromises();
    await wrapper.get('[data-test="call-detail"]').trigger("click");
    await flushPromises();
    expect(wrapper.text()).toContain("TTFT 不可计算原因");
    expect(wrapper.text()).toContain("未采集到首段有效输出的时间");
    wrapper.unmount();
  });
  it("网关失败在列表显示通用摘要并在详情保留原始错误", async () => {
    const raw =
      "Got bad response during forwarding HTTP cipher text to upstream: full response: : " +
      "HTTP status client error (401 Unauthorized) for url (https://gateway.example.test/models/model-a)";
    const failed = {
      ...record,
      status: "failure",
      http_status: 502,
      ttft_ms: null,
      error_code: "HttpCipherTextBadResponse",
      error_message: raw,
      rate: {
        tps: null,
        itl_ms_per_token: null,
        reason: "not_success",
        first_chunk_estimated: false,
      },
    };
    mocks.listCalls.mockResolvedValue({ items: [failed], total: 1 });
    mocks.getCall.mockResolvedValueOnce(failed);
    const wrapper = mount(CallLogView);
    await flushPromises();
    await wrapper.get('[data-test="records-tab"]').trigger("click");
    const list = wrapper.get("tbody");
    expect(list.text()).toContain("密态网关返回错误");
    expect(list.text()).not.toContain(raw);
    await wrapper.get('[data-test="call-detail"]').trigger("click");
    await flushPromises();
    const detail = wrapper.get('[role="dialog"]');
    const reasons = detail.get(".metric-reasons");
    const timing = detail.get(".detail-timestamps");
    expect(timing.findAll("dt").map((label) => label.text())).toEqual([
      "本地代理接收时间",
      "调用结束／终止时间",
    ]);
    expect(reasons.element.previousElementSibling).toBe(timing.element);
    expect(reasons.findAll("dt").map((term) => term.text())).toEqual([
      "TTFT 不可计算原因",
      "TPS／ITL 不可计算原因",
    ]);
    expect(reasons.findAll("dd").map((value) => value.text())).toEqual([
      "未采集到首段有效输出的时间",
      "调用未完整成功",
    ]);
    expect(detail.text()).toContain("HttpCipherTextBadResponse");
    expect(detail.get(".metric-note").text()).toBe("错误摘要 · " + raw);
    expect(detail.find("details").exists()).toBe(false);
    wrapper.unmount();
  });
  it.each([
    {
      http_status: 400,
      error_code: "400",
      error_message: "1 validation error: thinking.budget_tokens must be less than max_tokens",
    },
    {
      http_status: 200,
      error_code: "provider_unavailable",
      error_message: "The upstream service is unavailable",
    },
    { http_status: 502, error_code: null, error_message: null },
    { http_status: 200, error_code: null, error_message: null },
  ])(
    "收到 TNG 的错误响应时使用统一摘要（HTTP $http_status，错误码 $error_code）",
    async (error) => {
      const failed = { ...record, ...error, status: "failure" };
      mocks.listCalls.mockResolvedValue({ items: [failed], total: 1 });
      mocks.getCall.mockResolvedValueOnce(failed);
      const wrapper = mount(CallLogView);
      await flushPromises();
      await wrapper.get('[data-test="records-tab"]').trigger("click");
      expect(wrapper.get("tbody .badge + small").text()).toBe("密态网关返回错误");
      await wrapper.get('[data-test="call-detail"]').trigger("click");
      await flushPromises();
      const detail = wrapper.get('[role="dialog"]');
      const statusField = detail
        .findAll(".detail-grid > div")
        .find((field) => field.get("small").text() === "HTTP 状态");
      expect(statusField?.get("strong").text()).toBe(String(error.http_status));
      if (error.error_message) {
        expect(detail.get(".metric-note").text()).toBe("错误摘要 · " + error.error_message);
      }
      wrapper.unmount();
    },
  );
  it.each([
    {
      http_status: null,
      error_code: "client_tng_connection_failed",
      error_message: "无法向本机 TNG 发送请求",
      summary: "连接 TNG 失败",
    },
    {
      http_status: 200,
      error_code: "client_response_delivery_failed",
      error_message: "响应未完整返回",
      summary: "响应未完整返回",
    },
    {
      http_status: 200,
      error_code: "client_response_delivery_failed",
      error_message: "响应无法解析",
      summary: "响应无法解析",
    },
    {
      http_status: 200,
      error_code: "client_request_failed",
      error_message: "未知错误",
      summary: "未知异常",
    },
    { http_status: null, error_code: null, error_message: null, summary: "未知异常" },
  ])("保留代理感知的列表短文案（$summary）", async ({ summary, ...error }) => {
    mocks.listCalls.mockResolvedValue({
      items: [{ ...record, ...error, status: "failure" }],
      total: 1,
    });
    const wrapper = mount(CallLogView);
    await flushPromises();
    await wrapper.get('[data-test="records-tab"]').trigger("click");
    expect(wrapper.get("tbody .badge + small").text()).toBe(summary);
    wrapper.unmount();
  });
  it("已有的响应超时记录分别展示列表摘要和检测事实", async () => {
    const timedOut = {
      ...record,
      status: "failure",
      http_status: null,
      ttft_ms: null,
      error_code: "client_response_wait_failed",
      error_message: "等待本机 TNG 响应超时",
    };
    mocks.listCalls.mockResolvedValue({ items: [timedOut], total: 1 });
    mocks.getCall.mockResolvedValueOnce(timedOut);
    const wrapper = mount(CallLogView);
    await flushPromises();
    await wrapper.get('[data-test="records-tab"]').trigger("click");
    const summary = wrapper.get("tbody .badge + small");
    expect(summary.text()).toBe("响应超时");
    await wrapper.get('[data-test="call-detail"]').trigger("click");
    await flushPromises();
    const detail = wrapper.get('[role="dialog"]');
    expect(detail.text()).toContain("client_response_wait_failed");
    expect(detail.get(".metric-note").text()).toBe("错误摘要 · 本地代理等待上游响应超时");
    wrapper.unmount();
  });
  it.each([
    ["output_usage_unavailable", null, "不可计算：Token 用量缺失"],
    ["output_usage_unavailable", 0, "不可计算：有效输出间隔或Token数量不足"],
    ["output_usage_unavailable", 1, "不可计算：有效输出间隔或Token数量不足"],
    ["output_interval_unavailable", 101, "不可计算：有效输出间隔或Token数量不足"],
  ])("速率原因 %s、输出 Token 数 %s 时按需求显示提示", async (reason, output_tokens, copy) => {
    mocks.getCall.mockResolvedValueOnce({
      ...record,
      output_tokens,
      rate: { tps: null, itl_ms_per_token: null, reason, first_chunk_estimated: false },
    });
    const wrapper = mount(CallLogView);
    await flushPromises();
    await wrapper.get('[data-test="call-detail"]').trigger("click");
    await flushPromises();
    const reasons = wrapper.get(".metric-reasons");
    expect(reasons.findAll("dt").map((term) => term.text())).toEqual(["TPS／ITL 不可计算原因"]);
    expect(reasons.get("dd").text()).toBe(copy);
    wrapper.unmount();
  });
  it("速率详情使用后端数值并明确首块估算", async () => {
    mocks.getCall.mockResolvedValueOnce({
      ...record,
      rate: { tps: 50, itl_ms_per_token: 20, reason: null, first_chunk_estimated: true },
    });
    const wrapper = mount(CallLogView);
    await flushPromises();
    await wrapper.get('[data-test="call-detail"]').trigger("click");
    await flushPromises();
    expect(wrapper.text()).toContain("50.0 Token/s");
    expect(wrapper.text()).toContain("20.0 ms/Token");
    expect(wrapper.text()).toContain("首块按 1 Token 估算");
    expect(wrapper.find(".metric-reasons").exists()).toBe(false);
    wrapper.unmount();
  });
  it("性能概览只展示指标和样本数，具体原因在调用详情查看", async () => {
    const now = Math.floor(Date.now() / 300_000) * 300_000;
    const none = { samples: 0, p50: null, p95: null };
    const bucket = {
      start_ms: now,
      success: 1,
      failure: 0,
      cancelled: 0,
      running: 0,
      unknown: 0,
      success_rate: 100,
      ttft: none,
      proxy_tps: none,
      proxy_itl: none,
      rate_excluded: { output_usage_unavailable: 1 },
    };
    mocks.getCallPerformance.mockResolvedValue({
      success: 1,
      failure: 0,
      cancelled: 0,
      running: 0,
      unknown: 0,
      success_rate: 100,
      ttft: none,
      proxy_tps: none,
      proxy_itl: none,
      buckets: [bucket],
      rate_excluded: { output_usage_unavailable: 1 },
    });
    mocks.getCall.mockResolvedValueOnce({
      ...record,
      rate: {
        tps: null,
        itl_ms_per_token: null,
        reason: "output_usage_unavailable",
        first_chunk_estimated: false,
      },
    });
    const wrapper = mount(CallLogView);
    await flushPromises();
    await wrapper.get(`[data-bucket-start="${now}"]`).trigger("click");
    await wrapper.get('[data-test="metric-tps"]').trigger("click");
    expect(wrapper.get(".period-detail").text()).toContain("TPS P50 无数据");
    expect(wrapper.get(".period-detail").text()).toContain("有效样本 0");
    expect(wrapper.text()).not.toContain("未计入速率");
    await wrapper.get('[data-test="records-tab"]').trigger("click");
    await wrapper.get('[data-test="call-detail"]').trigger("click");
    await flushPromises();
    expect(wrapper.get('[role="dialog"] .metric-reasons dd').text()).toBe(
      "不可计算：Token 用量缺失",
    );
    wrapper.unmount();
  });
  it("仅有取消或进行中的时段仍可选，空指标不绘制为零", async () => {
    const now = Math.floor(Date.now() / 300_000) * 300_000;
    const empty = { samples: 0, p50: null, p95: null };
    const bucket = {
      start_ms: now,
      success: 0,
      failure: 0,
      cancelled: 1,
      running: 2,
      unknown: 0,
      success_rate: null,
      ttft: empty,
      proxy_tps: empty,
      proxy_itl: empty,
    };
    mocks.getCallPerformance.mockResolvedValue({
      success: 0,
      failure: 0,
      cancelled: 1,
      running: 2,
      unknown: 0,
      success_rate: null,
      ttft: empty,
      proxy_tps: empty,
      proxy_itl: empty,
      buckets: [bucket],
    });
    const wrapper = mount(CallLogView);
    await flushPromises();
    expect(wrapper.get('[data-test="metric-success"] b').text()).toBe("无数据");
    const timeBucket = wrapper.get(`[data-bucket-start="${now}"]`);
    expect(timeBucket.attributes("aria-label")).toContain("无有效指标");
    await timeBucket.trigger("click");
    expect(wrapper.text()).toContain("取消 1 / 进行中 2");
    await wrapper.get('[data-test="metric-tps"]').trigger("click");
    expect(wrapper.get(".unit").text()).toBe("Token/s");
    await wrapper.get('[data-test="metric-itl"]').trigger("click");
    expect(wrapper.get(".unit").text()).toBe("ms/Token");
    mocks.getCallPerformance.mockResolvedValueOnce({
      success: 0,
      failure: 1,
      cancelled: 0,
      running: 0,
      unknown: 0,
      success_rate: 0,
      ttft: empty,
      proxy_tps: empty,
      proxy_itl: empty,
      buckets: [],
    });
    await wrapper.get("form.filters").trigger("submit");
    await flushPromises();
    expect(wrapper.get('[data-test="metric-success"] b').text()).toBe("0.00%");
    wrapper.unmount();
  });
  it("筛选非流式时明确显示性能指标不适用", async () => {
    const syncCall = {
      ...record,
      stream: false,
      ttft_ms: null,
      rate: {
        tps: null,
        itl_ms_per_token: null,
        reason: "not_stream",
        first_chunk_estimated: false,
      },
    };
    mocks.listCalls.mockResolvedValue({ items: [syncCall], total: 1 });
    mocks.getCall.mockResolvedValueOnce(syncCall);
    const wrapper = mount(CallLogView);
    await flushPromises();
    const mode = wrapper.findAll("select").find((el) => el.text().includes("非流式"))!;
    await mode.setValue("nonstream");
    await wrapper.get("form").trigger("submit.prevent");
    await flushPromises();
    expect(wrapper.text()).toContain("不适用");
    expect(mocks.getCallPerformance.mock.calls.at(-1)?.[0].stream).toBe(false);
    await wrapper.get('[data-test="records-tab"]').trigger("click");
    await wrapper.get('[data-test="call-detail"]').trigger("click");
    await flushPromises();
    const detail = wrapper.get('[role="dialog"]');
    expect(detail.findAll(".detail-metrics strong").map((value) => value.text())).toEqual([
      "不适用",
      "不适用",
      "不适用",
    ]);
    expect(detail.find(".metric-note, .metric-reasons").exists()).toBe(false);
    wrapper.unmount();
  });
  it("调用结果筛选与原型一致，并把响应中断显示为失败", async () => {
    const interrupted = { ...record, status: "interrupted", error_message: "响应缺少正常结束事件" };
    const unknown = {
      ...record,
      id: "unknown-result",
      status: "interrupted",
      error_code: "process_stopped",
      error_message: "客户端进程结束，结果未知",
    };
    mocks.listCalls.mockResolvedValue({ items: [interrupted, unknown], total: 2 });
    mocks.getCall.mockResolvedValueOnce(interrupted);
    const wrapper = mount(CallLogView);
    await flushPromises();
    await wrapper.get('[data-test="records-tab"]').trigger("click");
    const select = wrapper.get('select[aria-label="调用结果"]');
    expect(select.findAll("option").map((option) => option.text())).toEqual([
      "全部调用结果",
      "成功",
      "失败",
      "主动取消",
      "进行中",
    ]);
    expect(wrapper.findAll("tbody .badge").map((badge) => badge.text())).toEqual([
      "失败",
      "结果未知",
    ]);
    expect(wrapper.get("tbody").text()).toContain("响应未完整返回");
    mocks.listCalls.mockResolvedValueOnce({ items: [interrupted], total: 1 });
    await select.setValue("failure");
    await flushPromises();
    expect(mocks.listCalls.mock.calls.at(-1)?.[0].status).toBe("failure");
    await wrapper.get('[data-test="call-detail"]').trigger("click");
    await flushPromises();
    expect(wrapper.get('[role="dialog"] .badge').text()).toBe("失败");
    wrapper.unmount();
  });
  it("调用详情显示请求结果和来源", async () => {
    const wrapper = mount(CallLogView);
    await flushPromises();
    await wrapper.get('[data-test="call-detail"]').trigger("click");
    await flushPromises();
    expect(wrapper.text()).not.toContain("尝试");
    expect(wrapper.text()).toContain("来源应用");
    const detail = wrapper.get('[role="dialog"]').text();
    expect(detail).toContain("API 路径");
    expect(detail).toContain("/v1/chat/completions");
    expect(detail).not.toContain("API 类型");
    expect(wrapper.text()).toContain("200");
    wrapper.unmount();
  });
  it("区分无数据与加载失败", async () => {
    const empty = mount(CallLogView);
    await flushPromises();
    mocks.listCalls.mockResolvedValueOnce({ items: [], total: 0 });
    await empty.get('[data-test="records-tab"]').trigger("click");
    await flushPromises();
    expect(empty.get('[aria-label="TNG 客户端模型调用日志"] thead').isVisible()).toBe(true);
    expect(empty.text()).toContain("暂无调用记录");
    empty.unmount();
    const failed = mount(CallLogView);
    await flushPromises();
    mocks.listCalls.mockRejectedValueOnce(new Error("不可用"));
    await failed.get('[data-test="records-tab"]').trigger("click");
    await flushPromises();
    expect(failed.text()).toContain("加载失败");
    failed.unmount();
  });
  it("在列表展示请求 ID、失败摘要、窗口统计和条目范围", async () => {
    mocks.listCalls.mockResolvedValueOnce({
      items: [
        {
          ...record,
          status: "failure",
          http_status: 503,
          error_code: "503",
          error_message: "上游返回 HTTP 503",
        },
      ],
      total: 35,
      window_total: 50,
      window_success: 40,
      window_failure: 8,
    });
    mocks.getCallPerformance.mockResolvedValueOnce({
      success: 40,
      failure: 8,
      cancelled: 2,
      running: 0,
      unknown: 0,
      success_rate: 83.33,
      ttft: { samples: 0, p50: null, p95: null },
      proxy_tps: { samples: 0, p50: null, p95: null },
      proxy_itl: { samples: 0, p50: null, p95: null },
      buckets: [],
    });
    const wrapper = mount(CallLogView);
    await flushPromises();
    expect(wrapper.text()).toContain("local-123");
    expect(wrapper.text()).toContain("密态网关返回错误");
    expect(wrapper.text()).toContain("50");
    expect(wrapper.text()).toContain("40");
    expect(wrapper.text()).toContain("8");
    expect(wrapper.text()).toContain("1–10");
    expect(wrapper.get("tbody").text()).toContain("1.20 s");
    expect(mocks.listCalls.mock.calls[0][0]).toMatchObject({ limit: 10, offset: 0 });
    mocks.listCalls.mockResolvedValueOnce({ items: [{ ...record, id: "local-112" }], total: 35 });
    await wrapper.get('[aria-label="下一页调用记录"]').trigger("click");
    await flushPromises();
    expect(mocks.listCalls.mock.calls.at(-1)?.[0]).toMatchObject({ limit: 10, offset: 10 });
    wrapper.unmount();
  });
  it("翻页沿用同一查询窗口，只读取目标页", async () => {
    const end = Date.now();
    const clock = vi.spyOn(Date, "now").mockReturnValue(end);
    mocks.listCalls.mockResolvedValue({ items: [record], total: 35 });
    const wrapper = mount(CallLogView);
    try {
      await flushPromises();
      await wrapper.get('[data-test="records-tab"]').trigger("click");
      await flushPromises();
      const firstPage = mocks.listCalls.mock.calls.at(-1)![0];
      const performanceRequests = mocks.getCallPerformance.mock.calls.length;

      clock.mockReturnValue(end + 30_000);
      await wrapper.get('[aria-label="下一页调用记录"]').trigger("click");
      await flushPromises();
      expect(mocks.listCalls.mock.calls.at(-1)?.[0]).toEqual({ ...firstPage, offset: 10 });
      await wrapper.get('[aria-label="上一页调用记录"]').trigger("click");
      await flushPromises();
      expect(mocks.listCalls.mock.calls.at(-1)?.[0]).toEqual(firstPage);

      mocks.listCalls.mockResolvedValueOnce({ items: [], total: 1 });
      mocks.listCalls.mockResolvedValueOnce({ items: [record], total: 1 });
      await wrapper.get('[aria-label="下一页调用记录"]').trigger("click");
      await flushPromises();
      expect(mocks.listCalls.mock.calls.at(-1)?.[0]).toEqual(firstPage);
      expect(wrapper.get(".pagination").text()).toContain("1 / 1");
      expect(mocks.getCallPerformance).toHaveBeenCalledTimes(performanceRequests);
    } finally {
      wrapper.unmount();
      clock.mockRestore();
    }
  });
  it("区分服务端报告的零用量和未知用量", async () => {
    mocks.getCall.mockResolvedValueOnce({ ...record, input_tokens: 0, output_tokens: null });
    const wrapper = mount(CallLogView);
    await flushPromises();
    await wrapper.get('[data-test="call-detail"]').trigger("click");
    await flushPromises();
    const detail = wrapper.get('[role="dialog"]');
    expect(detail.text()).toContain("输入 Token 数0");
    expect(detail.text()).toContain("输出 Token 数未知");
    expect(wrapper.get("#call-records").text()).toContain("Token 数来自上游 usage");
    expect(detail.text()).not.toContain("usage");
    expect(detail.get(".metric-reasons dd").text()).toBe("缺少速率数据");
    wrapper.unmount();
  });
});
