<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import { Button as AButton, Modal as AModal } from "ant-design-vue";
import { ArrowRightOutlined, ClockCircleOutlined, ReloadOutlined } from "@ant-design/icons-vue";
import AttestationResultTree from "../components/AttestationResultTree.vue";
import RemoteReportExportAction from "../components/RemoteReportExportAction.vue";
import { hasServerAttestation } from "../ingressState";
import { useInferenceConfig } from "../composables/useInferenceConfig";
import { useAttestationReport } from "../composables/useAttestationReport";
import { useModelDiscovery } from "../composables/useModelDiscovery";
import { formatTraceTime } from "../traceTime";
import { useTraceRecheckConfig } from "../composables/useTraceRecheckConfig";
import { isTraceRecheckReady } from "../traceRecheckConfig";
import {
  getStatus,
  pickImportPath,
  pickRemoteAttestationReportPath,
  exportRemoteAttestationReport,
  proxyEndpoint,
  traceBegin,
  traceInspectBundle,
  traceHistoryClear,
  traceHistoryDelete,
  traceHistoryGet,
  traceHistoryLatest,
  traceHistoryList,
  traceHistoryRecheck,
  traceHistoryReplay,
  traceHistoryTotal,
  traceProbe,
  traceReport,
  type TraceBundleInfo,
  type TraceHistoryDetail,
  type TraceHistorySummary,
  type TraceLayer,
} from "../tauri";

const { apiKey, model } = useInferenceConfig();
const { traceRecheck, patchTraceRecheck } = useTraceRecheckConfig();
const { report, summary, nonce, setLatest, restoreLatest } = useAttestationReport();

type Panel = "schedule" | "baseline" | "import" | "snapshot";
const activeTab = ref<"latest" | "history">("latest");
const panel = ref<Panel>();
const snapshot = ref<unknown>();
const openedSnapshot = ref<unknown>();
const scheduleMode = ref<"interval" | "daily">("interval");
const scheduleInterval = ref("30");
const loading = ref(false);
const snapshotError = ref(false);

const running = ref(false);
const runError = ref<string>();
const bundleInfo = ref<TraceBundleInfo>();
const bundleError = ref<string>();
const importing = ref(false);

const layerLabels: Record<TraceLayer, string> = {
  platform: "平台层",
  host: "宿主层",
  application: "应用层",
  gpu: "GPU 层",
};

const snapshotText = computed(() => JSON.stringify(openedSnapshot.value, null, 2));
const panelTitle = computed(() => {
  if (panel.value === "schedule") return "对比设置";
  if (panel.value === "baseline") return "基线管理";
  if (panel.value === "import") return "导入新基线";
  return "TNG 证明快照";
});
const snapshotStatus = computed(() => {
  if (loading.value) return "正在读取 TNG 证明快照…";
  if (snapshotError.value) return "无法读取 TNG 证明快照";
  if (snapshot.value !== undefined) return "已获取 TNG 证明快照";
  return "尚未获取 TNG 证明快照";
});

const { modelDiscoveryState, refreshModels, retryModelDiscovery } = useModelDiscovery();

const traceReady = computed(() => isTraceRecheckReady(traceRecheck.value));
/** 探针由业务层发出，必须已有可用模型与业务凭据，否则请求会被反代判为无效身份。 */
const probeReady = computed(() => model.value.trim() !== "" && apiKey.value.trim() !== "");
const canCompare = computed(() => traceReady.value && probeReady.value);
/** 发现失败或空清单时给出重试入口，不必切到推理页。 */
const canRetryDiscovery = computed(
  () => modelDiscoveryState.value === "failed" || modelDiscoveryState.value === "loaded-empty",
);
const compareBlockedReason = computed(() => {
  if (!traceReady.value) return "请先在「设置」中启用全链路远程证明并填写服务地址";
  if (modelDiscoveryState.value === "loading") return "正在加载模型清单…";
  if (modelDiscoveryState.value === "failed") return "模型清单加载失败，请检查入口配置后重试";
  if (modelDiscoveryState.value === "loaded-empty") return "未检测到密态模型";
  if (model.value.trim() === "") return "请选择一个模型后再发起对比";
  if (apiKey.value.trim() === "") return "请先在「设置」的密态推理卡填写 API Key";
  return "";
});

/** 报告页自己完成模型发现：不再要求用户先访问密态推理调试页。 */
async function discoverModels() {
  await refreshModels({
    onError: () => {
      // 失败状态已由 modelDiscoveryState 呈现在页面内，这里不重复弹提示。
    },
  });
}

let discoveryTimer: number | undefined;
const corims = computed(() => report.value?.references.corims ?? bundleInfo.value?.corims ?? []);

const referenceSourceText = computed(() => {
  const references = report.value?.references;
  if (!references) return "尚未加载参考值";
  return `${references.mode} · ${references.source}`;
});

/**
 * 最新对比的时间：完成时间来自存档记录，报告生成时间来自报告本身。
 * 两者都按本地时区展示；没有结果时不产生任何时间文本。
 */
/** 最新对比摘要里的对比时间；没有存档记录时留空，由组件显示占位。 */
const latestComparisonTime = computed(() =>
  summary.value ? formatTraceTime(summary.value.finished_at_epoch_ms) : "",
);

const reportTimeText = computed(() => {
  if (!report.value) return "";
  const parts: string[] = [];
  const finishedAt = summary.value?.finished_at_epoch_ms;
  if (finishedAt !== undefined) parts.push(`完成时间 ${formatTraceTime(finishedAt)}`);
  const generatedAt = report.value.generated_at;
  if (generatedAt) {
    const parsed = Date.parse(generatedAt);
    if (!Number.isNaN(parsed)) parts.push(`报告生成时间 ${formatTraceTime(parsed)}`);
  }
  return parts.join(" · ");
});

function buildRequest(nonce: string) {
  const settings = traceRecheck.value;
  return {
    nonce,
    infravsUrl: settings.infravsUrl,
    infravsApiKey: settings.infravsApiKey,
    referenceMode: settings.referenceMode,
    bundlePath: settings.bundlePath,
    rvsUrl: settings.rvsUrl,
    rvsApiKey: settings.rvsApiKey,
    tenantId: settings.tenantId,
    expectedHops: settings.expectedHops,
    pollTimeoutSeconds: settings.pollTimeoutSeconds,
    pollIntervalMs: settings.pollIntervalMs,
    acceptAnyCert: settings.acceptAnyCert,
  };
}

/** 探针必须由业务层发出：带真实推理请求与业务凭据，链路才会被完整遍历。 */
async function runComparison() {
  if (running.value) return;
  if (!canCompare.value) {
    runError.value = compareBlockedReason.value;
    return;
  }
  running.value = true;
  runError.value = undefined;
  try {
    const started = await traceBegin();
    const port = (await proxyEndpoint())?.[0]?.port;
    if (port === undefined) throw new Error("网关对外端口未就绪，无法发送探测请求");
    await traceProbe({
      port,
      model: model.value,
      apiKey: apiKey.value,
      headerName: started.header_name,
      headerValue: started.header_value,
    });
    const nextReport = await traceReport(buildRequest(started.nonce));
    // 记录由后端在对比成功时写入；摘要只用于展示完成时间，读不到也不影响结果。
    let record: TraceHistorySummary | undefined;
    try {
      record = (await traceHistoryLatest()) ?? undefined;
    } catch {
      record = undefined;
    }
    setLatest({ report: nextReport, summary: record, nonce: started.nonce });
  } catch (error) {
    runError.value =
      typeof error === "string" ? error : error instanceof Error ? error.message : String(error);
  } finally {
    running.value = false;
  }
}

async function importBundle() {
  if (importing.value) return;
  importing.value = true;
  bundleError.value = undefined;
  try {
    const path = await pickImportPath();
    if (!path) return;
    const info = await traceInspectBundle(path);
    bundleInfo.value = info;
    patchTraceRecheck({ bundlePath: path });
  } catch (error) {
    bundleInfo.value = undefined;
    bundleError.value =
      typeof error === "string" ? error : error instanceof Error ? error.message : String(error);
  } finally {
    importing.value = false;
  }
}

async function exportReport() {
  if (!report.value) return;
  const path = await pickRemoteAttestationReportPath();
  if (!path) return;
  await exportRemoteAttestationReport(path, report.value);
}

/** 历史记录每页条数；与后端上限无关，只影响一次读取多少行。 */
const HISTORY_PAGE_SIZE = 20;
const historyRows = ref<TraceHistorySummary[]>([]);
const historyTotal = ref(0);
const historyOffset = ref(0);
const historyLoading = ref(false);
const historyError = ref<string>();
const historyNotice = ref<string>();
const historyDetail = ref<TraceHistoryDetail>();
const historyDetailOpen = ref(false);
const historyDetailError = ref<string>();
const historyDetailLoading = ref(false);
const pendingRemoval = ref<number | "all">();
const rechecking = ref(false);

const verdictLabels: Record<string, string> = {
  pass: "通过",
  fail: "不一致",
  incomplete: "不完整",
  inconclusive: "无法判定",
};
const triggerLabels: Record<string, string> = { manual: "手动", scheduled: "定期" };
const recheckKindLabels: Record<string, string> = {
  replay: "重放",
  current_baseline: "当前基线复核",
};

function errorText(error: unknown): string {
  return typeof error === "string" ? error : error instanceof Error ? error.message : String(error);
}

function selectTab(tab: "latest" | "history") {
  activeTab.value = tab;
  if (tab === "history") void loadHistory(0);
}

async function loadHistory(offset: number) {
  if (historyLoading.value) return;
  historyLoading.value = true;
  historyError.value = undefined;
  try {
    const [rows, total] = await Promise.all([
      traceHistoryList(offset, HISTORY_PAGE_SIZE),
      traceHistoryTotal(),
    ]);
    historyRows.value = Array.isArray(rows) ? rows : [];
    historyTotal.value = typeof total === "number" ? total : historyRows.value.length;
    historyOffset.value = offset;
  } catch (error) {
    // 读取失败必须显式报错，不能显示成「暂无对比记录」。
    historyError.value = errorText(error);
  } finally {
    historyLoading.value = false;
  }
}

async function openHistoryDetail(id: number) {
  historyDetailOpen.value = true;
  historyDetailLoading.value = true;
  historyDetailError.value = undefined;
  historyDetail.value = undefined;
  try {
    const detail = await traceHistoryGet(id);
    if (!detail) throw new Error(`证明记录不存在: ${id}`);
    historyDetail.value = detail;
  } catch (error) {
    historyDetailError.value = errorText(error);
  } finally {
    historyDetailLoading.value = false;
  }
}

function closeHistoryDetail() {
  historyDetailOpen.value = false;
  historyDetail.value = undefined;
  historyDetailError.value = undefined;
}

async function exportHistoryReport() {
  const detail = historyDetail.value;
  if (!detail) return;
  const path = await pickRemoteAttestationReportPath();
  if (!path) return;
  await exportRemoteAttestationReport(path, detail.report);
}

async function replayHistory() {
  const detail = historyDetail.value;
  if (!detail || rechecking.value) return;
  rechecking.value = true;
  historyDetailError.value = undefined;
  try {
    await traceHistoryReplay(detail.id);
    historyNotice.value = "已重放存档证据，新记录已加入历史";
    await loadHistory(0);
  } catch (error) {
    historyDetailError.value = errorText(error);
  } finally {
    rechecking.value = false;
  }
}

async function recheckHistory() {
  const detail = historyDetail.value;
  if (!detail || rechecking.value) return;
  rechecking.value = true;
  historyDetailError.value = undefined;
  try {
    await traceHistoryRecheck({
      id: detail.id,
      referenceMode: traceRecheck.value.referenceMode,
      bundlePath: traceRecheck.value.bundlePath,
      rvsUrl: traceRecheck.value.rvsUrl,
      rvsApiKey: traceRecheck.value.rvsApiKey,
      tenantId: traceRecheck.value.tenantId,
      acceptAnyCert: traceRecheck.value.acceptAnyCert,
    });
    historyNotice.value = "已用当前基线复核，新记录已加入历史";
    await loadHistory(0);
  } catch (error) {
    historyDetailError.value = errorText(error);
  } finally {
    rechecking.value = false;
  }
}

async function confirmRemoval() {
  const target = pendingRemoval.value;
  pendingRemoval.value = undefined;
  if (target === undefined) return;
  try {
    if (target === "all") await traceHistoryClear();
    else await traceHistoryDelete(target);
    if (target === "all" || historyDetail.value?.id === target) closeHistoryDetail();
    await loadHistory(0);
  } catch (error) {
    historyError.value = errorText(error);
  }
}

async function refreshSnapshot() {
  if (loading.value) return;
  loading.value = true;
  snapshotError.value = false;
  try {
    const status = await getStatus();
    snapshot.value = hasServerAttestation(status.ingress_keys) ? status.ingress_keys : undefined;
    snapshotError.value = snapshot.value === undefined && Boolean(status.ingress_keys_error);
  } catch {
    snapshot.value = undefined;
    snapshotError.value = true;
  } finally {
    loading.value = false;
  }
}

function viewSnapshot() {
  openedSnapshot.value = snapshot.value;
  panel.value = "snapshot";
}

function closePanel() {
  panel.value = undefined;
  openedSnapshot.value = undefined;
  scheduleMode.value = "interval";
  scheduleInterval.value = "30";
}

onMounted(() => {
  // 进入本页即完成模型发现，与推理页共用同一份清单与选中模型。
  void discoverModels();
  // 空清单或失败时按与推理页相同的节流继续重试；页面卸载即停。
  discoveryTimer = window.setInterval(retryModelDiscovery, 2_000);
  // 有存档时恢复最新一条；内存里已有结果则保持不动（切页不丢）。
  void restoreLatest();
  void refreshSnapshot();
});

onBeforeUnmount(() => {
  if (discoveryTimer !== undefined) window.clearInterval(discoveryTimer);
});
</script>

<template>
  <div class="report-view">
    <header class="page-heading">
      <div>
        <h1>远程证明报告</h1>
        <p>查看远程证明结果、基线与历史记录。</p>
      </div>
      <a-tooltip :title="compareBlockedReason">
        <a-button
          type="primary"
          :disabled="!canCompare || running"
          :loading="running"
          data-test="compare-now"
          @click="runComparison"
        >
          <template #icon><ReloadOutlined aria-hidden="true" /></template>
          立即对比
        </a-button>
      </a-tooltip>
    </header>

    <p v-if="compareBlockedReason" class="compare-hint" data-test="compare-hint">
      {{ compareBlockedReason }}
      <button
        v-if="canRetryDiscovery"
        type="button"
        class="report-link"
        data-test="retry-discovery"
        @click="discoverModels"
      >
        重新加载模型
      </button>
    </p>

    <section class="report-workspace" aria-label="远程证明报告工作区">
      <section class="settings-row" aria-label="执行设置">
        <span class="schedule-status"
          ><ClockCircleOutlined aria-hidden="true" /> 定期对比未开启</span
        >
        <span>执行频率 —</span>
        <span>下次执行 —</span>
        <span class="schedule-divider" aria-hidden="true"></span>
        <span>目标环境 —</span>
        <div class="report-actions">
          <button class="report-link" type="button" @click="panel = 'schedule'">对比设置</button>
          <button class="report-link" type="button" @click="panel = 'baseline'">基线管理</button>
        </div>
      </section>

      <section class="baseline-card" aria-labelledby="active-baseline-title">
        <div class="baseline-heading">
          <h2 id="active-baseline-title">当前启用基线</h2>
          <span data-test="baseline-source">{{ referenceSourceText }}</span>
        </div>
        <table v-if="corims.length > 0" class="report-table" aria-label="参考值文档">
          <thead>
            <tr>
              <th scope="col">参考值文档</th>
              <th scope="col">层</th>
              <th scope="col">条目数</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="corim in corims" :key="corim.corim_id" data-test="baseline-corim">
              <td>{{ corim.corim_id }}</td>
              <td>{{ layerLabels[corim.layer as TraceLayer] ?? corim.layer }}</td>
              <td>{{ corim.entries }}</td>
            </tr>
          </tbody>
        </table>
        <p v-else class="result-note" data-test="baseline-empty">尚未加载参考值文档。</p>
        <p v-if="bundleError" class="run-error" data-test="bundle-error">{{ bundleError }}</p>
      </section>

      <div class="report-tabs" role="group" aria-label="对比记录">
        <button type="button" :aria-pressed="activeTab === 'latest'" @click="selectTab('latest')">
          最新对比
        </button>
        <button
          type="button"
          data-test="report-history"
          :aria-pressed="activeTab === 'history'"
          @click="selectTab('history')"
        >
          历史记录
        </button>
      </div>

      <section v-if="activeTab === 'latest'" aria-label="最新对比">
        <p v-if="!traceReady" class="result-note" data-test="trace-disabled">
          尚未启用全链路远程证明对比。请在「设置」中启用后再发起对比。
        </p>
        <div v-if="runError" class="run-error" data-test="run-error">
          <span>{{ runError }}</span>
          <a-button size="small" data-test="retry-run" @click="runComparison">重试</a-button>
        </div>

        <attestation-result-tree
          :report="report"
          :probe-nonce="nonce"
          :comparison-time="latestComparisonTime"
        />

        <div class="report-sources">
          <div class="report-source">
            <h3>本次使用基线</h3>
            <p data-test="reference-source">{{ referenceSourceText }}</p>
            <small>{{
              report ? `${report.references.corims.length} 个参考值文档` : "当次基线 —"
            }}</small>
          </div>
          <ArrowRightOutlined class="source-arrow" aria-hidden="true" />
          <div class="report-source report-source-ear">
            <div class="report-source-heading">
              <h3>远程证明报告</h3>
              <button
                type="button"
                class="report-link"
                :disabled="!report"
                data-test="export-report"
                @click="exportReport"
              >
                导出对比报告
              </button>
            </div>
            <p>{{ report ? `共 ${report.hops.length} 条证明记录` : "尚无对比报告" }}</p>
            <small v-if="reportTimeText" data-test="report-time">{{ reportTimeText }}</small>
          </div>
          <div class="snapshot-row">
            <div>
              <h3>本机 TNG 证明快照</h3>
              <p role="status">{{ snapshotStatus }}</p>
            </div>
            <div class="report-actions">
              <a-button :loading="loading" @click="refreshSnapshot">刷新快照</a-button>
              <a-button
                :disabled="snapshot === undefined"
                data-test="view-snapshot"
                @click="viewSnapshot"
                >查看快照</a-button
              >
            </div>
          </div>
        </div>
      </section>

      <section v-else class="report-history" aria-label="历史记录">
        <div class="history-heading">
          <h2>对比记录</h2>
          <div class="history-actions">
            <a-button
              size="small"
              :loading="historyLoading"
              data-test="history-refresh"
              @click="loadHistory(historyOffset)"
              >刷新</a-button
            >
            <a-button
              size="small"
              danger
              :disabled="historyTotal === 0"
              data-test="history-clear"
              @click="pendingRemoval = 'all'"
              >清空历史</a-button
            >
          </div>
        </div>
        <p v-if="historyNotice" class="result-note" data-test="history-notice">
          {{ historyNotice }}
        </p>
        <p v-if="historyError" class="run-error" data-test="history-error">{{ historyError }}</p>
        <table class="report-table" aria-label="历史记录">
          <thead>
            <tr>
              <th scope="col">对比时间</th>
              <th scope="col">核验模式</th>
              <th scope="col">触发方式</th>
              <th scope="col">基线版本</th>
              <th scope="col">结果</th>
              <th scope="col">操作</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="row in historyRows" :key="row.id" data-test="history-row">
              <td>{{ formatTraceTime(row.finished_at_epoch_ms) }}</td>
              <td>{{ row.reference_mode }}</td>
              <td>{{ triggerLabels[row.trigger] ?? row.trigger }}</td>
              <td>{{ row.reference_source }}</td>
              <td>
                {{ verdictLabels[row.verdict] ?? row.verdict }}
                <small v-if="row.recheck_kind" data-test="history-recheck-kind">
                  （{{ recheckKindLabels[row.recheck_kind] }} #{{ row.derived_from }}）
                </small>
              </td>
              <td class="history-ops">
                <button
                  type="button"
                  class="report-link"
                  data-test="history-open"
                  @click="openHistoryDetail(row.id)"
                >
                  查看
                </button>
                <button
                  type="button"
                  class="report-link"
                  data-test="history-delete"
                  @click="pendingRemoval = row.id"
                >
                  删除
                </button>
              </td>
            </tr>
            <tr v-if="historyRows.length === 0 && !historyError">
              <td colspan="6" class="history-empty">
                {{ historyLoading ? "正在读取对比记录…" : "暂无对比记录" }}
              </td>
            </tr>
          </tbody>
        </table>
        <div v-if="historyTotal > HISTORY_PAGE_SIZE" class="history-pager">
          <a-button
            size="small"
            :disabled="historyOffset === 0"
            data-test="history-prev"
            @click="loadHistory(Math.max(0, historyOffset - HISTORY_PAGE_SIZE))"
            >上一页</a-button
          >
          <span>
            {{ historyOffset + 1 }}–{{
              Math.min(historyOffset + HISTORY_PAGE_SIZE, historyTotal)
            }}
            / {{ historyTotal }}
          </span>
          <a-button
            size="small"
            :disabled="historyOffset + HISTORY_PAGE_SIZE >= historyTotal"
            data-test="history-next"
            @click="loadHistory(historyOffset + HISTORY_PAGE_SIZE)"
            >下一页</a-button
          >
        </div>
      </section>
    </section>

    <a-modal
      :open="panel !== undefined"
      :title="panelTitle"
      :get-container="false"
      :width="panel === 'snapshot' ? 940 : 570"
      wrap-class-name="report-modal"
      @cancel="closePanel"
    >
      <template v-if="panel === 'snapshot'">
        <p class="panel-note">本机 TNG 缓存的原始 JSON。</p>
        <pre class="snapshot-text" data-test="snapshot-text" tabindex="0">{{ snapshotText }}</pre>
      </template>
      <template v-else-if="panel === 'schedule'">
        <label class="form-check"><input type="checkbox" disabled /> 启用定期对比</label>
        <label class="form-field">
          执行方式
          <select v-model="scheduleMode">
            <option value="interval">按时间间隔</option>
            <option value="daily">每天固定时间一次</option>
          </select>
        </label>
        <template v-if="scheduleMode === 'interval'">
          <label class="form-field">
            对比频率
            <select v-model="scheduleInterval">
              <option value="15">每 15 分钟</option>
              <option value="30">每 30 分钟</option>
              <option value="60">每 1 小时</option>
              <option value="custom">自定义</option>
            </select>
          </label>
          <label v-if="scheduleInterval === 'custom'" class="form-field">
            间隔（分钟）
            <input type="number" min="1" disabled />
          </label>
        </template>
        <label v-else class="form-field">
          每天执行时间
          <input type="time" disabled />
        </label>
        <dl class="schedule-context">
          <div>
            <dt>核验模式</dt>
            <dd>—</dd>
          </div>
          <div>
            <dt>启用基线</dt>
            <dd>尚未启用基线</dd>
          </div>
        </dl>
        <p class="panel-note">定期对比待接入。</p>
      </template>
      <template v-else-if="panel === 'baseline'">
        <div class="baseline-management">
          <h3>当前启用基线</h3>
          <p data-test="baseline-mode">{{ referenceSourceText }}</p>
        </div>
        <table v-if="corims.length > 0" class="report-table" aria-label="参考值文档">
          <thead>
            <tr>
              <th scope="col">参考值文档</th>
              <th scope="col">层</th>
              <th scope="col">条目数</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="corim in corims" :key="corim.corim_id" data-test="baseline-corim">
              <td>{{ corim.corim_id }}</td>
              <td>{{ layerLabels[corim.layer as TraceLayer] ?? corim.layer }}</td>
              <td>{{ corim.entries }}</td>
            </tr>
          </tbody>
        </table>
        <p v-else class="history-empty" data-test="baseline-empty">尚未加载参考值文档</p>
        <p v-if="bundleError" class="run-error" data-test="bundle-error">{{ bundleError }}</p>
        <a-button data-test="open-import" @click="panel = 'import'">导入新基线</a-button>
      </template>
      <template v-else-if="panel === 'import'">
        <p class="panel-note">
          选择一个 CoRIM 参考值容器，导入后会列出其中实际包含的文档、层与条目数。
        </p>
        <a-button :loading="importing" data-test="bundle-import" @click="importBundle"
          >选择参考值容器</a-button
        >
        <p v-if="traceRecheck.bundlePath" class="panel-note" data-test="bundle-path">
          当前容器：{{ traceRecheck.bundlePath }}
        </p>
        <p v-if="bundleError" class="run-error" data-test="bundle-error">{{ bundleError }}</p>
        <p v-if="bundleInfo" class="panel-note" data-test="import-success">
          导入成功：{{ bundleInfo.corims.length }} 个参考值文档
        </p>
      </template>
      <template #footer>
        <div class="panel-footer">
          <template v-if="panel === 'snapshot'">
            <remote-report-export-action :report="openedSnapshot" label="导出快照" />
            <a-button @click="closePanel">关闭</a-button>
          </template>
          <template v-else-if="panel === 'schedule'">
            <a-button @click="closePanel">取消</a-button>
            <a-button disabled type="primary">保存设置</a-button>
          </template>
          <template v-else-if="panel === 'baseline'">
            <a-button @click="closePanel">关闭</a-button>
            <a-button type="primary" @click="panel = 'import'">导入新基线</a-button>
          </template>
          <template v-else-if="panel === 'import'">
            <a-button @click="panel = 'baseline'">返回</a-button>
            <a-button type="primary" :loading="importing" @click="importBundle"
              >选择参考值容器</a-button
            >
          </template>
        </div>
      </template>
    </a-modal>

    <a-modal
      :open="historyDetailOpen"
      title="对比记录详情"
      :get-container="false"
      :width="940"
      :footer="null"
      wrap-class-name="report-modal"
      @cancel="closeHistoryDetail"
    >
      <p v-if="historyDetailLoading" class="panel-note">正在读取对比记录…</p>
      <p v-else-if="historyDetailError" class="run-error" data-test="history-detail-error">
        {{ historyDetailError }}
      </p>
      <template v-else-if="historyDetail">
        <dl class="history-detail-meta">
          <div>
            <dt>开始时间</dt>
            <dd data-test="detail-started">
              {{ formatTraceTime(historyDetail.started_at_epoch_ms) }}
            </dd>
          </div>
          <div>
            <dt>完成时间</dt>
            <dd data-test="detail-finished">
              {{ formatTraceTime(historyDetail.finished_at_epoch_ms) }}
            </dd>
          </div>
          <div>
            <dt>核验模式</dt>
            <dd>{{ historyDetail.reference_mode }}</dd>
          </div>
          <div>
            <dt>基线版本</dt>
            <dd>{{ historyDetail.reference_source }}</dd>
          </div>
          <div v-if="historyDetail.recheck_kind">
            <dt>复核方式</dt>
            <dd>
              {{ recheckKindLabels[historyDetail.recheck_kind] }}（原记录 #{{
                historyDetail.derived_from
              }}）
            </dd>
          </div>
        </dl>
        <div class="history-detail-actions">
          <a-button size="small" data-test="detail-export" @click="exportHistoryReport"
            >导出报告</a-button
          >
          <a-button
            size="small"
            :loading="rechecking"
            :disabled="!historyDetail.replayable"
            data-test="detail-replay"
            @click="replayHistory"
            >重放</a-button
          >
          <a-button
            size="small"
            :loading="rechecking"
            data-test="detail-recheck"
            @click="recheckHistory"
            >用当前基线复核</a-button
          >
        </div>
        <p v-if="!historyDetail.replayable" class="result-note" data-test="detail-not-replayable">
          该记录未留存参考值原文，无法重放；仍可用当前基线复核。
        </p>
        <attestation-result-tree
          :report="historyDetail.report"
          :probe-nonce="historyDetail.nonce"
          :comparison-time="formatTraceTime(historyDetail.finished_at_epoch_ms)"
        />
      </template>
    </a-modal>

    <a-modal
      :open="pendingRemoval !== undefined"
      :title="pendingRemoval === 'all' ? '清空历史记录' : '删除对比记录'"
      :get-container="false"
      :width="420"
      ok-text="确认"
      cancel-text="取消"
      wrap-class-name="report-modal"
      @ok="confirmRemoval"
      @cancel="pendingRemoval = undefined"
    >
      <p data-test="history-confirm-text">
        {{
          pendingRemoval === "all"
            ? "将删除全部对比记录与不再被引用的参考值原文，且无法恢复。"
            : "该记录与其独有的参考值原文将被删除，且无法恢复。"
        }}
      </p>
    </a-modal>
  </div>
</template>

<style scoped>
.report-view {
  --report-ink: #263c56;
  --report-muted: #667e9d;
  --report-border: #e6edf6;
  --report-blue: #1677ff;
  min-width: 0;
  padding: 12px 14px 14px;
  border: 1px solid #dae6f3;
  border-radius: 13px;
  background: #f5f8fc;
  color: var(--report-ink);
  font:
    13px/1.55 -apple-system,
    BlinkMacSystemFont,
    "Segoe UI",
    "PingFang SC",
    "Microsoft YaHei",
    sans-serif;
}

.page-heading,
.baseline-heading,
.snapshot-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px 15px;
  flex-wrap: wrap;
}

.page-heading {
  margin-bottom: 14px;
}

.page-heading h1 {
  margin: 0;
  font-size: 23px;
  font-weight: 600;
  letter-spacing: 0.5px;
  color: #1e334d;
}

.page-heading p {
  margin: 4px 0 0;
  color: var(--report-muted);
  font-size: 12px;
}

.compare-hint {
  margin: -6px 0 12px;
  padding: 8px 12px;
  border: 1px solid #f3d9a4;
  border-radius: 8px;
  background: #fdf6e7;
  color: #8a5a00;
  font-size: 12px;
}

.report-workspace {
  min-width: 0;
  padding: 0 18px 16px;
  border: 1px solid var(--report-border);
  border-radius: 10px;
  background: #fff;
}

.settings-row {
  display: flex;
  align-items: center;
  gap: 9px;
  flex-wrap: wrap;
  padding: 12px 0;
  border-bottom: 1px solid var(--report-border);
  color: var(--report-muted);
  font-size: 11px;
}

.schedule-status {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: #786b54;
}

.schedule-divider {
  width: 1px;
  height: 12px;
  margin: 0 3px;
  background: #dfe7f2;
}

.report-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.settings-row .report-actions {
  gap: 13px;
  margin-left: auto;
}

.report-link {
  padding: 2px 0;
  border: 0;
  border-radius: 0;
  background: transparent;
  color: var(--report-blue);
  font: inherit;
  cursor: pointer;
}

.report-link:hover:enabled {
  text-decoration: underline;
}

.report-link:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

.baseline-card {
  margin-top: 15px;
  padding: 15px 16px;
  border: 1px solid #dce7f4;
  border-radius: 8px;
  background: #f8fbff;
}

.baseline-heading {
  margin-bottom: 13px;
  color: var(--report-muted);
  font-size: 11px;
}

.baseline-heading h2 {
  margin: 0;
  color: #3c5d80;
  font-size: 13px;
  font-weight: 600;
}

.baseline-fields {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 16px;
  margin: 0;
}

.baseline-fields dt,
.report-source small,
.snapshot-row p {
  color: var(--report-muted);
  font-size: 11px;
}

.baseline-fields dd {
  margin: 3px 0 0;
  color: #335777;
  font-size: 12px;
  font-weight: 500;
  line-height: 1.6;
}

.report-tabs {
  display: flex;
  gap: 18px;
  flex-wrap: wrap;
  margin-top: 15px;
  border-bottom: 1px solid var(--report-border);
}

.report-tabs button {
  padding: 8px 0 10px;
  border: 0;
  border-bottom: 2px solid transparent;
  background: transparent;
  color: var(--report-muted);
  font-weight: 500;
  cursor: pointer;
}

.report-tabs button[aria-pressed="true"] {
  border-bottom-color: var(--report-blue);
  color: var(--report-blue);
}

.result-note {
  margin: 0 0 12px;
  padding: 9px 11px;
  border: 1px solid #f1e3c7;
  border-radius: 6px;
  background: #fff8ea;
  color: #845d29;
  font-size: 11px;
}

.report-sources {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 30px minmax(0, 1fr);
  /* 与概览卡片到下一块内容的间距保持一致。 */
  margin-top: 18px;
  margin-bottom: 17px;
  padding: 12px 14px;
  border: 1px solid #dce9f9;
  border-radius: 8px;
  background: linear-gradient(125deg, #f6faff, #fff);
}

.report-source-heading {
  display: flex;
  align-items: baseline;
  gap: 6px;
  flex-wrap: wrap;
  font-size: 11px;
}

.report-source h3,
.baseline-management h3 {
  margin: 0;
  color: #567ca7;
  font-size: 11px;
  font-weight: 400;
}

.report-source p,
.baseline-management p {
  margin: 5px 0;
  color: #3f648f;
  font-weight: 500;
}

.source-arrow {
  place-self: center;
  color: #9cb8d7;
}

.snapshot-row {
  grid-column: 1 / -1;
  margin-top: 12px;
  padding-top: 10px;
  border-top: 1px solid var(--report-border);
}

.snapshot-row h3 {
  margin: 0;
  color: #3f648f;
  font-size: 12px;
  font-weight: 500;
}

.snapshot-row p {
  margin: 3px 0 0;
}

.neutral-status {
  display: inline-block;
  padding: 1px 6px;
  border-radius: 4px;
  background: #f4f1ea;
  color: #75684f;
  font-size: 10px;
  line-height: 17px;
}

.report-history {
  padding-top: 16px;
}

.report-history h2 {
  margin: 0 0 9px;
  font-size: 12px;
  font-weight: 500;
}

.history-heading {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.history-actions {
  display: flex;
  gap: 8px;
}

.history-ops {
  display: flex;
  gap: 10px;
  white-space: nowrap;
}

.history-pager {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 10px;
  margin-top: 10px;
  color: var(--report-muted);
  font-size: 12px;
}

.history-detail-meta {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
  gap: 10px 18px;
  margin: 0 0 12px;
}

.history-detail-meta dt {
  color: var(--report-muted);
  font-size: 11px;
}

.history-detail-meta dd {
  margin: 2px 0 0;
  font-size: 12px;
  overflow-wrap: anywhere;
}

.history-detail-actions {
  display: flex;
  gap: 8px;
  margin-bottom: 10px;
}

.report-table {
  width: 100%;
  border-collapse: collapse;
  table-layout: fixed;
  font-size: 12px;
}

.report-table th,
.report-table td {
  padding: 12px 11px;
  border-bottom: 1px solid #edf1f7;
  text-align: left;
  overflow-wrap: anywhere;
}

.report-table thead th {
  padding: 10px 11px;
  border-block: 1px solid var(--report-border);
  background: #f6f8fc;
  color: var(--report-muted);
  font-size: 11px;
  font-weight: 500;
}

.report-table tbody th {
  color: #506d90;
  font-weight: 500;
}

.report-table td {
  color: var(--report-muted);
}

.report-table .history-empty {
  padding: 35px 15px;
  text-align: center;
}

.report-view :deep(.ant-btn),
.import-tabs button {
  padding: 6px 11px;
  height: auto;
  border: 1px solid #d7e3f1;
  border-radius: 6px;
  color: #526d8e;
  background: #fff;
  font: inherit;
  line-height: 20px;
  box-shadow: none;
}

.snapshot-row :deep(.ant-btn) {
  padding: 3px 9px;
  font-size: 11px;
}

.report-view :deep(.ant-btn:not(.ant-btn-primary):enabled:hover) {
  border-color: #91bbf5;
  background: #f7fbff;
  color: var(--report-blue);
}

.report-view :deep(.ant-btn-primary) {
  border-color: var(--report-blue);
  background: var(--report-blue);
  color: #fff;
  box-shadow: 0 3px 7px #1677ff18;
}

.report-view :deep(.ant-btn-primary:enabled:hover) {
  border-color: #4096ff;
  background: #4096ff;
  color: #fff;
}

.report-view :deep(.ant-btn:disabled) {
  opacity: 0.4;
}

.report-view :deep(.ant-modal-mask) {
  background: #29435b42;
  backdrop-filter: blur(2px);
}

.report-view :deep(.report-modal .ant-modal) {
  top: 35px;
}

.report-view :deep(.report-modal .ant-modal-content) {
  padding: 0;
  border: 1px solid #dce7f4;
  border-radius: 11px;
  box-shadow: 0 20px 70px #27476632;
  overflow: hidden;
  color: var(--report-ink);
  font: inherit;
}

.report-view :deep(.report-modal .ant-modal-header) {
  margin: 0;
  padding: 16px 58px 16px 21px;
  border-bottom: 1px solid var(--report-border);
}

.report-view :deep(.report-modal .ant-modal-title) {
  color: var(--report-ink);
  font-size: 17px;
  font-weight: 600;
  line-height: 29px;
}

.report-view :deep(.report-modal .ant-modal-close) {
  top: 16px;
  inset-inline-end: 21px;
  width: 29px;
  height: 29px;
  border: 1px solid #d7e3f1;
  border-radius: 6px;
  color: #526d8e;
}

.report-view :deep(.report-modal .ant-modal-body) {
  padding: 18px 21px;
}

.report-view :deep(.report-modal .ant-modal-footer) {
  margin: 0;
  padding: 13px 21px;
  border-top: 1px solid var(--report-border);
  background: #fcfdff;
}

.panel-footer {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  flex-wrap: wrap;
}

.report-view :deep(.report-modal .ant-modal-footer .ant-btn + .ant-btn) {
  margin-inline-start: 0;
}

.panel-note {
  margin: 14px 0 0;
  padding: 10px 12px;
  border-radius: 6px;
  background: #f5f9ff;
  color: var(--report-muted);
  font-size: 11px;
}

.panel-note:first-child {
  margin: 0 0 12px;
}

.snapshot-text {
  min-height: 180px;
  max-height: min(56vh, 520px);
  margin: 0;
  padding: 14px;
  overflow: auto;
  white-space: pre;
  border: 1px solid #d6e2f0;
  border-radius: 6px;
  background: #f8fbff;
  color: #334f6e;
  font:
    12px/1.65 ui-monospace,
    SFMono-Regular,
    Consolas,
    monospace;
}

.snapshot-text:focus-visible {
  outline: 2px solid #a7cbff;
  outline-offset: 1px;
}

.form-check,
.form-field {
  display: flex;
  gap: 6px;
  margin-bottom: 17px;
  color: #4b6687;
  font-size: 12px;
  font-weight: 500;
}

.form-check {
  align-items: center;
}

.form-field {
  flex-direction: column;
}

.form-field select,
.form-field input {
  min-width: 0;
  min-height: 34px;
  padding: 4px 8px;
  border: 1px solid #d7e3f1;
  border-radius: 5px;
  background: #fff;
  color: #4b6687;
  font: inherit;
}

.form-field input:disabled {
  background: #f6f9fd;
}

.schedule-context {
  margin: 0;
  font-size: 12px;
}

.schedule-context div {
  display: grid;
  grid-template-columns: 110px minmax(0, 1fr);
  gap: 12px;
  padding: 9px 0;
  border-bottom: 1px solid #edf2f8;
}

.schedule-context dt {
  color: var(--report-muted);
}

.schedule-context dd {
  margin: 0;
}

.baseline-management {
  margin-bottom: 16px;
}

.import-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
  margin-bottom: 10px;
  padding: 0 0 10px;
  border-bottom: 1px solid #e0eaf6;
}

.import-tabs button {
  border-color: transparent;
  background: transparent;
  cursor: pointer;
}

.import-tabs button[aria-pressed="true"] {
  border-color: #cfe2ff;
  background: #edf5ff;
  color: var(--report-blue);
}

@media (max-width: 900px) {
  .baseline-fields {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

@media (max-width: 650px) {
  .report-view {
    padding: 9px;
  }
  .report-workspace {
    padding: 0 11px 13px;
  }
  .result-summary {
    flex-wrap: wrap;
  }
  .result-meta {
    display: flex;
    width: 100%;
    margin-left: 0;
    gap: 9px;
    flex-wrap: wrap;
  }
}

@media (max-width: 540px) {
  .report-sources {
    grid-template-columns: minmax(0, 1fr);
  }
  .source-arrow {
    display: none;
  }
  .report-source-ear {
    margin-top: 8px;
    padding-top: 9px;
    border-top: 1px solid var(--report-border);
  }
}

.run-error {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin: 12px 0;
  padding: 10px 12px;
  border: 1px solid #ffccc7;
  border-radius: 8px;
  background: #fff2f0;
  color: #a8071a;
  font-size: 13px;
}
</style>
