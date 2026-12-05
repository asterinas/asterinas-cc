<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from "vue";
import type { PerformanceSummary } from "../tauri";
import {
  clock,
  duration,
  metricTitles,
  metricValue,
  rangeTime,
  shortDate,
  time,
  token,
  units,
  type Metric,
} from "../callLogFormat";

type Bucket = PerformanceSummary["buckets"][number];

const props = defineProps<{
  visible: boolean;
  performance: PerformanceSummary | null;
  performanceError: string;
  appliedStream: boolean | undefined;
  appliedBucketMs: number;
  windowStart: number;
  windowEnd: number;
  rangeHours: string;
  aggregation: string;
}>();

const metric = ref<Metric>("proxy");
const selectedBucketIndex = ref<number | null>(null);
const hoveredBucketIndex = ref<number | null>(null);
const chartElement = ref<SVGElement | null>(null);
const chartWidth = ref(600);
const chartLeft = 58;
const chartRight = computed(() => chartWidth.value - 15);
const plotTop = 23;
const plotBottom = 177;
const plotWidth = computed(() => chartRight.value - chartLeft);

let chartObserver: ResizeObserver | undefined;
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
onBeforeUnmount(() => chartObserver?.disconnect());

// Changing the time range invalidates the selected bucket; a plain refresh keeps it.
watch(
  () => props.rangeHours,
  () => {
    hoveredBucketIndex.value = null;
    selectedBucketIndex.value = null;
  },
);

const emptyPercentiles = { samples: 0, p50: null, p95: null };
const timeline = computed<Bucket[]>(() => {
  if (!props.performance || props.windowStart >= props.windowEnd) return [];
  const interval = props.appliedBucketMs;
  const occupied = new Map(props.performance.buckets.map((bucket) => [bucket.start_ms, bucket]));
  const anchor = props.performance.buckets[0]?.start_ms ?? props.windowEnd;
  const first = anchor + Math.floor((props.windowStart - anchor) / interval) * interval;
  const buckets: Bucket[] = [];
  for (let start = first; start < props.windowEnd; start += interval) {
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

function bucketStats(bucket: Bucket) {
  if (metric.value === "tps") return bucket.proxy_tps;
  return metric.value === "itl" ? bucket.proxy_itl : bucket.ttft;
}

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
    const at = props.windowStart + ((props.windowEnd - props.windowStart) * i) / 4;
    return {
      x: chartX(at),
      label: props.rangeHours === "168" ? shortDateLabel(at) : clockLabel(at),
    };
  }),
);

function chartX(at: number) {
  const range = Math.max(1, props.windowEnd - props.windowStart);
  return chartLeft + ((at - props.windowStart) * plotWidth.value) / range;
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

const selectedMetric = computed(() => {
  const bucket = selectedPeriod.value;
  if (!bucket) return emptyPercentiles;
  if (metric.value === "success")
    return { p50: bucket.success_rate, p95: null, samples: bucket.success + bucket.failure };
  return bucketStats(bucket);
});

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
    const start = Math.max(props.windowStart, bucket.start_ms);
    const end = Math.min(props.windowEnd, bucket.start_ms + props.appliedBucketMs);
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

const selectedRangeLabel = computed(() =>
  selectedRange.value
    ? `${rangeTime(selectedRange.value.start, props.rangeHours)}–${clockLabel(selectedRange.value.end)}`
    : "无时段",
);

function rangeLabel(value: number) {
  return rangeTime(value, props.rangeHours);
}
function clockLabel(value: number) {
  return clock.format(value);
}
function shortDateLabel(value: number) {
  return shortDate.format(value);
}
</script>

<template>
  <section
    v-show="visible"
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
            >{{ appliedStream === false ? "不适用" : (performance.proxy_tps.p50?.toFixed(1) ?? "—")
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
            >{{ appliedStream === false ? "不适用" : (performance.proxy_itl.p50?.toFixed(1) ?? "—")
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
              >{{ rangeLabel(windowStart) }} — {{ rangeLabel(windowEnd) }} ·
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
                  '查看 ' + time(point.start) + ' 时段' + (point.y === null ? '，无有效指标' : '')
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
            成功 {{ token(selectedPeriod.success) }} / 失败 {{ token(selectedPeriod.failure) }} /
            取消 {{ token(selectedPeriod.cancelled) }} / 进行中 {{ token(selectedPeriod.running) }}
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
        性能分位数只统计成功、完整且满足计量条件的流式请求。成功率分母为成功与失败。 ITL 为按 Token
        数均摊的估算值，P95 是请求均摊值的分位数。空时段显示无数据，曲线在该时段断开。
      </p>
    </template>
  </section>
</template>

<style scoped>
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

@media (max-width: 900px) {
  .metric-cards {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

@media (max-width: 600px) {
  .metric-cards {
    grid-template-columns: 1fr 1fr;
  }
}
</style>
