<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { Button as AButton, Modal as AModal } from "ant-design-vue";
import { ApiOutlined, ArrowRightOutlined, ReloadOutlined } from "@ant-design/icons-vue";
import AttestationResultTree from "../components/AttestationResultTree.vue";
import RemoteReportExportAction from "../components/RemoteReportExportAction.vue";
import ServiceAddressInput from "../components/ServiceAddressInput.vue";
import { OPTIONAL_PORT_PLACEHOLDER } from "../formspec";
import { hasServerAttestation } from "../ingressState";
import { useInferenceConfig } from "../composables/useInferenceConfig";
import { useAttestationReport } from "../composables/useAttestationReport";
import { useAttestationComparison } from "../composables/useAttestationComparison";
import { useModelDiscovery } from "../composables/useModelDiscovery";
import { formatTraceTime } from "../traceTime";
import { useTraceRecheckConfig } from "../composables/useTraceRecheckConfig";
import { useAttestationSchedule } from "../composables/useAttestationSchedule";
import { useTngConfig } from "../composables/useTngConfig";
import {
  DEFAULT_TENANT_ID,
  traceRecheckBlockedReason,
  type TraceReferenceMode,
} from "../traceRecheckConfig";
import {
  MAX_INTERVAL_MINUTES,
  MIN_INTERVAL_MINUTES,
  type AttestationScheduleSettings,
} from "../attestationSchedule";
import { flushSettingsCacheOnly } from "../settingsFlush";
import {
  getStatus,
  pickRemoteAttestationReportPath,
  pickTraceBundlePath,
  exportRemoteAttestationReport,
  traceInspectBundle,
  traceHistoryDelete,
  traceHistoryGet,
  traceHistoryList,
  traceHistoryRecheck,
  traceHistoryReplay,
  traceHistoryTotal,
  type TraceBundleInfo,
  type TraceHistoryDetail,
  type TraceHistorySummary,
  type TraceLayer,
  type TraceReport,
} from "../tauri";

const { apiKey, model, modelIds, selectModel } = useInferenceConfig();
const { traceRecheck, patchTraceRecheck } = useTraceRecheckConfig();
const { currentRvsUrl, currentRvsApiKey } = useTngConfig();
const { report, summary, nonce, rvsBaseline, clearRvsBaseline, setRvsBaseline, restoreLatest } =
  useAttestationReport();

const infravsUrlInvalid = ref(false);

type Panel = "schedule" | "snapshot";
const activeTab = ref<"latest" | "history">("latest");
const panel = ref<Panel>();
const snapshot = ref<unknown>();
const openedSnapshot = ref<unknown>();
const loading = ref(false);
const snapshotError = ref(false);

const { running, runError, progressStage, runComparison } = useAttestationComparison();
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
const snapshotStatus = computed(() => {
  if (loading.value) return "正在读取 TNG 证明快照…";
  if (snapshotError.value) return "无法读取 TNG 证明快照";
  if (snapshot.value !== undefined) return "已获取 TNG 证明快照";
  return "尚未获取 TNG 证明快照";
});

const { modelDiscoveryState, refreshModels, retryModelDiscovery } = useModelDiscovery();

/** 目标模型下拉与推理页共用同一份清单与选中模型；搜索只过滤选项，任意输入不会成为模型 ID。 */
const modelOptions = computed(() =>
  modelIds.value.map((modelId) => ({ value: modelId, label: modelId })),
);
const canSelectModel = computed(() => modelDiscoveryState.value === "loaded-nonempty");
const modelStateMessage = computed(() => {
  switch (modelDiscoveryState.value) {
    case "loading":
      return "正在获取模型列表…";
    case "loaded-empty":
      return "未检测到密态模型";
    case "failed":
      return "模型列表加载失败";
    default:
      return "";
  }
});

function filterModelOption(input: string, option: unknown): boolean {
  const label = (option as { label?: unknown } | undefined)?.label;
  return typeof label === "string" && label.toLowerCase().includes(input.toLowerCase());
}

const traceBlockedReason = computed(() => {
  if (infravsUrlInvalid.value) return "证明服务地址格式非法，请修正后再对比";
  return traceRecheckBlockedReason(traceRecheck.value, currentRvsUrl());
});
/** 探针由业务层发出，必须已有可用模型与业务凭据，否则请求会被反代判为无效身份。 */
const probeReady = computed(() => model.value.trim() !== "" && apiKey.value.trim() !== "");
const canCompare = computed(() => !traceBlockedReason.value && probeReady.value);
/** 发现失败或空清单时给出重试入口，不必切到推理页。 */
const canRetryDiscovery = computed(
  () => modelDiscoveryState.value === "failed" || modelDiscoveryState.value === "loaded-empty",
);
const compareBlockedReason = computed(() => {
  if (traceBlockedReason.value) return traceBlockedReason.value;
  if (modelDiscoveryState.value === "loading") return "正在加载模型清单…";
  if (modelDiscoveryState.value === "failed") return "模型清单加载失败，请检查入口配置后重试";
  if (modelDiscoveryState.value === "loaded-empty") return "未检测到密态模型";
  if (model.value.trim() === "") return "请选择一个模型后再发起对比";
  if (apiKey.value.trim() === "") return "请先在「设置」的密态推理卡填写 API Key";
  return "";
});

/** 对比进度横幅的四个阶段：蓝色表示进行中，绿色表示已完成。 */
const comparisonSteps = [
  { key: "sending", label: "发送追踪请求" },
  { key: "collectingEvidence", label: "采集证明记录" },
  { key: "loadingReferences", label: "加载参考值" },
  { key: "comparing", label: "度量对比" },
];

const progressStepIndex = computed(() => {
  if (progressStage.value === "idle") return -1;
  const index = comparisonSteps.findIndex((step) => step.key === progressStage.value);
  return index >= 0 ? index : 0;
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
const corims = computed(() => {
  if (traceRecheck.value.referenceMode === "rvs") {
    return rvsBaseline.value ?? [];
  }
  return bundleInfo.value?.corims ?? [];
});

/** 在线来源尚未拉取：不展示任何上一来源的清单，只给占位。 */
const baselinePending = computed(
  () => traceRecheck.value.referenceMode === "rvs" && rvsBaseline.value === undefined,
);

/** 文件真的不存在时给固定说法，其余解析失败原样报出。 */
function describeBundleError(error: unknown): string {
  const text = errorText(error);
  return /no such file|not found|os error 2|不存在/i.test(text) ? "参考值容器不存在" : text;
}

/**
 * 解析一次当前配置里的本地容器。
 *
 * 打开页面与切回本地来源时都会跑一次：文件还在就照常列出清单，只有读不到时才显示不存在。
 */
async function refreshBundleBaseline(): Promise<void> {
  if (traceRecheck.value.referenceMode !== "bundle") return;
  const path = traceRecheck.value.bundlePath.trim();
  bundleError.value = undefined;
  if (path === "") {
    bundleInfo.value = undefined;
    return;
  }
  try {
    bundleInfo.value = await traceInspectBundle(path);
  } catch (error) {
    bundleInfo.value = undefined;
    bundleError.value = describeBundleError(error);
  }
}

const referenceSourceText = computed(() => {
  // 先反映当前配置：导入本地容器后立即显示新来源，不必等下一次对比。
  const settings = traceRecheck.value;
  if (settings.referenceMode === "bundle" && settings.bundlePath.trim() !== "") {
    return `bundle · ${settings.bundlePath.trim()}`;
  }
  if (settings.referenceMode === "rvs" && currentRvsUrl().trim() !== "") {
    return `rvs · ${currentRvsUrl().trim()}`;
  }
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

/** 手动对比入口：先确认前置条件，再交给手动与定期共用的执行入口。 */
async function compareNow() {
  if (!canCompare.value) {
    runError.value = compareBlockedReason.value;
    return;
  }
  const outcome = await runComparison("manual");
  if (outcome.report) clearSkipReason();
}

async function importBundle() {
  if (importing.value) return;
  importing.value = true;
  bundleError.value = undefined;
  try {
    const path = await pickTraceBundlePath();
    if (!path) return;
    const info = await traceInspectBundle(path);
    const previousMode = traceRecheck.value.referenceMode;
    const previousPath = traceRecheck.value.bundlePath;
    const previousInfo = bundleInfo.value;
    // 导入本地容器即切换参考值来源；否则下一次对比仍会用上一次的 RVS 配置。
    patchTraceRecheck({ referenceMode: "bundle", bundlePath: path });
    try {
      await persistReportSettings();
    } catch (error) {
      patchTraceRecheck({ referenceMode: previousMode, bundlePath: previousPath });
      bundleInfo.value = previousInfo;
      bundleError.value = `保存设置失败: ${errorText(error)}`;
      return;
    }
    bundleInfo.value = info;
  } catch (error) {
    bundleInfo.value = undefined;
    bundleError.value =
      typeof error === "string" ? error : error instanceof Error ? error.message : String(error);
  } finally {
    importing.value = false;
  }
}

// 配置区字段：输入即改内存，失焦（change）才落盘，避免逐键写缓存。
function updateInfravsUrl(value: string): void {
  patchTraceRecheck({ infravsUrl: value });
}

function updateInfravsApiKey(value: string) {
  patchTraceRecheck({ infravsApiKey: value });
}

/** 切换参考值来源：切换即落盘；进入在线来源时基线回到未拉取，回到本地则重新解析容器。 */
function selectReferenceMode(mode: TraceReferenceMode) {
  patchTraceRecheck({ referenceMode: mode });
  if (mode === "rvs") {
    clearRvsBaseline();
    bundleError.value = undefined;
  } else {
    void refreshBundleBaseline();
  }
  void persistReportSettings();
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
const pendingRemoval = ref<number>();
const replayLoading = ref(false);
const recheckLoading = ref(false);
const actionInProgress = computed(() => replayLoading.value || recheckLoading.value);
const detailActionNotice = ref<string>();
const detailActionError = ref<string>();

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

// 定期对比：启用开关即时生效，参数在配置弹窗关闭时保存。
const scheduleApi = useAttestationSchedule();
const { schedule, nextDueAt, lastOutcome, lastSkipReason, frequencyText, clearSkipReason } =
  scheduleApi;
const scheduleDraft = ref<AttestationScheduleSettings>({ ...schedule.value });
// number 输入框的 v-model 会给出数字，因此这里同时接受字符串与数字。
const scheduleIntervalInput = ref<string | number>(schedule.value.intervalMinutes);
const scheduleSaving = ref(false);
const scheduleError = ref<string>();
const scheduleToggleError = ref<string>();

/** 每天固定时间一次只接受 `HH:mm`；其余输入不保存。 */
const DAILY_TIME_PATTERN = /^([01]\d|2[0-3]):([0-5]\d)$/;

const scheduleNextText = computed(() =>
  nextDueAt.value === undefined ? "—" : formatTraceTime(nextDueAt.value),
);
const scheduleLastText = computed(() => {
  if (!lastOutcome.value) return "尚未执行";
  const label = verdictLabels[lastOutcome.value.verdict] ?? lastOutcome.value.verdict;
  return `${label}（${formatTraceTime(lastOutcome.value.finishedAtEpochMs)}）`;
});
/** 未通过或不完整只做视觉标注，不弹窗、不发系统通知。 */
const scheduleLastWarn = computed(
  () => lastOutcome.value !== undefined && lastOutcome.value.verdict !== "pass",
);
const comparisonNotice = computed(
  () => runError.value ?? (schedule.value.enabled ? lastSkipReason.value : undefined),
);

function openSchedulePanel() {
  scheduleDraft.value = { ...schedule.value };
  scheduleIntervalInput.value = schedule.value.intervalMinutes;
  scheduleError.value = undefined;
  panel.value = "schedule";
}

/** 周期只接受区间内的整数分钟；非法输入不保存。 */
function resolvedIntervalMinutes(): number | undefined {
  const raw = scheduleIntervalInput.value;
  const parsed = typeof raw === "number" ? raw : Number.parseInt(String(raw).trim(), 10);
  if (!Number.isInteger(parsed) || parsed < MIN_INTERVAL_MINUTES || parsed > MAX_INTERVAL_MINUTES) {
    return undefined;
  }
  return parsed;
}

async function persistReportSettings(): Promise<void> {
  await flushSettingsCacheOnly();
}

/** 启用开关：先应用再落盘；落盘失败只回滚开关，已保存的参数保持不变。 */
async function toggleScheduleEnabled(checked: boolean) {
  const previous = schedule.value.enabled;
  if (previous === checked) return;
  scheduleToggleError.value = undefined;
  scheduleApi.apply({ ...schedule.value, enabled: checked });
  try {
    await persistReportSettings();
  } catch (error) {
    scheduleApi.apply({ ...schedule.value, enabled: previous });
    scheduleToggleError.value = `保存设置失败: ${errorText(error)}`;
  }
}

/** 关闭配置弹窗即保存：参数非法或落盘失败都保持弹窗打开。 */
async function saveScheduleOnClose() {
  if (scheduleSaving.value) return;
  const draft = scheduleDraft.value;
  let minutes = schedule.value.intervalMinutes;
  if (draft.mode === "interval") {
    const resolved = resolvedIntervalMinutes();
    if (resolved === undefined) {
      scheduleError.value = `周期需为 ${MIN_INTERVAL_MINUTES}–${MAX_INTERVAL_MINUTES} 之间的整数分钟`;
      return;
    }
    minutes = resolved;
  } else if (!DAILY_TIME_PATTERN.test(draft.dailyTime)) {
    scheduleError.value = "执行时间需为 HH:mm 格式的本地时刻";
    return;
  }
  scheduleError.value = undefined;
  // 即时生效：先应用并重排，再落盘；落盘失败不回滚内存配置，但弹窗保持打开。
  scheduleApi.apply({ ...draft, enabled: schedule.value.enabled, intervalMinutes: minutes });
  scheduleSaving.value = true;
  try {
    await persistReportSettings();
    panel.value = undefined;
  } catch (error) {
    scheduleError.value = `保存设置失败: ${errorText(error)}`;
  } finally {
    scheduleSaving.value = false;
  }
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
  detailActionNotice.value = undefined;
  detailActionError.value = undefined;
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
  detailActionNotice.value = undefined;
  detailActionError.value = undefined;
}

function detailSuccessNotice(prefix: string, result: TraceReport): string {
  const verdict = result?.overall?.verdict;
  const label = verdict ? (verdictLabels[verdict] ?? verdict) : "";
  return label ? `${prefix}（结论：${label}）` : prefix;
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
  if (!detail || actionInProgress.value) return;
  replayLoading.value = true;
  detailActionNotice.value = undefined;
  detailActionError.value = undefined;
  try {
    const result = await traceHistoryReplay(detail.id);
    detailActionNotice.value = detailSuccessNotice("已重放存档证据，新记录已加入历史", result);
    historyNotice.value = "已重放存档证据，新记录已加入历史";
    await loadHistory(0);
  } catch (error) {
    detailActionError.value = errorText(error);
  } finally {
    replayLoading.value = false;
  }
}

async function recheckHistory() {
  const detail = historyDetail.value;
  if (!detail || actionInProgress.value) return;
  recheckLoading.value = true;
  detailActionNotice.value = undefined;
  detailActionError.value = undefined;
  try {
    const result = await traceHistoryRecheck({
      id: detail.id,
      referenceMode: traceRecheck.value.referenceMode,
      bundlePath: traceRecheck.value.bundlePath,
      rvsUrl: currentRvsUrl(),
      rvsApiKey: currentRvsApiKey(),
      tenantId: DEFAULT_TENANT_ID,
      acceptAnyCert: true,
    });
    detailActionNotice.value = detailSuccessNotice("已用当前基线复核，新记录已加入历史", result);
    historyNotice.value = "已用当前基线复核，新记录已加入历史";
    if (result?.references?.mode === "rvs") {
      setRvsBaseline(result.references.corims);
    }
    await loadHistory(0);
  } catch (error) {
    detailActionError.value = errorText(error);
  } finally {
    recheckLoading.value = false;
  }
}

async function confirmRemoval() {
  const target = pendingRemoval.value;
  pendingRemoval.value = undefined;
  if (target === undefined) return;
  try {
    await traceHistoryDelete(target);
    if (historyDetail.value?.id === target) closeHistoryDetail();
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

/** 配置弹窗没有保存按钮：关闭即保存，非法参数或落盘失败时拒绝关闭。 */
async function closePanel() {
  if (panel.value === "schedule") {
    await saveScheduleOnClose();
    return;
  }
  panel.value = undefined;
  openedSnapshot.value = undefined;
}

// 每次对比完成（手动或定期）都自动刷新历史，不再提供手动刷新按钮。
watch(report, () => {
  if (activeTab.value === "history") void loadHistory(0);
});

onMounted(() => {
  // 进入本页即完成模型发现，与推理页共用同一份清单与选中模型。
  void discoverModels();
  // 空清单或失败时按与推理页相同的节流继续重试；页面卸载即停。
  discoveryTimer = window.setInterval(retryModelDiscovery, 2_000);
  // 有存档时恢复最新一条；内存里已有结果则保持不动（切页不丢）。
  void restoreLatest();
  // 本地容器来源：打开页面就把缓存里的容器解析一次，只有读不到时才显示不存在。
  void refreshBundleBaseline();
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
          @click="compareNow"
        >
          <template #icon><ReloadOutlined aria-hidden="true" /></template>
          立即对比
        </a-button>
      </a-tooltip>
    </header>

    <div
      v-if="progressStage !== 'idle'"
      class="compare-progress"
      data-test="compare-progress"
      role="status"
    >
      <span class="compare-progress-title">对比进度</span>
      <span
        v-for="(step, index) in comparisonSteps"
        :key="step.key"
        class="compare-progress-step"
        :class="{
          'is-active': index === progressStepIndex,
          'is-done': index < progressStepIndex,
        }"
      >
        {{ step.label }}
        <span
          v-if="index < comparisonSteps.length - 1"
          class="compare-progress-arrow"
          aria-hidden="true"
          >→</span
        >
      </span>
    </div>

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

    <section class="config-card" aria-label="证明服务配置">
      <div class="config-row">
        <label class="config-field">
          <span>服务地址</span>
          <ServiceAddressInput
            :value="traceRecheck.infravsUrl"
            placeholder="http://attestation-service.example"
            :port-placeholder="OPTIONAL_PORT_PLACEHOLDER"
            host-test-id="trace-infravs-url"
            port-test-id="trace-infravs-port"
            error-test-id="trace-infravs-url-error"
            warning-test-id="trace-infravs-path-warning"
            @update:value="updateInfravsUrl"
            @change="persistReportSettings"
            @invalid-change="infravsUrlInvalid = $event"
          />
        </label>
        <label class="config-field">
          <span>服务凭据</span>
          <a-input-password
            :value="traceRecheck.infravsApiKey"
            placeholder="Bearer 凭据"
            data-test="trace-infravs-key"
            autocapitalize="off"
            autocorrect="off"
            spellcheck="false"
            @update:value="updateInfravsApiKey"
            @blur="persistReportSettings"
          >
            <template #prefix><ApiOutlined /></template>
          </a-input-password>
        </label>
      </div>
    </section>

    <section class="config-card" aria-label="参考值配置">
      <div class="config-tabs" role="tablist">
        <button
          type="button"
          role="tab"
          data-test="reference-tab-bundle"
          :aria-selected="traceRecheck.referenceMode === 'bundle'"
          @click="selectReferenceMode('bundle')"
        >
          本地参考值容器
        </button>
        <button
          type="button"
          role="tab"
          data-test="reference-tab-rvs"
          :aria-selected="traceRecheck.referenceMode === 'rvs'"
          @click="selectReferenceMode('rvs')"
        >
          在线参考值服务
        </button>
      </div>

      <div v-if="traceRecheck.referenceMode === 'bundle'" class="config-stack">
        <label class="config-field">
          <span>参考值容器</span>
          <span class="config-inline">
            <input
              type="text"
              readonly
              :value="traceRecheck.bundlePath"
              placeholder="尚未导入"
              data-test="trace-bundle-path"
            />
            <a-button
              size="small"
              :loading="importing"
              data-test="trace-bundle-import"
              @click="importBundle"
              >导入容器</a-button
            >
          </span>
        </label>
      </div>

      <!-- 在线来源不在本页重复配置：地址与凭据只有「设置」页那一份。 -->
      <p v-else class="config-hint" data-test="rvs-config-hint">
        使用「设置」页「参考值服务配置」里的地址与凭据。
      </p>

      <div class="baseline-sub">
        <div class="baseline-heading">
          <h2 id="active-baseline-title">当前启用基线</h2>
          <span data-test="baseline-source">{{ referenceSourceText }}</span>
        </div>
        <p v-if="bundleError" class="run-error" data-test="bundle-error">{{ bundleError }}</p>
        <p v-if="baselinePending" class="result-note" data-test="baseline-pending">
          尚未拉取。下一次对比后显示来自参考值服务的基线。
        </p>
        <table v-else-if="corims.length > 0" class="report-table" aria-label="参考值文档">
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
      </div>
    </section>

    <section class="config-card settings-row" aria-label="执行配置">
      <label class="schedule-target" data-test="schedule-target">
        <span>目标模型</span>
        <a-select
          :value="model"
          :options="modelOptions"
          :disabled="!canSelectModel"
          :placeholder="modelStateMessage"
          :allow-clear="false"
          show-search
          :filter-option="filterModelOption"
          size="small"
          aria-label="选择对比模型"
          data-test="schedule-model-select"
          @update:value="selectModel"
        />
      </label>
      <span class="schedule-divider" aria-hidden="true"></span>
      <span class="schedule-toggle">
        <input
          id="schedule-enabled-toggle"
          type="checkbox"
          :checked="schedule.enabled"
          data-test="schedule-enabled"
          @change="toggleScheduleEnabled(($event.target as HTMLInputElement).checked)"
        />
        <label for="schedule-enabled-toggle">启用</label>
        <button
          class="report-link"
          type="button"
          data-test="open-schedule"
          @click="openSchedulePanel"
        >
          定期对比
        </button>
      </span>
      <span data-test="schedule-frequency"
        >执行频率 {{ schedule.enabled ? frequencyText : "—" }}</span
      >
      <span data-test="schedule-next"
        >下次执行 {{ schedule.enabled ? scheduleNextText : "—" }}</span
      >
      <span
        v-if="schedule.enabled"
        class="schedule-outcome"
        :class="{ 'schedule-outcome-warn': scheduleLastWarn }"
        data-test="schedule-last"
        >上次定期对比 {{ scheduleLastText }}</span
      >
    </section>
    <p v-if="scheduleToggleError" class="compare-hint" data-test="schedule-toggle-error">
      {{ scheduleToggleError }}
    </p>
    <div
      v-if="comparisonNotice"
      class="compare-hint comparison-notice"
      data-test="comparison-notice"
      role="alert"
    >
      <span>{{ comparisonNotice }}</span>
      <a-button size="small" data-test="retry-run" @click="compareNow">重试</a-button>
    </div>

    <section class="report-workspace" aria-label="远程证明报告工作区">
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
        <attestation-result-tree
          :report="report"
          :probe-nonce="nonce"
          :comparison-time="latestComparisonTime"
          :trigger="summary?.trigger"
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
      :open="panel === 'schedule'"
      title="对比设置"
      :get-container="false"
      :width="570"
      :footer="null"
      wrap-class-name="report-modal"
      @cancel="closePanel"
    >
      <label class="form-field">
        执行方式
        <select v-model="scheduleDraft.mode" data-test="schedule-mode">
          <option value="interval">按时间间隔</option>
          <option value="daily">每天固定时间一次</option>
        </select>
      </label>
      <label v-if="scheduleDraft.mode === 'interval'" class="form-field">
        周期（分钟）
        <input
          v-model="scheduleIntervalInput"
          type="number"
          :min="MIN_INTERVAL_MINUTES"
          :max="MAX_INTERVAL_MINUTES"
          data-test="schedule-custom-interval"
        />
      </label>
      <label v-else class="form-field">
        每天执行时间
        <input v-model="scheduleDraft.dailyTime" type="time" data-test="schedule-daily-time" />
      </label>
      <p v-if="scheduleError" class="run-error" data-test="schedule-error">{{ scheduleError }}</p>
      <p class="panel-note" data-test="schedule-note">
        关闭即保存；仅客户端运行期间生效，重启后重新排期，不补跑。
      </p>
    </a-modal>

    <a-modal
      :open="panel === 'snapshot'"
      title="TNG 证明快照"
      :get-container="false"
      :width="940"
      wrap-class-name="report-modal"
      @cancel="closePanel"
    >
      <p class="panel-note">本机 TNG 缓存的原始 JSON。</p>
      <pre class="snapshot-text" data-test="snapshot-text" tabindex="0">{{ snapshotText }}</pre>
      <template #footer>
        <div class="panel-footer">
          <remote-report-export-action :report="openedSnapshot" label="导出快照" />
          <a-button @click="closePanel">关闭</a-button>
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
            :loading="replayLoading"
            :disabled="!historyDetail.replayable || actionInProgress"
            data-test="detail-replay"
            @click="replayHistory"
            >重放</a-button
          >
          <a-button
            size="small"
            :loading="recheckLoading"
            :disabled="actionInProgress"
            data-test="detail-recheck"
            @click="recheckHistory"
            >用当前基线复核</a-button
          >
        </div>
        <p v-if="detailActionNotice" class="result-note" data-test="detail-action-notice">
          {{ detailActionNotice }}
        </p>
        <p v-if="detailActionError" class="run-error" data-test="detail-action-error">
          {{ detailActionError }}
        </p>
        <p v-if="!historyDetail.replayable" class="result-note" data-test="detail-not-replayable">
          该记录未留存参考值原文，无法重放；仍可用当前基线复核。
        </p>
        <attestation-result-tree
          :report="historyDetail.report"
          :probe-nonce="historyDetail.nonce"
          :comparison-time="formatTraceTime(historyDetail.finished_at_epoch_ms)"
          :trigger="historyDetail.trigger"
        />
      </template>
    </a-modal>

    <a-modal
      :open="pendingRemoval !== undefined"
      title="删除对比记录"
      :get-container="false"
      :width="420"
      ok-text="确认"
      cancel-text="取消"
      wrap-class-name="report-modal"
      @ok="confirmRemoval"
      @cancel="pendingRemoval = undefined"
    >
      <p data-test="history-confirm-text">该记录与其独有的参考值原文将被删除，且无法恢复。</p>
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
  font-size: 13px;
}

.compare-hint {
  margin: 0 0 12px;
  padding: 8px 12px;
  border: 1px solid #f3d9a4;
  border-radius: 8px;
  background: #fdf6e7;
  color: #8a5a00;
  font-size: 13px;
}

.comparison-notice {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.compare-progress {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px 10px;
  margin: -6px 0 12px;
  padding: 8px 12px;
  border: 1px solid #b7d3f5;
  border-radius: 8px;
  background: #eef6ff;
  color: #355d8a;
  font-size: 13px;
}

.compare-progress-title {
  color: #1d4f91;
  font-weight: 600;
}

.compare-progress-step {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: #6b86a8;
}

.compare-progress-step.is-done {
  color: #2f7d4f;
}

.compare-progress-step.is-active {
  color: #1677ff;
  font-weight: 600;
}

.compare-progress-arrow {
  color: #9db4d0;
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
  gap: 12px;
  flex-wrap: wrap;
  margin-bottom: 12px;
  padding: 10px 16px;
  border: 1px solid var(--report-border);
  border-radius: 10px;
  background: #fff;
  color: var(--report-muted);
  font-size: 14px;
}

/* 三块配置区都不带标题，只靠卡片与间距分组。 */
.config-card {
  margin-bottom: 12px;
  padding: 12px 16px;
  border: 1px solid var(--report-border);
  border-radius: 10px;
  background: #fff;
}

.config-row {
  display: flex;
  align-items: flex-start;
  gap: 16px;
  flex-wrap: wrap;
  padding-bottom: 22px;
}

.config-stack {
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.config-field {
  display: flex;
  flex-direction: column;
  gap: 5px;
  min-width: 0;
  color: #4b6687;
  font-size: 13px;
  font-weight: 500;
}

/* 只有横向并排时才按 320px 起分栏；纵向堆叠时 flex-basis 会变成高度，不能带过来。 */
.config-row .config-field {
  flex: 1 1 320px;
}

.config-field input:not([type="checkbox"]):not(.ant-input) {
  box-sizing: border-box;
  height: 32px;
  padding: 4px 10px;
  border: 1px solid #d7e3f1;
  border-radius: 6px;
  background: #fff;
  color: #4b6687;
  font: inherit;
}

.config-field input[readonly] {
  background: #f6f9fd;
}

.config-inline {
  display: flex;
  align-items: center;
  gap: 8px;
}

.config-hint {
  margin: 0;
  color: var(--report-muted);
  font-size: 13px;
}

.config-inline input {
  flex: 1;
  min-width: 0;
}

.config-tabs {
  display: flex;
  gap: 20px;
  margin-bottom: 12px;
  border-bottom: 1px solid var(--report-border);
}

.config-tabs button {
  padding: 8px 0 10px;
  border: 0;
  border-bottom: 2px solid transparent;
  background: transparent;
  color: var(--report-muted);
  font-weight: 500;
  cursor: pointer;
}

.config-tabs button[aria-selected="true"] {
  border-bottom-color: var(--report-blue);
  color: var(--report-blue);
}

.schedule-target {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: inherit;
}

.schedule-target :deep(.ant-select) {
  min-width: 200px;
}

.schedule-toggle {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: #786b54;
}

.schedule-toggle input {
  margin: 0;
}

.schedule-outcome {
  color: var(--report-muted);
}

.schedule-outcome-warn {
  color: #b45309;
  font-weight: 500;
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

.baseline-sub {
  margin-top: 14px;
  padding: 12px 14px;
  border: 1px solid #dce7f4;
  border-radius: 8px;
  background: #f8fbff;
}

.baseline-heading {
  margin-bottom: 13px;
  color: var(--report-muted);
  font-size: 12px;
}

.baseline-heading h2 {
  margin: 0;
  color: #3c5d80;
  font-size: 14px;
  font-weight: 600;
}

.report-source small,
.snapshot-row p {
  color: var(--report-muted);
  font-size: 12px;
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
  font-size: 12px;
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
  font-size: 12px;
}

.report-source h3 {
  margin: 0;
  color: #567ca7;
  font-size: 12px;
  font-weight: 400;
}

.report-source p {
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
  font-size: 13px;
  font-weight: 500;
}

.snapshot-row p {
  margin: 3px 0 0;
}

.report-history {
  padding-top: 16px;
}

/* 不能给 td 设 display: flex：那会让它脱离表格布局，下边框按内容高度画，换行时与同排其他列错位。 */
.history-ops {
  white-space: nowrap;
}

.history-ops .report-link + .report-link {
  margin-left: 10px;
}

.history-pager {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 10px;
  margin-top: 10px;
  color: var(--report-muted);
  font-size: 13px;
}

.history-detail-meta {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
  gap: 10px 18px;
  margin: 0 0 12px;
}

.history-detail-meta dt {
  color: var(--report-muted);
  font-size: 12px;
}

.history-detail-meta dd {
  margin: 2px 0 0;
  font-size: 13px;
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
  font-size: 13px;
}

.report-table th,
.report-table td {
  padding: 12px 11px;
  border-bottom: 1px solid #edf1f7;
  text-align: left;
  vertical-align: middle;
  overflow-wrap: anywhere;
}

.report-table thead th {
  padding: 10px 11px;
  border-block: 1px solid var(--report-border);
  background: #f6f8fc;
  color: var(--report-muted);
  font-size: 12px;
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

.report-view :deep(.ant-btn) {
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
  font-size: 12px;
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
  font-size: 12px;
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

.form-field {
  display: flex;
  flex-direction: column;
  gap: 6px;
  margin-bottom: 17px;
  color: #4b6687;
  font-size: 13px;
  font-weight: 500;
}

/* 同一层级的文本控件统一 32px 高，select 与 number input 不再一高一低。 */
.form-field select,
.form-field input {
  box-sizing: border-box;
  min-width: 0;
  height: 32px;
  padding: 4px 10px;
  border: 1px solid #d7e3f1;
  border-radius: 6px;
  background: #fff;
  color: #4b6687;
  font: inherit;
}

.form-field input:disabled {
  background: #f6f9fd;
}

@media (max-width: 650px) {
  .report-view {
    padding: 9px;
  }
  .report-workspace {
    padding: 0 11px 13px;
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
  font-size: 14px;
}
</style>
