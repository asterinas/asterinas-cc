<script setup lang="ts">
// 远程证明对比结果的展示树：结论 → 概览 → 逐跳 → 层 → 分组 → 逐项。
// 只负责展示，分组与聚合口径全部来自 attestationGroups。
import { computed, ref } from "vue";
import { CheckCircleOutlined, ExclamationCircleOutlined } from "@ant-design/icons-vue";
import type { TraceCheckRow, TraceCheckVerdict, TraceHistoryTrigger, TraceReport } from "../tauri";
import { formatTraceTimestamp } from "../traceTime";
import {
  buildHopViews,
  diagnosticsOf,
  overviewOf,
  rowValues,
  type CheckGroup,
  type GroupTone,
  type LayerGroups,
} from "../attestationGroups";

const props = defineProps<{
  report?: TraceReport;
  probeNonce?: string;
  /** 本次对比的完成时间，已按本地时区格式化；缺省表示没有可展示的时间。 */
  comparisonTime?: string;
  /** 触发方式；缺省（例如没有存档记录）时不臆造，显示占位。 */
  trigger?: TraceHistoryTrigger;
}>();

const triggerLabels: Record<TraceHistoryTrigger, string> = { manual: "手动", scheduled: "定期" };

const hops = computed(() => buildHopViews(props.report));
const overview = computed(() => overviewOf(props.report));
const diagnostics = computed(() => diagnosticsOf(props.report));

const headline = computed(() => {
  const value = props.report;
  if (!value) return { text: "尚未发起对比", tone: "neutral" as const };
  if (value.overall.verdict === "fail") return { text: "对比未通过", tone: "fail" as const };
  if (value.coverage.complete === false) {
    return { text: "链路不完整，无法判定通过", tone: "warn" as const };
  }
  if (value.overall.verdict === "pass") return { text: "对比通过", tone: "pass" as const };
  if (value.overall.verdict === "incomplete") return { text: "对比不完整", tone: "warn" as const };
  return { text: "对比结论不确定", tone: "warn" as const };
});

const coverageText = computed(() => {
  const coverage = props.report?.coverage;
  if (!coverage) return "尚未采集链路报告";
  if (coverage.complete === false) {
    return `链路不完整：期望 ${coverage.expected ?? "—"} 跳，实际采集 ${coverage.observed} 跳`;
  }
  if (coverage.complete === true) return `链路完整：实际采集 ${coverage.observed} 跳`;
  return `未声明期望跳数：实际采集 ${coverage.observed} 跳`;
});

/** 能取到证明记录本身就说明远程证明已完成，这与参考值比对结论是两件事。 */
const securityText = computed(() => {
  const value = props.report;
  if (!value || value.hops.length === 0) return "";
  const expected = value.coverage.expected;
  const covered =
    expected === undefined
      ? `覆盖 ${value.coverage.observed} 跳`
      : `覆盖 ${value.coverage.observed} / ${expected} 跳`;
  return `安全通道已建立：本次探测取得 ${value.hops.length} 条证明记录，${covered}`;
});

const layerCoverageText = computed(() =>
  overview.value.layerCoverage
    .filter((item) => item.covered > 0)
    .map((item) => `${item.label.replace("层", "")} ${item.covered}`)
    .join(" · "),
);

const verdictLabels: Record<TraceCheckVerdict, string> = {
  pass: "一致",
  claim_mismatch: "度量不一致",
  reference_mismatch: "参考值不一致",
  self_inconsistent: "自检不一致",
  missing_claim: "缺失核验项",
  missing_reference: "非授权项",
  unsupported: "不参与复核",
};

function verdictLabel(row: TraceCheckRow): string {
  return verdictLabels[row.verdict] ?? row.verdict;
}

function verdictTone(row: TraceCheckRow): GroupTone {
  if (row.verdict === "pass") return "pass";
  if (row.verdict === "missing_claim") return "warn";
  if (row.verdict === "unsupported") return "neutral";
  return "fail";
}

function isHostPlaceholder(layer: LayerGroups): boolean {
  return layer.layer === "host" && layer.groups.length === 0;
}

const collapsedHops = ref<ReadonlySet<number>>(new Set());

/** 前两跳按链路角色给固定标题，其余跳直接显示应用名。 */
const HOP_ROLE_TITLES = ["网关 TEE", "引擎 TEE"];

function hopTitle(hopIndex: number, appName: string): string {
  const role = HOP_ROLE_TITLES[hopIndex];
  return role === undefined ? appName : `${role}：${appName}`;
}

/** 三角箭头即折叠开关：默认展开，点击收起该跳的整块明细。 */
function isHopOpen(hopIndex: number): boolean {
  return !collapsedHops.value.has(hopIndex);
}

function toggleHop(hopIndex: number): void {
  const next = new Set(collapsedHops.value);
  if (next.has(hopIndex)) next.delete(hopIndex);
  else next.add(hopIndex);
  collapsedHops.value = next;
}

const expanded = ref<ReadonlySet<string>>(new Set());

function groupKey(hopIndex: number, layer: string, group: CheckGroup): string {
  return `${hopIndex}.${layer}.${group.id}`;
}

function isOpen(key: string): boolean {
  return expanded.value.has(key);
}

function toggle(key: string): void {
  const next = new Set(expanded.value);
  if (next.has(key)) next.delete(key);
  else next.add(key);
  expanded.value = next;
}

/** 组内全部条目都三值一致时才用合并列。 */
function groupMerged(group: CheckGroup): boolean {
  return group.rows.every((row) => rowValues(row).merged);
}

function hopSummary(counts: TraceReport["overall"]["counts"]): string {
  const parts = [`${counts.total} 项`];
  if (counts.passed > 0) parts.push(`${counts.passed} 一致`);
  const mismatched =
    counts.failed +
    counts.reference_mismatch +
    counts.self_inconsistent +
    (counts.missing_reference ?? 0);
  if (mismatched > 0) parts.push(`${mismatched} 不一致`);
  if (counts.missing_claim > 0) parts.push(`${counts.missing_claim} 缺失核验项`);
  if (counts.unsupported > 0) parts.push(`${counts.unsupported} 不参与复核`);
  return parts.join(" · ");
}
</script>

<template>
  <section class="result-tree" aria-label="对比结果">
    <div class="verdict-bar" :data-tone="headline.tone">
      <span class="verdict-symbol">
        <CheckCircleOutlined v-if="headline.tone === 'pass'" aria-hidden="true" />
        <ExclamationCircleOutlined v-else aria-hidden="true" />
      </span>
      <div class="verdict-text">
        <h2 data-test="headline">{{ headline.text }}</h2>
        <p v-if="securityText" data-test="security-channel">{{ securityText }}</p>
        <p data-test="coverage">{{ coverageText }}</p>
      </div>
      <dl class="verdict-meta">
        <div>
          <dt>对比时间</dt>
          <dd data-test="verdict-time">{{ comparisonTime || "—" }}</dd>
        </div>
        <div>
          <dt>参考值来源</dt>
          <dd data-test="verdict-source">{{ report ? report.references.mode : "—" }}</dd>
        </div>
        <div>
          <dt>触发方式</dt>
          <dd data-test="verdict-trigger">{{ trigger ? triggerLabels[trigger] : "—" }}</dd>
        </div>
        <div>
          <dt>探测标识</dt>
          <dd data-test="verdict-nonce">{{ probeNonce || "—" }}</dd>
        </div>
      </dl>
    </div>

    <dl class="overview" data-test="overview">
      <div class="overview-cell">
        <dt>采集跳数</dt>
        <dd data-test="overview-hops">
          {{ overview.hopText }}<small>{{ overview.hopNote }}</small>
        </dd>
      </div>
      <div class="overview-cell">
        <dt>层覆盖</dt>
        <dd data-test="overview-layers">
          {{ layerCoverageText || "—" }}<small>共 {{ hops.length }} 跳</small>
        </dd>
      </div>
      <div class="overview-cell">
        <dt>参考值文档</dt>
        <dd data-test="overview-references">
          {{ overview.referenceText }}<small>{{ overview.referenceNote }}</small>
        </dd>
      </div>
      <div class="overview-cell">
        <dt>核验项</dt>
        <dd data-test="overview-checks">
          {{ overview.checkTotal }} 项<small>{{ overview.checkParts.join(" · ") || "—" }}</small>
        </dd>
      </div>
    </dl>

    <p v-if="diagnostics.referenceFallback" class="overview-note" data-test="overview-fallback">
      该证明记录未记录使用的参考值文档，本次回退为全部已加载文档进行对比。
    </p>
    <p
      v-for="message in diagnostics.layersWithoutReference"
      :key="message"
      class="overview-note"
      data-test="overview-layer-gap"
    >
      本次证明含该层核验项，但没有对应参考值，未纳入对比：{{ message }}
    </p>

    <article v-for="(hop, hopIndex) in hops" :key="hop.attestationId" class="hop" data-test="hop">
      <header class="hop-head">
        <button
          type="button"
          class="hop-toggle"
          :aria-expanded="isHopOpen(hopIndex)"
          :title="isHopOpen(hopIndex) ? '折叠该跳' : '展开该跳'"
          data-test="hop-toggle"
          @click="toggleHop(hopIndex)"
        >
          <span class="caret" aria-hidden="true">▶</span>
        </button>
        <h3 :title="hopTitle(hopIndex, hop.appName)">{{ hopTitle(hopIndex, hop.appName) }}</h3>
        <!-- 表格外的标识一律完整展示，不截断；采集时间按本地时区展示。 -->
        <span class="hop-sub" data-test="hop-id"
          >{{ formatTraceTimestamp(hop.createdAt) }} · 记录 {{ hop.attestationId }}</span
        >
        <span class="hop-counts">{{ hopSummary(hop.counts) }}</span>
      </header>

      <section
        v-for="layer in isHopOpen(hopIndex) ? hop.layers : []"
        :key="`${hop.attestationId}.${layer.layer}`"
        class="layer"
        data-test="layer"
      >
        <div class="layer-head">
          <h4>{{ layer.label }}</h4>
          <span v-if="!isHostPlaceholder(layer)" class="layer-sum">{{ layer.summary }}</span>
        </div>

        <p v-if="isHostPlaceholder(layer)" class="layer-placeholder" data-test="host-placeholder">
          宿主白盒模式，未度量
        </p>

        <template v-else>
          <div class="group-grid group-head">
            <span>分组</span>
            <span>参考值</span>
            <span class="col-result">结果</span>
          </div>

          <div v-for="group in layer.groups" :key="group.id" class="group" data-test="group">
            <button
              type="button"
              class="group-row group-grid"
              :aria-expanded="isOpen(groupKey(hopIndex, layer.layer, group))"
              data-test="group-row"
              @click="toggle(groupKey(hopIndex, layer.layer, group))"
            >
              <span class="group-name" :title="group.label">
                <span class="caret" aria-hidden="true">▶</span>{{ group.label }}
              </span>
              <span class="group-ref" :title="group.corimIds.join(' · ')" data-test="group-ref">
                <span
                  v-for="id in group.corimIds"
                  :key="id"
                  class="group-ref-id"
                  data-test="group-ref-id"
                  >{{ id }}</span
                >
                <span v-if="group.corimIds.length === 0" class="group-ref-id">无</span>
              </span>
              <span class="group-result">
                <span class="pill" :data-tone="group.tone">{{ group.result }}</span>
                <small v-if="group.note" class="pill-note">{{ group.note }}</small>
              </span>
              <span
                v-if="!isOpen(groupKey(hopIndex, layer.layer, group))"
                class="group-members"
                :title="group.members"
                data-test="group-members"
              >
                成员（{{ group.rows.length }} 项）<template v-if="group.members !== ''"
                  >：{{ group.members }}</template
                >
              </span>
            </button>

            <div v-if="isOpen(groupKey(hopIndex, layer.layer, group))" class="items">
              <table class="items-table">
                <thead>
                  <tr v-if="groupMerged(group)">
                    <th>度量项</th>
                    <th>观测值 = 期望值</th>
                    <th class="col-result">结果</th>
                  </tr>
                  <tr v-else>
                    <th>度量项</th>
                    <th>观测值</th>
                    <th>集群期望值</th>
                    <th>本地期望值</th>
                    <th class="col-result">结果</th>
                  </tr>
                </thead>
                <tbody>
                  <tr v-for="row in group.rows" :key="row.id" data-test="item-row">
                    <td class="item-name" :title="row.name" data-test="item-name">
                      {{ row.name }}
                    </td>
                    <template v-if="groupMerged(group)">
                      <!-- 表格内的哈希允许省略，但指针指向时必须弹出完整取值。 -->
                      <td class="item-value" data-test="item-value">
                        <a-tooltip :title="rowValues(row).mergedText">
                          <span class="cell-value">{{ rowValues(row).mergedText }}</span>
                        </a-tooltip>
                      </td>
                    </template>
                    <template v-else>
                      <td class="item-value" data-test="item-value">
                        <a-tooltip :title="rowValues(row).observed">
                          <span class="cell-value">{{ rowValues(row).observed }}</span>
                        </a-tooltip>
                      </td>
                      <td class="item-value" data-test="item-value">
                        <a-tooltip :title="rowValues(row).cluster">
                          <span class="cell-value">{{ rowValues(row).cluster }}</span>
                        </a-tooltip>
                      </td>
                      <td class="item-value" data-test="item-value">
                        <a-tooltip :title="rowValues(row).local">
                          <span class="cell-value">
                            <template v-if="rowValues(row).diff">
                              <span>{{ rowValues(row).diff?.prefix }}</span>
                              <del>{{ rowValues(row).diff?.localTail }}</del>
                              <span>{{ rowValues(row).diff?.suffix }}</span>
                            </template>
                            <template v-else>{{ rowValues(row).local }}</template>
                          </span>
                        </a-tooltip>
                      </td>
                    </template>
                    <td class="col-result">
                      <span class="pill" :data-tone="verdictTone(row)">{{
                        verdictLabel(row)
                      }}</span>
                      <small
                        v-if="
                          row.note &&
                          row.verdict !== 'missing_claim' &&
                          row.verdict !== 'missing_reference'
                        "
                        class="row-note"
                        data-test="row-note"
                        >{{ row.note }}</small
                      >
                    </td>
                  </tr>
                </tbody>
              </table>
            </div>
          </div>
        </template>
      </section>
    </article>
  </section>
</template>

<style scoped>
.result-tree {
  --ink: #263c56;
  --muted: #667e9d;
  --muted-strong: #506d90;
  --border: #e6edf6;
  --mono: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
}

.verdict-bar {
  display: flex;
  align-items: center;
  gap: 13px;
  padding: 18px 0 15px;
  border-bottom: 1px solid var(--border);
}

.verdict-symbol {
  display: grid;
  place-items: center;
  width: 44px;
  height: 44px;
  flex-shrink: 0;
  border-radius: 12px;
  font-size: 21px;
}

.verdict-bar[data-tone="pass"] .verdict-symbol {
  background: #f6ffed;
  color: #237804;
}
.verdict-bar[data-tone="fail"] .verdict-symbol {
  background: #fff1f0;
  color: #a8071a;
}
.verdict-bar[data-tone="warn"] .verdict-symbol,
.verdict-bar[data-tone="neutral"] .verdict-symbol {
  background: #fffbe6;
  color: #ad6800;
}

.verdict-text h2 {
  margin: 0;
  font-size: 20px;
  font-weight: 600;
  line-height: 1.4;
}

.verdict-text p {
  margin: 4px 0 0;
  color: var(--muted);
  font-size: 13px;
}

.verdict-meta {
  display: flex;
  margin: 0 0 0 auto;
  gap: 18px;
  text-align: right;
  white-space: nowrap;
  color: var(--muted);
  font-size: 12px;
}

.verdict-meta dd {
  margin: 2px 0 0;
  color: var(--muted-strong);
  font-size: 13px;
  font-weight: 500;
}

.overview {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 1px;
  margin: 16px 0 4px;
  border: 1px solid #dce9f9;
  border-radius: 8px;
  background: #dce9f9;
  overflow: hidden;
}

.overview-cell {
  padding: 12px 14px;
  background: linear-gradient(125deg, #f6faff, #fff);
}

.overview-cell dt {
  margin: 0;
  color: var(--muted);
  font-size: 12px;
}

.overview-cell dd {
  margin: 5px 0 0;
  color: var(--ink);
  font-size: 14px;
  font-weight: 600;
}

.overview-cell dd small {
  display: block;
  margin-top: 3px;
  color: var(--muted);
  font-size: 12px;
  font-weight: 400;
}

.overview-note {
  margin: 8px 0 0;
  padding: 8px 12px;
  border: 1px solid #dce9f9;
  border-radius: 6px;
  background: #f7fbff;
  color: var(--muted-strong);
  font-size: 12px;
}

.hop {
  margin-top: 18px;
}

.hop-head {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
  padding-bottom: 8px;
  border-bottom: 1px solid var(--border);
}

/* 跳的折叠开关与分组一致：同一个三角箭头，展开时朝下。 */
.hop-toggle {
  display: grid;
  place-items: center;
  width: 16px;
  height: 22px;
  padding: 0;
  border: 0;
  background: transparent;
  cursor: pointer;
}

.hop-toggle:hover .caret {
  color: #1677ff;
}

.hop-toggle[aria-expanded="true"] .caret {
  transform: rotate(90deg);
}

.hop-head h3 {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
}

.hop-sub,
.hop-counts {
  color: var(--muted);
  font-size: 12px;
}

/* 表格外的标识完整展示：允许换行，不截断。 */
.hop-sub {
  overflow-wrap: anywhere;
}

.hop-counts {
  margin-left: auto;
}

.layer {
  margin-top: 14px;
  padding: 12px 14px;
  border: 1px solid #e8f0f9;
  border-radius: 8px;
  background: #fcfdff;
}

.layer-head {
  display: flex;
  align-items: baseline;
  gap: 8px;
  flex-wrap: wrap;
  margin-bottom: 9px;
}

.layer-head h4 {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
}

.layer-sum {
  margin-left: auto;
  color: var(--muted);
  font-size: 12px;
}

.layer-placeholder {
  margin: 0;
  padding: 10px;
  border: 1px dashed var(--border);
  border-radius: 6px;
  color: var(--muted-strong);
  font-size: 13px;
  text-align: center;
}

/* 参考值文档按分组显示在独立列里：每份一行，完整换行，不截断为省略号。 */
.group-ref {
  display: flex;
  flex-direction: column;
  gap: 2px;
  color: var(--muted);
  font-family: var(--mono);
  font-size: 12px;
  text-align: left;
  overflow-wrap: anywhere;
  white-space: normal;
}

.group-grid {
  display: grid;
  grid-template-columns: 26% minmax(0, 1fr) 168px;
  align-items: center;
  gap: 8px;
  padding: 9px 10px;
}

.group-head {
  border-block: 1px solid var(--border);
  background: #f7fafd;
  color: var(--muted);
  font-size: 12px;
}

.col-result {
  text-align: right;
}

.group {
  border-bottom: 1px solid #eef3f9;
}

.group:last-child {
  border-bottom: 0;
}

.group-row {
  width: 100%;
  border: 0;
  background: transparent;
  color: inherit;
  font: inherit;
  text-align: left;
  cursor: pointer;
}

.group-row:hover {
  background: #f9fcff;
}

.group-name {
  color: var(--ink);
  font-weight: 500;
}

.caret {
  display: inline-block;
  width: 12px;
  color: #9cb8d7;
  font-size: 12px;
  transition: transform 0.12s ease;
}

.group-row[aria-expanded="true"] .caret {
  transform: rotate(90deg);
}

/* 成员摘要独占一行：折叠时带成员列表，展开后只留项数。 */
.group-members {
  grid-column: 1 / -1;
  color: var(--muted-strong);
  font-family: var(--mono);
  font-size: 12px;
  text-align: left;
  overflow-wrap: anywhere;
  white-space: normal;
}

.group-result {
  text-align: right;
}

/* 明细表紧贴分组行，只保留与展开箭头对齐的缩进，把宽度让给内容列。 */
.items {
  padding: 0 0 12px 22px;
}

.items-table {
  width: 100%;
  border-collapse: collapse;
  border: 1px solid #e8f0f9;
  font-size: 13px;
  table-layout: auto;
}

.items-table th,
.items-table td {
  padding: 7px 10px;
  border-bottom: 1px solid #f0f4fa;
  text-align: left;
  vertical-align: top;
}

.items-table thead th {
  background: #f7fafd;
  color: var(--muted);
  font-size: 12px;
  font-weight: 500;
}

.items-table tbody tr:last-child td {
  border-bottom: 0;
}

.item-name {
  color: var(--muted-strong);
  font-family: var(--mono);
  font-size: 12px;
  overflow-wrap: anywhere;
  white-space: normal;
}

.item-value {
  color: #3f648f;
  font-family: var(--mono);
  font-size: 12px;
  overflow-wrap: anywhere;
  white-space: normal;
}

/* 表格内的长哈希在列宽不足时最多占两行并省略，悬停由 tooltip 弹出完整取值。 */
.cell-value {
  display: -webkit-box;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  overflow: hidden;
  overflow-wrap: anywhere;
  white-space: normal;
}

.item-value del {
  background: #ffe9e6;
  color: #a8071a;
  text-decoration: none;
}

.pill {
  display: inline-block;
  padding: 1px 8px;
  border-radius: 10px;
  font-size: 12px;
  white-space: nowrap;
}

.pill[data-tone="pass"] {
  background: #f6ffed;
  color: #237804;
}
.pill[data-tone="fail"] {
  background: #fff1f0;
  color: #a8071a;
}
.pill[data-tone="warn"] {
  background: #fffbe6;
  color: #ad6800;
}
.pill[data-tone="neutral"] {
  background: #f4f1ea;
  color: #75684f;
}

.pill-note,
.row-note {
  display: block;
  margin-top: 3px;
  color: var(--muted);
  font-size: 12px;
}

.row-note {
  color: #94a3b8;
  font-size: 11px;
  line-height: 1.4;
}

@media (max-width: 860px) {
  .overview {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .verdict-bar {
    flex-wrap: wrap;
  }
  .verdict-meta {
    margin-left: 0;
    width: 100%;
    justify-content: flex-start;
    text-align: left;
  }
  .group-grid {
    grid-template-columns: 30% minmax(0, 1fr) 120px;
  }
}
</style>
