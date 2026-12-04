<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import {
  CloseOutlined,
  LeftOutlined,
  QuestionCircleOutlined,
  RightOutlined,
} from "@ant-design/icons-vue";
import {
  getCall,
  getCallPerformance,
  listCallModels,
  listCalls,
  type CallFilter,
  type CallRecord,
  type PerformanceSummary,
} from "../tauri";

const items = ref<CallRecord[]>([]);
const total = ref(0);
const windowTotal = ref(0);
const windowSuccess = ref(0);
const windowFailure = ref(0);
const performance = ref<PerformanceSummary | null>(null);
const performanceError = ref("");
type Metric = "proxy" | "tps" | "itl" | "success";
type Bucket = PerformanceSummary["buckets"][number];
const metric = ref<Metric>("proxy");
const metricTitles: Record<Metric, string> = {
  proxy: "TTFT · 首 Token 时延",
  tps: "TPS · 单请求生成速率",
  itl: "ITL · 均摊 Token 间隔",
  success: "调用成功率",
};
const units: Record<Metric, string> = {
  proxy: "ms",
  tps: "Token/s",
  itl: "ms/Token",
  success: "%",
};
const activeTab = ref<"overview" | "records">("overview");
const showDefinitions = ref(false);
const dialogClose = ref<HTMLButtonElement | null>(null);
let returnFocus: HTMLElement | null = null;
const windowStart = ref(0);
const windowEnd = ref(0);
const appliedBucketMs = ref(60 * 60_000);
const appliedStream = ref<boolean | undefined>(undefined);
const selectedBucketIndex = ref<number | null>(null);
const hoveredBucketIndex = ref<number | null>(null);
const loading = ref(false);
const error = ref("");
const selected = ref<CallRecord | null>(null);
const callSourceLabels: Record<string, string> = {
  client_ui: "客户端界面",
  external_proxy: "外部程序（本地代理）",
};
const detailError = ref("");
const rangeHours = ref("1");
const model = ref("");
const historicalModels = ref<string[]>([]);
const modelsError = ref("");
const listQuery = ref("");
const status = ref("");
const mode = ref("");
const page = ref(1);
const pageSize = 10;
let searchTimer: number | undefined;
let chartObserver: ResizeObserver | undefined;
let sequence = 0;
let listSequence = 0;
let activeListFilter: CallFilter | undefined;
let previousWindowTotal: number | null = null;
const chartElement = ref<SVGElement | null>(null);
const shellElement = ref<HTMLElement | null>(null);
const chartWidth = ref(600);
const chartLeft = 58;
const chartRight = computed(() => chartWidth.value - 15);
const plotTop = 23;
const plotBottom = 177;
const plotWidth = computed(() => chartRight.value - chartLeft);
watch(
  chartElement,
  (element) => {
    chartObserver?.disconnect();
    if (!element || typeof ResizeObserver === "undefined") return;
    chartObserver = new ResizeObserver(([entry]) => {
      if (entry.contentRect.width > 0) chartWidth.value = entry.contentRect.width;
    });
    chartObserver.observe(element);
  },
  { flush: "post" },
);

const pages = computed(() => Math.max(1, Math.ceil(total.value / pageSize)));
const emptyPercentiles = { samples: 0, p50: null, p95: null };
const timeline = computed<Bucket[]>(() => {
  if (!performance.value || windowStart.value >= windowEnd.value) return [];
  const interval = appliedBucketMs.value;
  const occupied = new Map(performance.value.buckets.map((bucket) => [bucket.start_ms, bucket]));
  const anchor = performance.value.buckets[0]?.start_ms ?? windowEnd.value;
  const first = anchor + Math.floor((windowStart.value - anchor) / interval) * interval;
  const buckets: Bucket[] = [];
  for (let start = first; start < windowEnd.value; start += interval) {
    buckets.push(
      occupied.get(start) ?? {
        start_ms: start,
        success: 0,
        failure: 0,
        cancelled: 0,
        running: 0,
        unknown: 0,
        success_rate: null,
        ttft: emptyPercentiles,
        proxy_tps: emptyPercentiles,
        proxy_itl: emptyPercentiles,
      },
    );
  }
  return buckets;
});
const selectedPeriod = computed(() => {
  const active = hoveredBucketIndex.value ?? selectedBucketIndex.value;
  return (
    (active === null ? undefined : timeline.value[active]) ??
    timeline.value
      .filter(
        (bucket) =>
          (metric.value === "success" ? bucket.success_rate : bucketStats(bucket).p50) !== null,
      )
      .at(-1) ??
    timeline.value.at(-1)
  );
});
const selectedIndex = computed(() =>
  Math.max(
    0,
    timeline.value.findIndex((b) => b.start_ms === selectedPeriod.value?.start_ms),
  ),
);
const selectedRange = computed(() => chartPoints.value[selectedIndex.value] ?? null);
const axisTicks = computed(() =>
  Array.from({ length: 5 }, (_, i) => {
    const at = windowStart.value + ((windowEnd.value - windowStart.value) * i) / 4;
    return {
      x: chartX(at),
      label: rangeHours.value === "168" ? shortDate.format(at) : clock.format(at),
    };
  }),
);
function chartX(at: number) {
  const range = Math.max(1, windowEnd.value - windowStart.value);
  return chartLeft + ((at - windowStart.value) * plotWidth.value) / range;
}
const selectedHighlight = computed(() => {
  if (!selectedRange.value) return null;
  const { start, end } = selectedRange.value;
  return { x: chartX(start), width: Math.max(0, chartX(end) - chartX(start)) };
});
function selectBucketIndex(index: number) {
  hoveredBucketIndex.value = null;
  selectedBucketIndex.value = timeline.value[index] ? index : null;
}
const insufficientRateReason = "不可计算：有效输出间隔或Token数量不足";
const rateReasons: Record<string, string> = {
  not_success: "调用未完整成功",
  output_before_retry: "输出后重试，速率不可计算",
  output_usage_unavailable: insufficientRateReason,
  output_interval_unavailable: insufficientRateReason,
};
const selectedRate = computed(() => {
  const rate = selected.value?.rate;
  if (rate?.reason === "output_usage_unavailable" && selected.value?.output_tokens == null) {
    return { reason: "不可计算：Token 用量缺失" };
  }
  if (!rate || rate.reason) {
    return { reason: rateReasons[rate?.reason ?? ""] ?? "缺少速率数据" };
  }
  return { tps: rate.tps, itl: rate.itl_ms_per_token, estimated: rate.first_chunk_estimated };
});
const bucketMs = computed(() =>
  rangeHours.value === "1" ? 5 * 60_000 : rangeHours.value === "24" ? 60 * 60_000 : 6 * 60 * 60_000,
);
const selectedMetric = computed(() => {
  const bucket = selectedPeriod.value;
  if (!bucket) return emptyPercentiles;
  if (metric.value === "success")
    return { p50: bucket.success_rate, p95: null, samples: bucket.success + bucket.failure };
  return bucketStats(bucket);
});
function bucketStats(bucket: Bucket) {
  if (metric.value === "tps") return bucket.proxy_tps;
  return metric.value === "itl" ? bucket.proxy_itl : bucket.ttft;
}
const hasP95 = computed(() => metric.value === "proxy" || metric.value === "itl");
const chartMax = computed(() => {
  if (metric.value === "success") return 100;
  const values = timeline.value.flatMap((bucket) => {
    const { p50, p95 } = bucketStats(bucket);
    return [p50 ?? 0, hasP95.value ? (p95 ?? 0) : 0];
  });
  const step = (Math.max(1, ...values) * 1.12) / 4;
  const scale = 10 ** Math.floor(Math.log10(step));
  const rounded = [1, 2, 5, 10].find((n) => n * scale >= step) ?? 10;
  return 4 * rounded * scale;
});
const chartPoints = computed(() =>
  timeline.value.map((bucket) => {
    const start = Math.max(windowStart.value, bucket.start_ms);
    const end = Math.min(windowEnd.value, bucket.start_ms + appliedBucketMs.value);
    const stats = bucketStats(bucket);
    const p50 = metric.value === "success" ? bucket.success_rate : stats.p50;
    const p95 = hasP95.value ? stats.p95 : null;
    const pointY = (value: number | null) =>
      value === null ? null : plotBottom - (value / chartMax.value) * (plotBottom - plotTop);
    return { start, end, x: chartX((start + end) / 2), y: pointY(p50), y95: pointY(p95) };
  }),
);
function seriesPath(series: "y" | "y95") {
  let hasPrevious = false;
  let path = "";
  for (const point of chartPoints.value) {
    const y = point[series];
    if (y !== null) path += `${hasPrevious ? "L" : "M"}${point.x},${y} `;
    hasPrevious = y !== null;
  }
  return path;
}
const chartHasValues = computed(() =>
  chartPoints.value.some((point) => point.y !== null || point.y95 !== null),
);
const metricName = computed(() => metricTitles[metric.value]);
const metricUnit = computed(() => units[metric.value]);
const labels: Record<string, string> = {
  running: "进行中",
  success: "成功",
  failure: "失败",
  interrupted: "中断",
  cancelled: "主动取消",
  unknown: "结果未知",
};
function callResult(record: CallRecord): CallRecord["status"] {
  if (record.status !== "interrupted") return record.status;
  return record.error_code === "process_stopped" ? "unknown" : "failure";
}
function callErrorSummary(record: CallRecord, view: "list" | "detail"): string {
  if (record.error_code === "client_response_wait_failed") {
    return view === "list" ? "响应超时" : "本地代理等待上游响应超时";
  }
  if (view === "detail" || callResult(record) === "unknown") {
    return record.error_message ?? "未知错误";
  }
  switch (record.error_code) {
    case "client_tng_connection_failed":
      return "连接 TNG 失败";
    case "client_response_delivery_failed":
      return record.error_message === "响应无法解析" ? "响应无法解析" : "响应未完整返回";
    case "client_request_failed":
      return "未知异常";
  }
  if (record.status === "interrupted") return "响应未完整返回";
  // Locally detected failures have reserved codes. Other HTTP-backed failures
  // reflect an error response from TNG, including explicit protocol errors on HTTP 200.
  return record.status === "failure" && record.http_status != null
    ? "密态网关返回错误"
    : "未知异常";
}

const clock = new Intl.DateTimeFormat("zh-CN", {
  hour: "2-digit",
  minute: "2-digit",
  hour12: false,
});
const clockWithSeconds = new Intl.DateTimeFormat("zh-CN", {
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hour12: false,
});
const shortDate = new Intl.DateTimeFormat("zh-CN", { month: "2-digit", day: "2-digit" });
function rangeTime(value: number) {
  return `${rangeHours.value === "168" ? shortDate.format(value) + " " : ""}${clock.format(value)}`;
}
const selectedRangeLabel = computed(() =>
  selectedRange.value
    ? `${rangeTime(selectedRange.value.start)}–${clock.format(selectedRange.value.end)}`
    : "无时段",
);
const aggregation = computed(() =>
  rangeHours.value === "1" ? "5 分钟" : rangeHours.value === "24" ? "1 小时" : "6 小时",
);
function time(value: number | null) {
  return value == null ? "—" : new Date(value).toLocaleString("zh-CN", { hour12: false });
}
function recordTime(value: number) {
  return `${shortDate.format(value)} ${clockWithSeconds.format(value)}`;
}
function token(value: number | null) {
  return value == null ? "未知" : value.toLocaleString("zh-CN");
}
function duration(value: number | null) {
  if (value == null) return "—";
  return value >= 1000 ? `${(value / 1000).toFixed(2)} s` : `${Math.round(value)} ms`;
}
function totalDuration(call: CallRecord) {
  if (call.duration_ms != null) return duration(call.duration_ms);
  return call.status === "running" ? "尚未结束" : "未知";
}
function metricValue(value: number | null, kind: Metric) {
  if (value == null) return "无数据";
  if (kind === "proxy") return duration(value);
  return kind === "success" ? `${value.toFixed(2)}%` : `${value.toFixed(1)} ${units[kind]}`;
}
function filter(end: number): CallFilter {
  return {
    from_ms: end - Number(rangeHours.value) * 60 * 60 * 1000,
    to_ms: end,
    model: model.value.trim() || undefined,
    model_exact: model.value ? true : undefined,
    stream: mode.value === "" ? undefined : mode.value === "stream",
  };
}
function withListFilters(currentFilter: CallFilter): CallFilter {
  return {
    ...currentFilter,
    list_query: listQuery.value.trim() || undefined,
    status: status.value || undefined,
    offset: 0,
    limit: pageSize,
  };
}
async function loadList(currentFilter: CallFilter, targetPage: number) {
  const current = ++listSequence;
  loading.value = true;
  try {
    let result = await listCalls(currentFilter);
    if (current !== listSequence) return;
    if (targetPage > 1 && result.total <= (currentFilter.offset ?? 0)) {
      result = await listCalls({ ...currentFilter, offset: 0 });
      if (current !== listSequence) return;
      targetPage = 1;
    }
    items.value = result.items;
    total.value = result.total;
    page.value = targetPage;
    error.value = "";
    return result;
  } catch (e) {
    if (current !== listSequence) return;
    error.value = `加载失败：${String(e)}`;
  } finally {
    if (current === listSequence) loading.value = false;
  }
}
async function refresh() {
  const current = ++sequence;
  const end = Date.now();
  const currentFilter = filter(end);
  const currentBucketMs = bucketMs.value;
  activeListFilter = withListFilters(currentFilter);
  const result = await loadList(activeListFilter, 1);
  if (current !== sequence) return;
  if (result) {
    if (previousWindowTotal !== null && previousWindowTotal !== result.window_total)
      void refreshModels();
    previousWindowTotal = result.window_total;
    windowTotal.value = result.window_total;
    windowSuccess.value = result.window_success;
    windowFailure.value = result.window_failure;
  }
  try {
    const value = await getCallPerformance(currentFilter, currentBucketMs);
    if (current !== sequence) return;
    windowStart.value = currentFilter.from_ms ?? end;
    windowEnd.value = end;
    appliedBucketMs.value = currentBucketMs;
    appliedStream.value = currentFilter.stream;
    performance.value = value;
    windowSuccess.value = value.success;
    windowFailure.value = value.failure;
    windowTotal.value =
      value.success + value.failure + value.cancelled + value.running + value.unknown;
    performanceError.value = "";
  } catch (e) {
    if (current !== sequence) return;
    performance.value = null;
    performanceError.value = `性能统计加载失败：${String(e)}`;
  }
}
function search() {
  if (searchTimer) window.clearTimeout(searchTimer);
  void refresh();
}
function changeRange() {
  hoveredBucketIndex.value = null;
  selectedBucketIndex.value = null;
  search();
}
function searchRecords() {
  if (searchTimer) window.clearTimeout(searchTimer);
  if (!activeListFilter) return;
  activeListFilter = withListFilters(activeListFilter);
  void loadList(activeListFilter, 1);
}
function scheduleSearch() {
  if (searchTimer) window.clearTimeout(searchTimer);
  searchTimer = window.setTimeout(searchRecords, 250);
}
async function refreshModels() {
  try {
    historicalModels.value = await listCallModels();
    modelsError.value = "";
  } catch {
    modelsError.value = "历史模型加载失败";
  }
}
async function move(delta: number) {
  if (loading.value || error.value || !activeListFilter) return;
  const targetPage = Math.min(pages.value, Math.max(1, page.value + delta));
  if (targetPage === page.value) return;
  const offset = (targetPage - 1) * pageSize;
  await loadList({ ...activeListFilter, offset }, targetPage);
}
function switchTab(tab: typeof activeTab.value) {
  if (activeTab.value === tab) return;
  activeTab.value = tab;
  search();
}
function closeDialog() {
  const trigger = returnFocus;
  selected.value = null;
  showDefinitions.value = false;
  returnFocus = null;
  if (trigger) void nextTick(() => trigger.focus());
}
async function focusDialog() {
  shellElement.value?.scrollIntoView({ block: "start" });
  await nextTick();
  dialogClose.value?.focus({ preventScroll: true });
}
function openDefinitions(event: MouseEvent) {
  returnFocus = event.currentTarget as HTMLElement;
  showDefinitions.value = true;
  void focusDialog();
}
async function openDetail(id: string, event: MouseEvent) {
  const trigger = event.currentTarget as HTMLElement;
  detailError.value = "";
  try {
    selected.value = await getCall(id);
    if (!selected.value) detailError.value = "该记录已不存在";
    else {
      returnFocus = trigger;
      void focusDialog();
    }
  } catch (e) {
    detailError.value = `详情加载失败：${String(e)}`;
  }
}
onMounted(() => {
  void refresh();
  void refreshModels();
});
onBeforeUnmount(() => {
  if (searchTimer) window.clearTimeout(searchTimer);
  chartObserver?.disconnect();
  sequence++;
  listSequence++;
});
</script>

<template>
  <section ref="shellElement" class="call-log-shell">
    <div :inert="selected !== null || showDefinitions">
      <header class="call-log-header">
        <div>
          <h1>TNG 客户端调用</h1>
          <p>查看客户端界面及经本地代理发起的模型调用。</p>
        </div>
        <button type="button" class="secondary definitions-button" @click="openDefinitions">
          <QuestionCircleOutlined aria-hidden="true" />指标口径
        </button>
      </header>
      <form class="filters" @submit.prevent="search">
        <label
          >时间范围
          <select v-model="rangeHours" aria-label="时间范围" @change="changeRange">
            <option value="1">最近 1 小时</option>
            <option value="24">最近 24 小时</option>
            <option value="168">最近 7 天</option>
          </select>
        </label>
        <label
          >调用模型
          <select v-model="model" aria-label="调用模型" @change="search">
            <option value="">全部模型</option>
            <option v-if="modelsError" disabled>{{ modelsError }}</option>
            <option v-else-if="historicalModels.length === 0" disabled>暂无历史模型</option>
            <option v-for="name in historicalModels" :key="name" :value="name">{{ name }}</option>
          </select>
        </label>
        <label
          >调用方式
          <select v-model="mode" aria-label="调用方式" @change="search">
            <option value="">全部方式</option>
            <option value="stream">流式</option>
            <option value="nonstream">非流式</option>
          </select>
        </label>
        <span v-if="modelsError" class="model-error" role="status">{{ modelsError }}</span>
      </form>
      <div class="tabs" role="tablist" aria-label="调用信息视图">
        <button
          id="call-overview-tab"
          role="tab"
          type="button"
          aria-controls="call-overview"
          :aria-selected="activeTab === 'overview'"
          @click="switchTab('overview')"
        >
          性能概览
        </button>
        <button
          id="call-records-tab"
          role="tab"
          type="button"
          data-test="records-tab"
          aria-controls="call-records"
          :aria-selected="activeTab === 'records'"
          @click="switchTab('records')"
        >
          调用记录
        </button>
        <span
          >窗口内 {{ token(windowTotal) }} 次调用 · {{ token(windowSuccess) }} 成功 /
          {{ token(windowFailure) }} 失败</span
        >
      </div>
      <section
        v-show="activeTab === 'overview'"
        id="call-overview"
        role="tabpanel"
        class="metrics"
        aria-labelledby="call-overview-tab"
      >
        <p v-if="performanceError" class="state error" role="alert">{{ performanceError }}</p>
        <template v-else-if="performance">
          <div class="metric-cards">
            <button
              type="button"
              class="metric-card"
              data-test="metric-proxy"
              :aria-pressed="metric === 'proxy'"
              aria-label="查看 TTFT 历史趋势"
              @click="metric = 'proxy'"
            >
              <span>TTFT<small>首 Token 时延</small></span>
              <b
                >{{
                  appliedStream === false
                    ? "不适用"
                    : performance.ttft.p50 == null
                      ? "—"
                      : Math.round(performance.ttft.p50)
                }}<small v-if="appliedStream !== false">ms</small></b
              >
              <small>P50 · P95 {{ duration(performance.ttft.p95) }}</small>
              <small>{{ token(performance.ttft.samples) }} 个成功流式样本</small>
            </button>
            <button
              type="button"
              class="metric-card"
              data-test="metric-tps"
              :aria-pressed="metric === 'tps'"
              aria-label="查看 TPS 历史趋势"
              @click="metric = 'tps'"
            >
              <span>TPS<small>单请求生成速率</small></span>
              <b
                >{{
                  appliedStream === false
                    ? "不适用"
                    : (performance.proxy_tps.p50?.toFixed(1) ?? "—")
                }}<small v-if="appliedStream !== false">Token/s</small></b
              >
              <small>P50 · 按单次请求统计</small>
              <small>{{ token(performance.proxy_tps.samples) }} 个用量完整样本</small>
            </button>
            <button
              type="button"
              class="metric-card"
              data-test="metric-itl"
              :aria-pressed="metric === 'itl'"
              aria-label="查看 ITL（均摊）历史趋势"
              @click="metric = 'itl'"
            >
              <span>ITL（均摊）<small>Token 间隔估算</small></span>
              <b
                >{{
                  appliedStream === false
                    ? "不适用"
                    : (performance.proxy_itl.p50?.toFixed(1) ?? "—")
                }}<small v-if="appliedStream !== false">ms/Token</small></b
              >
              <small>P50 · P95 {{ performance.proxy_itl.p95?.toFixed(1) ?? "—" }} ms/Token</small>
              <small>{{ token(performance.proxy_itl.samples) }} 个用量完整样本</small>
            </button>
            <button
              type="button"
              class="metric-card"
              data-test="metric-success"
              :aria-pressed="metric === 'success'"
              aria-label="查看成功率历史趋势"
              @click="metric = 'success'"
            >
              <span>成功率<small>调用完整完成</small></span>
              <b
                >{{ performance.success_rate?.toFixed(2) ?? "无数据"
                }}<small v-if="performance.success_rate != null">%</small></b
              >
              <small
                >{{ token(performance.success) }} /
                {{ token(performance.success + performance.failure) }} 次计入统计</small
              >
              <small>
                另 {{ token(performance.cancelled) }} 次主动取消 /
                {{ token(performance.running) }} 次进行中
                <template v-if="performance.unknown">
                  / {{ token(performance.unknown) }} 次状态未知</template
                >
              </small>
            </button>
          </div>
          <section class="trend" aria-label="调用性能历史趋势">
            <header class="history-header">
              <div>
                <h3>{{ metricName }}趋势</h3>
                <small
                  >{{ rangeTime(windowStart) }} — {{ rangeTime(windowEnd) }} ·
                  {{ aggregation }}聚合</small
                >
              </div>
              <div class="legend">
                <span>{{
                  metric === "success" ? "成功率" : metric === "tps" ? "请求 TPS 的 P50" : "P50"
                }}</span>
                <span v-if="hasP95">P95</span>
              </div>
            </header>
            <div class="chart-wrap">
              <span class="unit">{{ metricUnit }}</span>
              <svg
                ref="chartElement"
                :viewBox="'0 0 ' + chartWidth + ' 208'"
                preserveAspectRatio="none"
                class="history-chart"
                role="img"
                :aria-label="metricName + '历史趋势'"
                @pointerleave="hoveredBucketIndex = null"
              >
                <rect
                  v-if="selectedHighlight"
                  data-test="selected-bucket"
                  :x="selectedHighlight.x"
                  :y="plotTop"
                  :width="selectedHighlight.width"
                  :height="plotBottom - plotTop"
                  fill="#eaf3ff"
                />
                <g v-for="i in 5" :key="i">
                  <line
                    :x1="chartLeft"
                    :y1="plotTop + ((plotBottom - plotTop) * (i - 1)) / 4"
                    :x2="chartRight"
                    :y2="plotTop + ((plotBottom - plotTop) * (i - 1)) / 4"
                    stroke="#eaf0f8"
                  />
                  <text
                    :x="chartLeft - 9"
                    :y="plotTop + ((plotBottom - plotTop) * (i - 1)) / 4 + 3"
                    text-anchor="end"
                    fill="#93a8c2"
                    font-size="11"
                  >
                    {{
                      chartMax < 10
                        ? ((chartMax * (5 - i)) / 4).toFixed(1)
                        : Math.round((chartMax * (5 - i)) / 4)
                    }}
                  </text>
                </g>
                <path
                  :d="seriesPath('y')"
                  fill="none"
                  stroke="#4c96f3"
                  stroke-width="2"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                />
                <path
                  v-if="hasP95"
                  :d="seriesPath('y95')"
                  fill="none"
                  stroke="#69bfc7"
                  stroke-width="1.5"
                  stroke-dasharray="5 4"
                />
                <template v-for="(point, i) in chartPoints" :key="timeline[i].start_ms">
                  <circle
                    v-if="point.y !== null"
                    :cx="point.x"
                    :cy="point.y"
                    :r="i === selectedIndex ? 4 : 3"
                    fill="#4c96f3"
                    stroke="#fff"
                    stroke-width="1.5"
                  />
                  <circle
                    v-if="point.y95 !== null && point.y95 !== point.y"
                    :cx="point.x"
                    :cy="point.y95"
                    :r="i === selectedIndex ? 3.5 : 3"
                    fill="#69bfc7"
                    stroke="#fff"
                    stroke-width="1.5"
                  />
                  <rect
                    :x="chartX(point.start)"
                    :y="plotTop"
                    :width="chartX(point.end) - chartX(point.start)"
                    :height="plotBottom - plotTop"
                    fill="transparent"
                    :data-bucket-start="timeline[i].start_ms"
                    :aria-label="
                      '查看 ' +
                      time(point.start) +
                      ' 时段' +
                      (point.y === null ? '，无有效指标' : '')
                    "
                    @pointerenter="hoveredBucketIndex = i"
                    @click="selectBucketIndex(i)"
                  />
                </template>
                <g class="history-axis" aria-hidden="true">
                  <path
                    v-if="selectedHighlight"
                    :d="`M${selectedHighlight.x},${plotBottom} v4 h${selectedHighlight.width} v-4`"
                    fill="none"
                    stroke="#76a8e8"
                    stroke-width="1.5"
                  />
                  <text
                    v-for="(tick, i) in axisTicks"
                    :key="i"
                    :x="tick.x"
                    y="201"
                    :text-anchor="i === 0 ? 'start' : i === axisTicks.length - 1 ? 'end' : 'middle'"
                  >
                    {{ tick.label }}
                  </text>
                </g>
              </svg>
              <p v-if="!chartHasValues" class="chart-empty">
                {{
                  appliedStream === false && metric !== "success"
                    ? "非流式没有此项流式计量值，可查看成功率及调用总耗时。"
                    : "当前筛选条件没有有效性能样本。"
                }}
              </p>
            </div>
            <div v-if="selectedPeriod && selectedRange" class="period-detail" aria-live="polite">
              <strong
                data-test="period-range"
                :data-start="selectedRange.start"
                :data-end="selectedRange.end"
                >{{ selectedRangeLabel }}</strong
              >
              <span
                >{{ metric === "success" ? "成功率" : metric === "tps" ? "TPS P50" : "P50" }}
                {{ metricValue(selectedMetric.p50, metric) }}</span
              >
              <span v-if="selectedMetric.p95 !== null"
                >P95 {{ metricValue(selectedMetric.p95, metric) }}</span
              >
              <span
                >{{ metric === "success" ? "成功率分母" : "有效样本" }}
                {{ token(selectedMetric.samples) }}</span
              >
              <span>
                成功 {{ token(selectedPeriod.success) }} / 失败
                {{ token(selectedPeriod.failure) }} / 取消 {{ token(selectedPeriod.cancelled) }} /
                进行中 {{ token(selectedPeriod.running) }}
                <template v-if="selectedPeriod.unknown">
                  / 未知 {{ token(selectedPeriod.unknown) }}</template
                >
              </span>
            </div>
            <label class="bucket-slider">
              查看时段
              <input
                type="range"
                min="0"
                :max="Math.max(0, chartPoints.length - 1)"
                :value="selectedIndex"
                :disabled="!chartPoints.length"
                :style="{
                  '--bucket-progress':
                    (100 * selectedIndex) / Math.max(1, chartPoints.length - 1) + '%',
                }"
                @input="selectBucketIndex(Number(($event.target as HTMLInputElement).value))"
              />
              <output>{{ selectedRangeLabel }}</output>
            </label>
          </section>
          <p class="metric-note">
            性能分位数只统计成功、完整且满足计量条件的流式请求。成功率分母为成功与失败。 ITL 为按
            Token 数均摊的估算值，P95 是请求均摊值的分位数。空时段显示无数据，曲线在该时段断开。
          </p>
        </template>
      </section>
      <section
        v-show="activeTab === 'records'"
        id="call-records"
        role="tabpanel"
        class="table-card"
        aria-labelledby="call-records-tab"
      >
        <form class="list-tools" @submit.prevent="searchRecords">
          <input
            v-model="listQuery"
            type="search"
            placeholder="搜索请求 ID / 调用模型"
            aria-label="搜索请求 ID 或调用模型"
            @input="scheduleSearch"
          />
          <select v-model="status" aria-label="调用结果" @change="searchRecords">
            <option value="">全部调用结果</option>
            <option value="success">成功</option>
            <option value="failure">失败</option>
            <option value="cancelled">主动取消</option>
            <option value="running">进行中</option>
          </select>
          <span>此处筛选仅影响记录列表</span>
        </form>
        <div class="table-scroll">
          <table aria-label="TNG 客户端模型调用日志">
            <thead>
              <tr>
                <th>请求时间 / 请求 ID</th>
                <th>调用模型</th>
                <th>输入 Token 数</th>
                <th>输出 Token 数</th>
                <th>调用结果</th>
                <th>总耗时</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody v-if="!error">
              <tr v-for="item in items" :key="item.id">
                <td>
                  <code>{{ item.id }}</code><small :title="time(item.started_at_ms)">{{
                    recordTime(item.started_at_ms)
                  }}</small>
                </td>
                <td>
                  {{ item.model ?? "未知模型" }}<small>{{ item.stream ? "流式" : "非流式" }}</small>
                </td>
                <td>{{ token(item.input_tokens) }}</td>
                <td>{{ token(item.output_tokens) }}</td>
                <td>
                  <span class="badge" :class="callResult(item)">{{
                    labels[callResult(item)] ?? item.status
                  }}</span>
                  <small
                    v-if="
                      callResult(item) === 'failure' ||
                      (callResult(item) === 'unknown' && item.error_message)
                    "
                  >
                    {{ callErrorSummary(item, "list") }}
                  </small>
                </td>
                <td>{{ totalDuration(item) }}</td>
                <td>
                  <button
                    data-test="call-detail"
                    class="link"
                    type="button"
                    @click="openDetail(item.id, $event)"
                  >
                    详情
                  </button>
                </td>
              </tr>
            </tbody>
          </table>
          <p v-if="error" class="state error" role="alert">
            {{ error }} <button type="button" class="link" @click="searchRecords">重试</button>
          </p>
          <p v-else-if="loading && !items.length" class="state" role="status">正在加载调用记录…</p>
          <p v-else-if="!items.length" class="state">暂无调用记录</p>
        </div>
        <footer class="pagination">
          <span
            >{{ token(total) }} 条记录 · 第 {{ total ? (page - 1) * pageSize + 1 : 0 }}–{{
              Math.min(page * pageSize, total)
            }}
            条</span
          >
          <div>
            <button
              type="button"
              aria-label="上一页调用记录"
              :disabled="loading || !!error || page <= 1"
              @click="move(-1)"
            >
              <LeftOutlined aria-hidden="true" />
            </button>
            <span>{{ page }} / {{ pages }}</span>
            <button
              type="button"
              aria-label="下一页调用记录"
              :disabled="loading || !!error || page >= pages"
              @click="move(1)"
            >
              <RightOutlined aria-hidden="true" />
            </button>
          </div>
        </footer>
        <p class="metric-note">Token 数来自上游 usage，缺失时显示未知。仅记录调用元数据。</p>
      </section>
      <p v-if="detailError" class="notice" role="alert">{{ detailError }}</p>
    </div>
    <div v-if="selected" class="modal-backdrop" @click.self="closeDialog()">
      <section
        class="detail-card"
        role="dialog"
        aria-modal="true"
        aria-labelledby="detail-title"
        @keydown.esc="closeDialog()"
      >
        <header>
          <h2 id="detail-title">TNG 客户端调用详情</h2>
          <button ref="dialogClose" type="button" aria-label="关闭调用详情" @click="closeDialog()">
            <CloseOutlined aria-hidden="true" />
          </button>
        </header>
        <div class="detail-body">
          <div class="detail-grid">
            <div class="wide">
              <small>请求 ID</small><strong class="mono">{{ selected.id }}</strong>
            </div>
            <div>
              <small>调用模型</small><strong>{{ selected.model ?? "未知" }}</strong>
            </div>
            <div>
              <small>调用方式</small><strong>{{ selected.stream ? "流式" : "非流式" }}</strong>
            </div>
            <div>
              <small>输入 Token 数</small><strong>{{ token(selected.input_tokens) }}</strong>
            </div>
            <div>
              <small>输出 Token 数</small><strong>{{ token(selected.output_tokens) }}</strong>
            </div>
            <div>
              <small>调用结果</small
              ><strong
                ><span class="badge" :class="callResult(selected)">{{
                  labels[callResult(selected)] ?? selected.status
                }}</span></strong
              >
            </div>
            <div>
              <small>总耗时</small><strong>{{ totalDuration(selected) }}</strong>
            </div>
            <div>
              <small>HTTP 状态</small><strong>{{ selected.http_status ?? "未取得" }}</strong>
            </div>
            <div>
              <small>错误码</small><strong>{{ selected.error_code ?? "—" }}</strong>
            </div>
            <div>
              <small>API 路径</small><strong class="mono">{{ selected.api_path }}</strong>
            </div>
            <div>
              <small>来源应用</small>
              <strong>{{ callSourceLabels[selected.source ?? ""] ?? "未知" }}</strong>
            </div>
          </div>
          <div class="detail-metrics">
            <div>
              <small>TTFT</small
              ><strong>{{ selected.stream ? duration(selected.ttft_ms) : "不适用" }}</strong>
            </div>
            <div>
              <small>TPS</small
              ><strong>{{
                !selected.stream
                  ? "不适用"
                  : selectedRate.tps == null
                    ? "—"
                    : metricValue(selectedRate.tps, "tps")
              }}</strong>
            </div>
            <div>
              <small>ITL（均摊）</small
              ><strong>{{
                !selected.stream
                  ? "不适用"
                  : selectedRate.itl == null
                    ? "—"
                    : metricValue(selectedRate.itl, "itl")
              }}</strong>
            </div>
          </div>
          <dl class="detail-timestamps">
            <div>
              <dt>本地代理接收时间</dt>
              <dd :title="time(selected.started_at_ms)">
                {{ clockWithSeconds.format(selected.started_at_ms) }}
              </dd>
            </div>
            <div>
              <dt>调用结束／终止时间</dt>
              <dd :title="time(selected.finished_at_ms)">
                {{
                  selected.finished_at_ms == null
                    ? selected.status === "running"
                      ? "尚未结束"
                      : "未知"
                    : clockWithSeconds.format(selected.finished_at_ms)
                }}
              </dd>
            </div>
          </dl>
          <template v-if="selected.stream">
            <dl v-if="selected.ttft_ms == null || selectedRate.reason" class="metric-reasons">
              <div v-if="selected.ttft_ms == null">
                <dt>TTFT 不可计算原因</dt>
                <dd>未采集到首段有效输出的时间</dd>
              </div>
              <div v-if="selectedRate.reason">
                <dt>TPS／ITL 不可计算原因</dt>
                <dd>{{ selectedRate.reason }}</dd>
              </div>
            </dl>
            <p v-if="selectedRate.estimated" class="metric-note">首块按 1 Token 估算。</p>
          </template>
          <p
            v-if="selected.error_message || callResult(selected) === 'failure'"
            class="metric-note"
          >
            错误摘要 · {{ callErrorSummary(selected, "detail") }}
          </p>
        </div>
        <footer>
          <button class="secondary" type="button" @click="closeDialog()">关闭</button>
        </footer>
      </section>
    </div>
    <div v-if="showDefinitions" class="modal-backdrop" @click.self="closeDialog()">
      <section
        class="detail-card definitions"
        role="dialog"
        aria-modal="true"
        aria-labelledby="definition-title"
        @keydown.esc="closeDialog()"
      >
        <header>
          <h2 id="definition-title">调用端指标口径</h2>
          <button ref="dialogClose" type="button" aria-label="关闭指标口径" @click="closeDialog()">
            <CloseOutlined aria-hidden="true" />
          </button>
        </header>
        <dl class="detail-body">
          <div>
            <dt>采样位置</dt>
            <dd>
              调用日志和性能指标由本地代理采集。代理完整接收请求后开始计时，读到本机 TNG
              返回的有效正文或思考增量时采样。TTFT、TPS 和 ITL 共用此口径，工具参数不参与计时。
            </dd>
            <dd>
              统计客户端通过本地代理发送的实际推理请求，包括对话、内置 Agent 和外部程序的调用。
            </dd>
          </div>
          <div>
            <dt>TTFT · 首 Token 时延</dt>
            <dd><code>首个有效输出时刻 − 请求开始时刻</code></dd>
            <dd>
              单位 ms。心跳、空块和角色字段不计。Agent
              重试沿用首次请求的计时起点。非流式不适用，时点不可靠时显示未知。
            </dd>
          </div>
          <div>
            <dt>TPS · 单请求生成速率</dt>
            <dd><code>（上游输出 Token 总量 − 1）÷ 首末有效输出间隔（秒）</code></dd>
            <dd>
              单位 Token/s。排除首 Token 等待。按上游最终用量估算，包含上游计入的思考 Token。首块按
              1 Token 估算。
            </dd>
          </div>
          <div>
            <dt>ITL（均摊估算）</dt>
            <dd><code>首末有效输出间隔（毫秒）÷（上游输出 Token 总量 − 1）</code></dd>
            <dd>
              单位 ms/Token。流式分块可能包含多个 Token，ITL 按每次请求的间隔和用量均摊，P95
              是各请求均摊值的 P95。
            </dd>
            <dd>
              TPS 和 ITL 仅统计完整成功的流式请求，要求可靠的首末计时，以及上游最后一次报告至少 2
              个输出 Token。重试前已返回正文或思考时，详情显示「输出后重试，速率不可计算」。
            </dd>
          </div>
          <div>
            <dt>成功率</dt>
            <dd><code>成功数 ÷（成功数 + 失败数）</code></dd>
            <dd>
              最终响应中断计入失败。主动取消、进行中和结果未知排除在分母外，分母为 0
              时显示「无数据」。Agent 同一轮的自动重试合为一次调用，按最终结果统计。
            </dd>
          </div>
          <div>
            <dt>统计与历史</dt>
            <dd>
              TTFT、TPS 和 ITL 的卡片与曲线仅纳入各自符合条件的成功流式调用。P50 / P95
              按筛选范围内的原始样本计算，不平均各时段的分位数。
            </dd>
            <dd>
              无有效样本的时段显示无数据，曲线在该时段断开。上游未提供 Token
              用量时显示未知，详情保留已获取的数据并说明缺失原因。
            </dd>
          </div>
        </dl>
        <footer>
          <button class="secondary" type="button" @click="closeDialog()">关闭</button>
        </footer>
      </section>
    </div>
  </section>
</template>

<style scoped>
.call-log-shell {
  min-width: 0;
  padding: 18px 19px 15px;
  background: #fff;
  border: 1px solid #dfe9f5;
  border-radius: 10px;
  color: #3d597a;
  box-shadow: 0 4px 12px #38629806;
  font:
    13px/1.55 -apple-system,
    BlinkMacSystemFont,
    "Segoe UI",
    "PingFang SC",
    "Microsoft YaHei",
    sans-serif;
}

button {
  cursor: pointer;
  font: inherit;
}

button:disabled {
  cursor: not-allowed;
  opacity: 0.45;
}

.call-log-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
  margin-bottom: 17px;
}

.call-log-header h1 {
  font-size: 22px;
  font-weight: 600;
  color: #29435f;
  margin: 0;
}

.call-log-header p {
  margin: 4px 0 0;
  color: #788da7;
  font-size: 12px;
}

.definitions-button {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-size: 11px;
}

.secondary,
.pagination button {
  border: 1px solid #dbe6f3;
  border-radius: 6px;
  background: #fff;
  color: #5980ad;
  padding: 6px 10px;
  line-height: 20px;
}

.definitions-button {
  padding: 5px 8px;
}

.secondary:hover,
.pagination button:hover:not(:disabled) {
  border-color: #8bb9f4;
  color: #1677ff;
  background: #f7fbff;
}

button:focus-visible,
input:focus-visible,
select:focus-visible {
  outline: 2px solid #8bb9f4;
  outline-offset: 2px;
}

.filters {
  background: #f7faff;
  border: 1px solid #e8eff8;
  border-radius: 7px;
  display: flex;
  align-items: flex-end;
  flex-wrap: wrap;
  gap: 13px;
  padding: 11px 12px;
}

.filters label {
  display: flex;
  align-items: center;
  gap: 7px;
  color: #718eae;
  font-size: 11px;
}

.filters select,
.list-tools input,
.list-tools select {
  min-width: 0;
  max-width: 100%;
  height: 27px;
  padding: 0 8px;
  border: 1px solid #dce7f5;
  border-radius: 5px;
  background: #fff;
  color: #51749e;
  font-size: 11px;
}

.filters select {
  max-width: 220px;
}

.filters select,
.list-tools select {
  appearance: none;
  padding-right: 23px;
  background-image:
    linear-gradient(45deg, transparent 50%, #6589b2 50%),
    linear-gradient(135deg, #6589b2 50%, transparent 50%);
  background-position:
    right 12px center,
    right 8px center;
  background-size: 4px 4px;
  background-repeat: no-repeat;
}

.tabs {
  display: flex;
  align-items: center;
  gap: 24px;
  border-bottom: 1px solid #e6edf7;
  margin-top: 13px;
}

.tabs button {
  color: #8095af;
  border: 0;
  border-bottom: 2px solid transparent;
  background: none;
  padding: 10px 0;
  font-size: 12px;
  font-weight: 500;
}

.tabs button[aria-selected="true"] {
  color: #1677ff;
  border-color: #1677ff;
}

.tabs > span {
  margin-left: auto;
  color: #7e95af;
  font-size: 10px;
  text-align: right;
}

.metric-cards {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 10px;
  margin-top: 17px;
}

.metric-card {
  display: block;
  text-align: left;
  padding: 12px 13px;
  border: 1px solid #e3ebf6;
  border-radius: 6px;
  min-width: 0;
  background: #fff;
  color: #587ca5;
  box-shadow: 0 2px 7px #467bbd04;
}

.metric-card:hover {
  border-color: #a6cbff;
}

.metric-card[aria-pressed="true"] {
  border-color: #a6cbff;
  box-shadow: inset 0 2px 0 #4d9aff;
  background: #f5faff;
}

.metric-card > span {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 5px;
  font-size: 11px;
}

.metric-card b {
  display: block;
  margin: 3px 0;
  font-size: 25px;
  line-height: 1.5;
  color: #355f8c;
  font-weight: 600;
}

.metric-card b small {
  margin-left: 4px;
  font-size: 11px;
  font-weight: 400;
  color: #8aa0ba;
}

.metric-card small {
  font-size: 10px;
  color: #91a9c6;
  line-height: 1.7;
}

.metric-card > small {
  display: block;
}

.trend {
  margin-top: 17px;
  padding: 13px 14px 10px;
  border: 1px solid #e4edf8;
  border-radius: 8px;
  background: #fff;
}

.history-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
}

.history-header h3 {
  font-size: 13px;
  margin: 0;
  color: #4d709b;
  font-weight: 500;
}

.history-header small,
.legend,
.unit,
.metric-note,
.bucket-slider {
  font-size: 10px;
  color: #91a9c6;
}

.legend {
  display: flex;
  gap: 12px;
}

.legend span:before {
  content: "";
  display: inline-block;
  width: 16px;
  border-top: 2px solid #4597ff;
  margin-right: 5px;
  vertical-align: middle;
}

.legend span:nth-child(2):before {
  border-top: 2px dashed #4cc4cf;
}

.chart-wrap {
  height: 208px;
  position: relative;
  margin-top: 7px;
}

.unit {
  position: absolute;
  left: 2px;
  top: 0;
}

.history-chart {
  display: block;
  width: 100%;
  height: 100%;
  overflow: visible;
}

.chart-empty {
  position: absolute;
  inset: 40px 20px;
  display: grid;
  place-items: center;
  text-align: center;
  color: #788faa;
  font-size: 12px;
  background: #ffffffd9;
  pointer-events: none;
}

.history-axis {
  pointer-events: none;
}

.history-axis text {
  fill: #91a9c6;
  font-size: 10px;
}

.period-detail {
  display: flex;
  flex-wrap: wrap;
  gap: 3px 10px;
  min-height: 34px;
  padding: 8px 10px;
  border-radius: 5px;
  background: #f6faff;
  color: #7292b7;
  font-size: 11px;
}

.period-detail strong {
  color: #4887d4;
  font-weight: 500;
}

.bucket-slider {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-top: 8px;
}

.bucket-slider input {
  flex: 1;
  min-width: 0;
  height: 14px;
  margin: 0;
  appearance: none;
  background: transparent;
  --bucket-track: linear-gradient(
    to right,
    #72a9ee var(--bucket-progress),
    #dce7f4 var(--bucket-progress)
  );
}

.bucket-slider input::-webkit-slider-runnable-track {
  height: 5px;
  border-radius: 5px;
  background: var(--bucket-track);
}

.bucket-slider input::-moz-range-track {
  height: 5px;
  border-radius: 5px;
  background: var(--bucket-track);
}

.bucket-slider input::-webkit-slider-thumb {
  appearance: none;
  width: 12px;
  height: 12px;
  margin-top: -3.5px;
  border-radius: 50%;
  background: #72a9ee;
}

.bucket-slider input::-moz-range-thumb {
  width: 12px;
  height: 12px;
  border: 0;
  border-radius: 50%;
  background: #72a9ee;
}

.bucket-slider input:disabled {
  opacity: 0.55;
}

.bucket-slider output {
  white-space: nowrap;
  min-width: 70px;
  text-align: right;
}

.metric-note {
  margin: 12px 0 0;
  line-height: 1.8;
}

.list-tools {
  display: flex;
  gap: 9px;
  align-items: center;
  margin: 15px 0 11px;
  flex-wrap: wrap;
}

.list-tools input {
  width: 245px;
}

.list-tools > span {
  margin-left: auto;
  color: #94aac3;
  font-size: 10px;
}

.table-scroll {
  overflow: auto;
}

table {
  border-collapse: collapse;
  width: 100%;
  table-layout: fixed;
  text-align: left;
  white-space: normal;
  font-size: 11px;
}

th {
  padding: 10px 8px;
  border-top: 1px solid #e6edf7;
  background: #f6f9fd;
  color: #86a0bf;
  font-size: 10px;
  font-weight: 500;
}

th,
td {
  border-bottom: 1px solid #e6edf7;
  overflow-wrap: anywhere;
}

td {
  padding: 11px 8px;
  color: #5e7fa4;
  border-bottom-color: #edf2f8;
}

td .link {
  padding-block: 2px;
  color: #3984e7;
}

th:nth-child(1) {
  width: 24%;
}
th:nth-child(2) {
  width: 18%;
}
th:nth-child(3),
th:nth-child(4) {
  width: 12%;
}
th:nth-child(5) {
  width: 15%;
}
th:nth-child(6) {
  width: 11%;
}
th:nth-child(7) {
  width: 8%;
}

td small {
  display: block;
  margin-top: 3px;
  color: #a0b1c8;
  font-size: 10px;
}

td .badge + small {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

td code {
  font:
    11px/1.5 ui-monospace,
    SFMono-Regular,
    Consolas,
    monospace;
  color: #4d7cb4;
}

.badge {
  display: inline-block;
  border-radius: 4px;
  padding: 2px 6px;
  background: #eef2f6;
  color: #62778a;
  font-size: 10px;
  line-height: 17px;
}

.badge.success {
  background: #eaf8f1;
  color: #398d72;
}

.badge.failure {
  background: #fff0f3;
  color: #b35364;
}

.badge.running {
  background: #edf4ff;
  color: #4078bf;
}

.badge.cancelled {
  background: #f5f1eb;
  color: #806b53;
}

.link {
  border: 0;
  background: none;
  color: #1677ff;
  padding: 0;
}

.state {
  margin: 0;
  padding: 35px 15px;
  border-bottom: 1px solid #e8eff8;
  color: #788faa;
  font-size: 12px;
  text-align: center;
}

.state.error {
  color: #c7473d;
}

.pagination {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin-top: 12px;
  color: #91a9c6;
  font-size: 10px;
}

.pagination div {
  display: flex;
  align-items: center;
  gap: 8px;
}

.pagination button {
  width: 23px;
  height: 23px;
  padding: 2px;
  line-height: 17px;
}

.notice {
  padding: 10px 14px;
  border-radius: 6px;
  background: #fff9e6;
  color: #8d6915;
  margin-bottom: 12px;
}

.mono {
  font-family: ui-monospace, monospace;
}

.modal-backdrop {
  position: absolute;
  inset: 8px;
  border-radius: 10px;
  background: #2b466640;
  backdrop-filter: blur(2px);
  display: flex;
  align-items: flex-start;
  justify-content: center;
  padding: 28px 14px 15px;
  z-index: 1000;
}

.detail-card {
  background: #fff;
  border: 1px solid #d5e2f1;
  border-radius: 10px;
  width: min(600px, 100%);
  max-height: calc(100vh - 59px);
  display: flex;
  flex-direction: column;
  overflow: hidden;
  box-shadow: 0 16px 60px #2c4a6e2e;
}

.detail-card header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
  flex: none;
  border-bottom: 1px solid #e6edf7;
  padding: 14px 19px;
}

.detail-card h2 {
  font-size: 16px;
  font-weight: 600;
  color: #375b84;
  margin: 0;
}

.detail-card header button {
  width: 27px;
  height: 27px;
  background: none;
  border: 1px solid #dfe9f6;
  border-radius: 5px;
  display: grid;
  place-items: center;
  color: #5980ad;
  font-size: 13px;
}

.detail-body {
  min-height: 0;
  overflow: auto;
  padding: 15px 19px;
}

.metric-reasons {
  margin: 12px 0 0;
  display: grid;
  gap: 7px;
  color: #455f78;
}

.metric-reasons > div {
  display: grid;
  grid-template-columns: 11.5em minmax(0, 1fr);
  gap: 2px 12px;
}

@media (max-width: 480px) {
  .metric-reasons > div {
    grid-template-columns: 1fr;
  }
}

.metric-reasons dt {
  font-weight: 600;
}

.metric-reasons dd {
  margin: 0;
}

.detail-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 0 18px;
}

.detail-grid > div {
  border-bottom: 1px solid #eaf0f7;
  padding: 8px 0;
  min-width: 0;
}

.detail-grid .wide {
  grid-column: 1/-1;
}

.detail-timestamps {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 0 18px;
  margin: 0;
  padding: 8px 0;
  border-bottom: 1px solid #eaf0f7;
}

.detail-timestamps dd {
  margin: 0;
  font-variant-numeric: tabular-nums;
}

.detail-grid small,
.detail-metrics small,
.detail-timestamps dt {
  display: block;
  margin-bottom: 3px;
  color: #91a9c6;
  font-size: 10px;
}

.detail-grid strong,
.detail-metrics strong,
.detail-timestamps dd {
  display: block;
  font-size: 12px;
  font-weight: 500;
  color: #527ead;
  overflow-wrap: anywhere;
}

.detail-metrics {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 10px;
  background: #f4f9ff;
  border-radius: 6px;
  padding: 12px;
  margin: 13px 0;
}

.detail-metrics strong {
  font-size: 16px;
  color: #4884d0;
}

.detail-card footer {
  display: flex;
  justify-content: flex-end;
  flex: none;
  padding: 11px 19px;
  border-top: 1px solid #e6edf7;
}

.definitions dl {
  margin: 0;
}

.definitions dl > div:not(:last-child) {
  margin: 0 0 12px;
}

.definitions dt {
  font-size: 12px;
  font-weight: 600;
  color: #4b719e;
}

.definitions dd {
  margin: 3px 0 0;
  font-size: 12px;
  color: #607d9f;
}

.definitions dd code {
  font-size: 11px;
  color: #5177a4;
  overflow-wrap: anywhere;
}

@media (max-width: 900px) {
  .metric-cards {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }

  .list-tools {
    flex-wrap: wrap;
  }

  .tabs > span {
    display: none;
  }
}

@media (max-width: 600px) {
  .detail-grid {
    grid-template-columns: 1fr;
  }

  .detail-grid .wide {
    grid-column: auto;
  }

  .metric-cards {
    grid-template-columns: 1fr 1fr;
  }

  .filters {
    align-items: flex-start;
  }
}
</style>
