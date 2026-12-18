// 定期对比调度器：模块级单例，App 挂载后启动、卸载时停止。
// 计时用墙钟截止时间加单次 setTimeout：休眠或后台节流后只补跑一次，不连发。
// 调度只在客户端进程内有效——窗口关闭即进程退出，不提供后台常驻。
import { computed, ref, type ComputedRef, type Ref } from "vue";
import {
  DEFAULT_ATTESTATION_SCHEDULE,
  nextRunAt,
  scheduleFrequencyText,
  type AttestationScheduleSettings,
} from "../attestationSchedule";
import { traceRecheckBlockedReason } from "../traceRecheckConfig";
import { proxyEndpoint, traceHistoryLatestScheduled, type TraceVerdict } from "../tauri";
import { useAttestationComparison } from "./useAttestationComparison";
import { useAttestationReport } from "./useAttestationReport";
import { useInferenceConfig } from "./useInferenceConfig";
import { useModelDiscovery } from "./useModelDiscovery";
import { useTraceRecheckConfig } from "./useTraceRecheckConfig";
import { useTngConfig } from "./useTngConfig";

export interface ScheduledOutcome {
  verdict: TraceVerdict;
  finishedAtEpochMs: number;
}

const schedule: Ref<AttestationScheduleSettings> = ref({ ...DEFAULT_ATTESTATION_SCHEDULE });
/** 下次执行时刻（epoch ms）；未启用或已停止时为 undefined。 */
const nextDueAt: Ref<number | undefined> = ref();
/** 上次成功的定期对比结论；重启后由历史恢复。 */
const lastOutcome: Ref<ScheduledOutcome | undefined> = ref();
/** 上次跳过的原因；成功执行后清空。 */
const lastSkipReason: Ref<string | undefined> = ref();
/** 上次失败的原因；与跳过分开呈现。 */
const lastError: Ref<string | undefined> = ref();

let timer: ReturnType<typeof setTimeout> | undefined;
let started = false;
/** 间隔方式的网格锚点：保存设置的时刻。 */
let anchorMs = Date.now();

const frequencyText: ComputedRef<string> = computed(() => scheduleFrequencyText(schedule.value));

function clearTimer(): void {
  if (timer !== undefined) clearTimeout(timer);
  timer = undefined;
}

/** 按墙钟时间安排下一次执行；未启用时只清空计时器。 */
function scheduleNext(now: Date = new Date()): void {
  clearTimer();
  if (!started || !schedule.value.enabled) {
    nextDueAt.value = undefined;
    return;
  }
  const due = nextRunAt(schedule.value, now, new Date(anchorMs));
  nextDueAt.value = due.getTime();
  const delay = Math.max(0, due.getTime() - now.getTime());
  timer = setTimeout(() => {
    void fire();
  }, delay);
}

/** 到点前置条件检查：返回跳过原因，全部满足时返回 undefined。 */
async function skipReason(): Promise<string | undefined> {
  const reason = traceRecheckBlockedReason(
    useTraceRecheckConfig().traceRecheck.value,
    useTngConfig().currentRvsUrl(),
  );
  if (reason) return reason;
  let port: number | undefined;
  try {
    port = (await proxyEndpoint())?.[0]?.port;
  } catch {
    port = undefined;
  }
  if (port === undefined) return "网关未运行";

  const inference = useInferenceConfig();
  if (inference.model.value.trim() === "") {
    // 报告页可能从未被访问过：先补一次模型发现，失败再跳过。
    await useModelDiscovery().refreshModels({ silent: true });
  }
  if (inference.model.value.trim() === "") return "没有可用模型";
  if (inference.apiKey.value.trim() === "") return "未填写业务 API Key";
  return undefined;
}

async function fire(): Promise<void> {
  timer = undefined;
  if (!started || !schedule.value.enabled) return;

  const comparison = useAttestationComparison();
  if (comparison.running.value) {
    lastSkipReason.value = "已有对比正在进行";
    scheduleNext();
    return;
  }

  const reason = await skipReason();
  if (reason !== undefined) {
    lastSkipReason.value = reason;
    scheduleNext();
    return;
  }

  lastSkipReason.value = undefined;
  const result = await comparison.runComparison("scheduled");
  if (result.report) {
    const summary = useAttestationReport().summary.value;
    lastOutcome.value = {
      verdict: result.report.overall.verdict,
      finishedAtEpochMs: summary?.finished_at_epoch_ms ?? Date.now(),
    };
    lastError.value = undefined;
  } else if (result.busy) {
    lastSkipReason.value = result.error ?? "已有对比正在进行";
  } else {
    lastError.value = result.error ?? "定期对比失败";
  }
  scheduleNext();
}

/** 重启后从历史恢复上次定期结论；进程内已有结果时不覆盖。 */
async function restoreLastOutcome(): Promise<void> {
  if (lastOutcome.value) return;
  try {
    const latest = await traceHistoryLatestScheduled();
    if (!latest) return;
    lastOutcome.value = {
      verdict: latest.verdict,
      finishedAtEpochMs: latest.finished_at_epoch_ms,
    };
  } catch {
    // 读不到历史只影响状态栏展示，不影响调度本身。
  }
}

/** 保存配置：立即生效并按新配置重排，锚点重置为保存时刻。 */
function apply(next: AttestationScheduleSettings): void {
  schedule.value = { ...next };
  anchorMs = Date.now();
  scheduleNext();
}

/** 启动调度：恢复上次结论并排期；重复调用不会叠加计时器。 */
function start(): void {
  if (started) return;
  started = true;
  void restoreLastOutcome();
  scheduleNext();
}

/** 停止调度：清空计时器与下次执行时间。 */
function stop(): void {
  started = false;
  clearTimer();
  nextDueAt.value = undefined;
}

/** 清空全部状态；仅用于进程内重置与测试。 */
function resetAttestationSchedule(): void {
  stop();
  schedule.value = { ...DEFAULT_ATTESTATION_SCHEDULE };
  lastOutcome.value = undefined;
  lastSkipReason.value = undefined;
  lastError.value = undefined;
  anchorMs = Date.now();
}

export function useAttestationSchedule() {
  return {
    schedule,
    nextDueAt,
    lastOutcome,
    lastSkipReason,
    lastError,
    frequencyText,
    apply,
    start,
    stop,
    resetAttestationSchedule,
  };
}
