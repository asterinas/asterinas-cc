<script setup lang="ts">
import { nextTick, ref } from "vue";
import { CloseOutlined, QuestionCircleOutlined } from "@ant-design/icons-vue";
import CallLogDetail from "../components/CallLogDetail.vue";
import CallLogPerformance from "../components/CallLogPerformance.vue";
import CallLogTable from "../components/CallLogTable.vue";
import { token } from "../callLogFormat";
import { useCallLogQuery } from "../composables/useCallLogQuery";

const {
  items,
  total,
  windowTotal,
  windowSuccess,
  windowFailure,
  performance,
  performanceError,
  activeTab,
  windowStart,
  windowEnd,
  appliedBucketMs,
  appliedStream,
  loading,
  error,
  selected,
  detailError,
  rangeHours,
  model,
  historicalModels,
  modelsError,
  listQuery,
  status,
  mode,
  page,
  pageSize,
  pages,
  aggregation,
  search,
  changeRange,
  searchRecords,
  scheduleSearch,
  move,
  switchTab,
  openDetail,
  closeDetail,
} = useCallLogQuery();

const showDefinitions = ref(false);
const shellElement = ref<HTMLElement | null>(null);
const dialogClose = ref<HTMLButtonElement | null>(null);
const detailRef = ref<InstanceType<typeof CallLogDetail> | null>(null);
let returnFocus: HTMLElement | null = null;

function closeDialog() {
  const trigger = returnFocus;
  closeDetail();
  showDefinitions.value = false;
  returnFocus = null;
  if (trigger) void nextTick(() => trigger.focus());
}

async function focusDialog() {
  shellElement.value?.scrollIntoView({ block: "start" });
  await nextTick();
  if (showDefinitions.value) dialogClose.value?.focus({ preventScroll: true });
  else detailRef.value?.focusClose();
}

function openDefinitions(event: MouseEvent) {
  returnFocus = event.currentTarget as HTMLElement;
  showDefinitions.value = true;
  void focusDialog();
}

async function onOpenDetail(id: string, event: MouseEvent) {
  const trigger = event.currentTarget as HTMLElement;
  if (await openDetail(id)) {
    returnFocus = trigger;
    void focusDialog();
  }
}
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
      <CallLogPerformance
        :visible="activeTab === 'overview'"
        :performance="performance"
        :performance-error="performanceError"
        :applied-stream="appliedStream"
        :applied-bucket-ms="appliedBucketMs"
        :window-start="windowStart"
        :window-end="windowEnd"
        :range-hours="rangeHours"
        :aggregation="aggregation"
      />
      <CallLogTable
        :visible="activeTab === 'records'"
        :items="items"
        :total="total"
        :page="page"
        :page-size="pageSize"
        :pages="pages"
        :loading="loading"
        :error="error"
        :list-query="listQuery"
        :status="status"
        @update:list-query="listQuery = $event"
        @update:status="status = $event"
        @search-records="searchRecords"
        @schedule-search="scheduleSearch"
        @move="move"
        @open-detail="onOpenDetail"
      />
      <p v-if="detailError" class="notice" role="alert">{{ detailError }}</p>
    </div>
    <CallLogDetail
      v-if="selected"
      ref="detailRef"
      :record="selected"
      :error="detailError"
      @close="closeDialog"
    />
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
  .tabs > span {
    display: none;
  }
}

@media (max-width: 600px) {
  .filters {
    align-items: flex-start;
  }
}
</style>
