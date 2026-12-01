import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import CallLogView from "./CallLogView.vue";

const mocks = vi.hoisted(() => ({ listCalls: vi.fn(), listCallModels: vi.fn(), getCall: vi.fn(), getCallCollectionStatus: vi.fn(), getCallPerformance: vi.fn() }));
vi.mock("../tauri", () => mocks);
const record = {
  id: "local-123", source: "client_ui", model: "model-a", protocol: "chat_completions", stream: true,
  started_at_ms: 1730000000000, status: "success", finished_at_ms: 1730000001200,
  ttft_ms: 120, duration_ms: 1200, http_status: 200, upstream_request_id: null, upstream_response_id: null, input_tokens: 10, output_tokens: null,
  error_code: null, error_message: null, proxy_seen: true,
};
describe("本机调用日志", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    mocks.listCalls.mockResolvedValue({ items: [record], total: 1 });
    mocks.listCallModels.mockResolvedValue(['model-a', 'model-ab']);
    mocks.getCallPerformance.mockResolvedValue({ success: 8, failure: 2, cancelled: 1, running: 1, unknown: 0, success_rate: 80, ttft: { samples: 1, p50: 120, p95: 120 }, proxy_tps: { samples: 0, p50: null, p95: null }, proxy_itl: { samples: 0, p50: null, p95: null }, buckets: [] });
    mocks.getCall.mockResolvedValue(record);
    mocks.getCallCollectionStatus.mockResolvedValue({ write_failures: 0, dropped_events: 0 });
  });
  it("从本机历史枚举模型并即时按选中模型精确筛选", async () => {
    const wrapper = mount(CallLogView); await flushPromises();
    const model = wrapper.get('select[aria-label="调用模型"]');
    expect(model.text()).toContain('model-a');
    expect(model.text()).toContain('model-ab');
    await model.setValue('model-a'); await flushPromises();
    expect(mocks.getCallPerformance.mock.calls.at(-1)?.[0]).toMatchObject({ model: 'model-a', model_exact: true });
    wrapper.unmount();
  });
  it("历史模型为空或查询失败时分别展示状态", async () => {
    mocks.listCallModels.mockResolvedValueOnce([]);
    const empty = mount(CallLogView); await flushPromises();
    expect(empty.text()).toContain('暂无历史模型');
    empty.unmount();
    mocks.listCallModels.mockRejectedValueOnce(new Error('unavailable'));
    const failed = mount(CallLogView); await flushPromises();
    expect(failed.text()).toContain('历史模型加载失败');
    failed.unmount();
  });
  it("在共享筛选下切换性能与记录，并由指标卡切换趋势", async () => {
    const wrapper = mount(CallLogView); await flushPromises();
    expect(wrapper.get('[role="tab"][aria-selected="true"]').text()).toContain('性能概览');
    expect(wrapper.get('[data-test="metric-tps"]').get('span').text()).toBe('TPS单请求生成速率');
    expect(wrapper.get('[data-test="metric-itl"]').get('span').text()).toBe('ITL（均摊）Token 间隔估算');
    await wrapper.get('[data-test="metric-itl"]').trigger('click');
    expect(wrapper.get('[data-test="metric-itl"]').attributes('aria-pressed')).toBe('true');
    expect(wrapper.get('.history-chart').attributes('aria-label')).toContain('ITL');
    await wrapper.get('[role="tab"][data-test="records-tab"]').trigger('click');
    expect(wrapper.get('[data-test="records-tab"]').attributes('aria-selected')).toBe('true');
    expect(wrapper.find('input[placeholder="搜索请求 ID / 调用模型"]').exists()).toBe(true);
    wrapper.unmount();
  });
  it("以真实桶绘制 P50/P95 并通过滑块选择时段", async () => {
    const now = Math.floor(Date.now() / 300_000) * 300_000;
    const p1 = { samples: 2, p50: 100, p95: 150 };
    const p2 = { samples: 2, p50: 200, p95: 300 };
    const mk = (start_ms: number, ttft: typeof p1) => ({ start_ms, success: 2, failure: 0, cancelled: 0, running: 0, unknown: 0, success_rate: 100, ttft, proxy_tps: p1, proxy_itl: p2, rate_excluded: {} });
    mocks.getCallPerformance.mockResolvedValue({ success: 4, failure: 0, cancelled: 0, running: 0, unknown: 0, success_rate: 100, ttft: p2, proxy_tps: p1, proxy_itl: p2, buckets: [mk(now - 300_000, p1), mk(now, p2)], rate_excluded: {} });
    const wrapper = mount(CallLogView); await flushPromises();
    expect(wrapper.find('svg path[stroke-dasharray]').exists()).toBe(true);
    await wrapper.get(`[data-bucket-start="${now - 300_000}"]`).trigger('pointerenter');
    expect(wrapper.text()).toContain('P50 100 ms');
    expect(wrapper.text()).toContain('P95 150 ms');
    expect(Number(wrapper.get('[data-test="selected-bucket"]').attributes('width'))).toBeGreaterThan(0);
    expect(wrapper.findAll('.history-axis span')).toHaveLength(5);
    const filter = mocks.getCallPerformance.mock.calls.at(-1)![0];
    const range = wrapper.get('[data-test="period-range"]');
    expect(Number(range.attributes('data-start'))).toBe(Math.max(now - 300_000, filter.from_ms));
    expect(Number(range.attributes('data-end'))).toBe(Math.min(now, filter.to_ms));
    expect(range.text()).toMatch(/^\d{2}:\d{2}–\d{2}:\d{2}$/);
    await wrapper.get('input[type="range"]').setValue('0');
    expect(wrapper.get('.period-detail').text()).toContain('有效样本 0');
    await wrapper.get('[data-test="records-tab"]').trigger('click');
    await wrapper.get('input[placeholder="搜索请求 ID / 调用模型"]').setValue('alpha');
    await new Promise((resolve) => setTimeout(resolve, 300)); await flushPromises();
    expect(mocks.listCalls.mock.calls.at(-1)?.[0].list_query).toBe('alpha');
    wrapper.unmount();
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
    const wrapper = mount(CallLogView); await flushPromises();
    expect(wrapper.text()).toContain("model-a"); expect(wrapper.text()).toContain("未知");
    await wrapper.get('[data-test="call-detail"]').trigger("click"); await flushPromises();
    expect(mocks.getCall).toHaveBeenCalledWith("local-123");
    expect(wrapper.text()).toContain("local-123"); expect(wrapper.text()).toContain("120 ms"); wrapper.unmount();
  });
  it("按全页筛选统一展示 TTFT", async () => {
    const wrapper = mount(CallLogView); await flushPromises();
    expect(wrapper.text()).toContain("80.00%");
    expect(wrapper.text()).toContain("TTFT · 首 Token 时延");
    expect(wrapper.text()).not.toContain("正式 TTFT");
    expect(wrapper.text()).toContain("120 ms");
    expect(mocks.getCallPerformance).toHaveBeenCalled();
    wrapper.unmount();
  });
  it("指标口径说明真实采样边界、速率估算和样本适用条件", async () => {
    const wrapper = mount(CallLogView); await flushPromises();
    await wrapper.get('.definitions-button').trigger('click');
    const dialog = wrapper.get('[role="dialog"][aria-labelledby="definition-title"]');
    expect(dialog.findAll('dt').map(item => item.text())).toEqual([
      '采样位置', 'TTFT · 首 Token 时延', 'TPS · 单请求生成速率', 'ITL（均摊估算）', '成功率', '统计与历史',
    ]);
    expect(dialog.text()).toContain('本地代理完整读取并解析请求');
    expect(dialog.text()).toContain('心跳、空块和角色字段');
    expect(dialog.text()).toContain('非流式不适用');
    expect(dialog.text()).toContain('首块按 1 Token 估算');
    expect(dialog.text()).toContain('排除首 Token 等待');
    expect(dialog.text()).toContain('P95 是各请求均摊值的 P95');
    expect(dialog.text()).toContain('响应中断计入失败');
    expect(dialog.text()).toContain('分母为 0 时显示「无数据」');
    expect(dialog.text()).toContain('不平均各时段的分位数');
    await dialog.trigger('keydown', { key: 'Escape' });
    expect(wrapper.find('#definition-title').exists()).toBe(false);
    wrapper.unmount();
  });
  it("展示并选择真实时间桶，列表筛选不作为性能统计口径", async () => {
    const now = Math.floor(Date.now() / 300_000) * 300_000;
    const percentiles = { samples: 1, p50: 100, p95: 100 };
    const bucket = { start_ms: now, success: 2, failure: 1, cancelled: 1, running: 0, unknown: 0, success_rate: 66.7, ttft: percentiles, proxy_tps: percentiles, proxy_itl: percentiles };
    mocks.getCallPerformance.mockResolvedValue({ success: 2, failure: 1, cancelled: 1, running: 0, unknown: 0, success_rate: 66.7, ttft: percentiles, proxy_tps: percentiles, proxy_itl: percentiles, buckets: [bucket] });
    const wrapper = mount(CallLogView); await flushPromises();
    await wrapper.get(`[data-bucket-start="${now}"]`).trigger('click');
    expect(wrapper.text()).toContain('成功 2 / 失败 1 / 取消 1');
    await wrapper.get('[data-test="metric-tps"]').trigger('click');
    expect(wrapper.text()).toContain('TPS P50 100.0 Token/s');
    await wrapper.get('[data-test="metric-proxy"]').trigger('click');
    expect(wrapper.get('.history-chart').attributes('aria-label')).toBe('TTFT · 首 Token 时延历史趋势');
    expect(wrapper.text()).toContain('P50 100 ms');
    wrapper.unmount();
  });
  it("详情中缺少可靠计时不编造 TTFT", async () => {
    mocks.getCall.mockResolvedValueOnce({ ...record, ttft_ms: null });
    const wrapper = mount(CallLogView); await flushPromises();
    await wrapper.get('[data-test="call-detail"]').trigger('click'); await flushPromises();
    expect(wrapper.text()).toContain('未知：缺少可靠的代理计时或有效输出');
    wrapper.unmount();
  });
  it("详情直接展示后端统一的速率结果和缺失原因", async () => {
    mocks.getCall.mockResolvedValueOnce({ ...record, rate: { tps: null, itl_ms_per_token: null, reason: 'missing_usage', first_chunk_estimated: false } });
    const wrapper = mount(CallLogView); await flushPromises();
    await wrapper.get('[data-test="call-detail"]').trigger('click'); await flushPromises();
    expect(wrapper.text()).toContain('不可计算：上游未提供输出 Token 用量');
    wrapper.unmount();
  });
  it("速率详情使用后端数值并明确首块估算", async () => {
    mocks.getCall.mockResolvedValueOnce({ ...record, rate: { tps: 50, itl_ms_per_token: 20, reason: null, first_chunk_estimated: true } });
    const wrapper = mount(CallLogView); await flushPromises();
    await wrapper.get('[data-test="call-detail"]').trigger('click'); await flushPromises();
    expect(wrapper.text()).toContain('50.0 Token/s');
    expect(wrapper.text()).toContain('20.0 ms/Token');
    expect(wrapper.text()).toContain('首块按 1 Token 估算');
    wrapper.unmount();
  });
  it("展示窗口和时段未纳入速率的具体原因", async () => {
    const now = Math.floor(Date.now() / 300_000) * 300_000;
    const none = { samples: 0, p50: null, p95: null };
    const bucket = { start_ms: now, success: 1, failure: 0, cancelled: 0, running: 0, unknown: 0, success_rate: 100, ttft: none, proxy_tps: none, proxy_itl: none, rate_excluded: { missing_usage: 1 } };
    mocks.getCallPerformance.mockResolvedValue({ success: 1, failure: 0, cancelled: 0, running: 0, unknown: 0, success_rate: 100, ttft: none, proxy_tps: none, proxy_itl: none, buckets: [bucket], rate_excluded: { missing_usage: 1 } });
    const wrapper = mount(CallLogView); await flushPromises();
    expect(wrapper.text()).toContain('未计入速率：不可计算：上游未提供输出 Token 用量 1 次');
    await wrapper.get(`[data-bucket-start="${now}"]`).trigger('click');
    await wrapper.get('[data-test="metric-tps"]').trigger('click');
    expect(wrapper.text()).toContain('该时段未计入速率：不可计算：上游未提供输出 Token 用量 1 次');
    wrapper.unmount();
  });
  it("仅有取消或进行中的时段仍可选，空指标不绘制为零", async () => {
    const now = Math.floor(Date.now() / 300_000) * 300_000;
    const empty = { samples: 0, p50: null, p95: null };
    const bucket = { start_ms: now, success: 0, failure: 0, cancelled: 1, running: 2, unknown: 0, success_rate: null, ttft: empty, proxy_tps: empty, proxy_itl: empty };
    mocks.getCallPerformance.mockResolvedValue({ success: 0, failure: 0, cancelled: 1, running: 2, unknown: 0, success_rate: null, ttft: empty, proxy_tps: empty, proxy_itl: empty, buckets: [bucket] });
    const wrapper = mount(CallLogView); await flushPromises();
    expect(wrapper.text()).toContain('无数据');
    const timeBucket = wrapper.get(`[data-bucket-start="${now}"]`);
    expect(timeBucket.attributes('aria-label')).toContain('无有效指标');
    await timeBucket.trigger('click');
    expect(wrapper.text()).toContain('取消 1 / 进行中 2');
    await wrapper.get('[data-test="metric-tps"]').trigger('click');
    expect(wrapper.get('.unit').text()).toBe('Token/s');
    await wrapper.get('[data-test="metric-itl"]').trigger('click');
    expect(wrapper.get('.unit').text()).toBe('ms/Token');
    wrapper.unmount();
  });
  it("筛选非流式时明确显示性能指标不适用", async () => {
    const wrapper = mount(CallLogView); await flushPromises();
    const mode = wrapper.findAll('select').find((el) => el.text().includes('非流式'))!;
    await mode.setValue('nonstream');
    await wrapper.get('form').trigger('submit.prevent'); await flushPromises();
    expect(wrapper.text()).toContain('不适用');
    expect(mocks.getCallPerformance.mock.calls.at(-1)?.[0].stream).toBe(false);
    wrapper.unmount();
  });
  it("调用结果筛选与原型一致，并把响应中断显示为失败", async () => {
    const interrupted = { ...record, status: 'interrupted', error_message: '响应缺少正常结束事件' };
    const unknown = { ...record, id: 'unknown-result', status: 'interrupted', error_code: 'process_stopped', error_message: '客户端进程结束，结果未知' };
    mocks.listCalls.mockResolvedValue({ items: [interrupted, unknown], total: 2 });
    mocks.getCall.mockResolvedValueOnce(interrupted);
    const wrapper = mount(CallLogView); await flushPromises();
    await wrapper.get('[data-test="records-tab"]').trigger('click');
    const select = wrapper.get('select[aria-label="调用结果"]');
    expect(select.findAll('option').map(option => option.text())).toEqual([
      '全部调用结果', '成功', '失败', '主动取消', '进行中',
    ]);
    expect(wrapper.findAll('tbody .badge').map(badge => badge.text())).toEqual(['失败', '未知']);
    expect(wrapper.get('tbody').text()).toContain('响应缺少正常结束事件');
    mocks.listCalls.mockResolvedValueOnce({ items: [interrupted], total: 1 });
    await select.setValue('failure'); await flushPromises();
    expect(mocks.listCalls.mock.calls.at(-1)?.[0].status).toBe('failure');
    await wrapper.get('[data-test="call-detail"]').trigger('click'); await flushPromises();
    expect(wrapper.get('[role="dialog"] .badge').text()).toBe('失败');
    wrapper.unmount();
  });
  it("调用详情显示请求结果和来源", async () => {
    const wrapper = mount(CallLogView); await flushPromises();
    await wrapper.get('[data-test="call-detail"]').trigger("click"); await flushPromises();
    expect(wrapper.text()).not.toContain("尝试");
    expect(wrapper.text()).toContain("来源应用");
    expect(wrapper.text()).toContain("200");
    wrapper.unmount();
  });
  it("区分无数据与加载失败", async () => {
    mocks.listCalls.mockResolvedValueOnce({ items: [], total: 0 });
    const empty = mount(CallLogView); await flushPromises();
    await empty.get('[data-test="records-tab"]').trigger('click');
    expect(empty.get('[aria-label="TNG 客户端模型调用日志"] thead').isVisible()).toBe(true);
    expect(empty.text()).toContain("暂无调用记录");
    empty.unmount();
    mocks.listCalls.mockRejectedValueOnce(new Error("不可用"));
    const failed = mount(CallLogView); await flushPromises();
    expect(failed.text()).toContain("加载失败"); failed.unmount();
  });
  it("在列表展示请求 ID、失败摘要、窗口统计和条目范围", async () => {
    mocks.listCalls.mockResolvedValueOnce({ items: [{ ...record, status: 'failure', error_message: '上游返回 HTTP 503' }], total: 35, window_total: 50, window_success: 40, window_failure: 8 });
    mocks.getCallPerformance.mockResolvedValueOnce({ success: 40, failure: 8, cancelled: 2, running: 0, unknown: 0, success_rate: 83.33, ttft: { samples: 0, p50: null, p95: null }, proxy_tps: { samples: 0, p50: null, p95: null }, proxy_itl: { samples: 0, p50: null, p95: null }, buckets: [] });
    const wrapper = mount(CallLogView); await flushPromises();
    expect(wrapper.text()).toContain('local-123');
    expect(wrapper.text()).toContain('上游返回 HTTP 503');
    expect(wrapper.text()).toContain('50');
    expect(wrapper.text()).toContain('40');
    expect(wrapper.text()).toContain('8');
    expect(wrapper.text()).toContain('1–10');
    expect(wrapper.get('tbody').text()).toContain('1.20 s');
    expect(mocks.listCalls.mock.calls[0][0]).toMatchObject({ limit: 10, offset: 0 });
    await wrapper.get('[aria-label="下一页调用记录"]').trigger('click');
    expect(mocks.listCalls.mock.calls.at(-1)?.[0]).toMatchObject({ limit: 10, offset: 10 });
    wrapper.unmount();
  });
  it("显示真实的输入输出用量来源，缺失显示未知", async () => {
    mocks.getCall.mockResolvedValueOnce({ ...record, input_token_source: 'upstream_usage', output_token_source: null });
    const wrapper = mount(CallLogView); await flushPromises();
    await wrapper.get('[data-test="call-detail"]').trigger('click'); await flushPromises();
    expect(wrapper.text()).toContain('输入 / 输出计数来源');
    expect(wrapper.text()).toContain('上游响应 usage');
    expect(wrapper.text()).toContain('上游响应 usage / 未知');
    wrapper.unmount();
  });
});
