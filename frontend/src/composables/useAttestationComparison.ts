// 一次远程证明对比的共享执行入口：手动按钮与定期调度都走这里。
// 探针必须由业务层发出，链路才会被完整遍历；本模块只负责串起既有的三条命令，
// 不判断业务语义，也不与本地反向代理共享状态。
import { ref, type Ref } from "vue";
import {
  proxyEndpoint,
  setTraceProgressListener,
  traceBegin,
  traceHistoryLatest,
  traceProbe,
  traceReport,
  type TraceHistorySummary,
  type TraceHistoryTrigger,
  type TraceReport,
  type TraceReportRequest,
} from "../tauri";
import { useAttestationReport } from "./useAttestationReport";
import { useInferenceConfig } from "./useInferenceConfig";
import { DEFAULT_TENANT_ID } from "../traceRecheckConfig";
import { useTraceRecheckConfig } from "./useTraceRecheckConfig";
import { useTngConfig } from "./useTngConfig";

export interface ComparisonOutcome {
  report?: TraceReport;
  /** 失败原因；成功时为 undefined。 */
  error?: string;
  /** 本次是否为已在执行而被拒绝的重复调用。 */
  busy?: boolean;
}

export type ComparisonProgressStage =
  "idle" | "sending" | "collectingEvidence" | "loadingReferences" | "comparing";

const running = ref(false);
const runError: Ref<string | undefined> = ref();
const progressStage: Ref<ComparisonProgressStage> = ref("idle");

function resetProgress(): void {
  progressStage.value = "idle";
}

function errorText(error: unknown): string {
  return typeof error === "string" ? error : error instanceof Error ? error.message : String(error);
}

/** 从探针响应摘要中提取上游错误文本；非 JSON 或无可读字段时回退原文。 */
function upstreamReason(bodyExcerpt: string | undefined): string | undefined {
  const text = (bodyExcerpt ?? "").trim();
  if (text === "") return undefined;
  try {
    const parsed: unknown = JSON.parse(text);
    if (parsed && typeof parsed === "object") {
      const record = parsed as Record<string, unknown>;
      const errorField = record.error;
      const errorMessage =
        errorField && typeof errorField === "object"
          ? (errorField as Record<string, unknown>).message
          : errorField;
      const candidates = [errorMessage, record.message, record.detail, record.msg];
      for (const candidate of candidates) {
        if (typeof candidate === "string" && candidate.trim() !== "") {
          return candidate.trim();
        }
      }
    }
  } catch {
    // 非 JSON 响应直接使用摘要原文。
  }
  return text;
}

/** 上游未给出可读文本时的状态码兜底文案。 */
function statusReason(status: number): string {
  if (status === 402 || status === 403) return "余额不足或权限不足";
  if (status === 401) return "凭据无效";
  if (status === 429) return "请求过于频繁";
  if (status === 404) return "模型不存在";
  if (status >= 500) return "服务异常";
  return "请求失败";
}

/** 组装采集请求：凭据只从本机配置读取，逐字段取值，不整体序列化任何请求结构。 */
function buildRequest(nonce: string, trigger: TraceHistoryTrigger): TraceReportRequest {
  const settings = useTraceRecheckConfig().traceRecheck.value;
  const { currentRvsUrl, currentRvsApiKey } = useTngConfig();
  return {
    nonce,
    infravsUrl: settings.infravsUrl,
    infravsApiKey: settings.infravsApiKey,
    referenceMode: settings.referenceMode,
    bundlePath: settings.bundlePath,
    rvsUrl: currentRvsUrl(),
    rvsApiKey: currentRvsApiKey(),
    tenantId: DEFAULT_TENANT_ID,
    // 手动和定期对比共用固定采集参数，无需写入用户配置。
    expectedHops: 2,
    pollTimeoutSeconds: 10,
    pollIntervalMs: 500,
    acceptAnyCert: true,
    trigger,
  };
}

/** 清空在途与错误状态；仅用于进程内重置与测试。 */
function resetAttestationComparison(): void {
  running.value = false;
  runError.value = undefined;
  resetProgress();
}

/**
 * 执行一次对比并把结果写入共享的最新对比状态。
 *
 * 同一时刻只允许一次对比：重复调用直接返回 `busy`，由调用方决定提示文案。
 */
async function runComparison(trigger: TraceHistoryTrigger): Promise<ComparisonOutcome> {
  if (running.value) return { busy: true, error: "已有对比正在进行" };
  running.value = true;
  runError.value = undefined;
  resetProgress();
  progressStage.value = "sending";
  const { model, apiKey } = useInferenceConfig();
  try {
    const started = await traceBegin();
    const port = (await proxyEndpoint())?.[0]?.port;
    if (port === undefined) throw new Error("网关对外端口未就绪，无法发送探测请求");
    const probe = await traceProbe({
      port,
      model: model.value,
      apiKey: apiKey.value,
      headerName: started.header_name,
      headerValue: started.header_value,
    });
    if (probe.status < 200 || probe.status >= 300) {
      const reason = upstreamReason(probe.bodyExcerpt) ?? statusReason(probe.status);
      throw new Error(`探测请求失败（HTTP ${probe.status}）：${reason}`);
    }
    progressStage.value = "collectingEvidence";
    setTraceProgressListener((stage) => {
      if (
        stage === "collectingEvidence" ||
        stage === "loadingReferences" ||
        stage === "comparing"
      ) {
        progressStage.value = stage;
      }
    });
    const report = await traceReport(buildRequest(started.nonce, trigger));
    progressStage.value = "idle";
    // 记录由后端在对比成功时写入；摘要只用于展示完成时间，读不到也不影响结果。
    let record: TraceHistorySummary | undefined;
    try {
      record = (await traceHistoryLatest()) ?? undefined;
    } catch {
      record = undefined;
    }
    useAttestationReport().setLatest({ report, summary: record, nonce: started.nonce });
    runError.value = undefined;
    return { report };
  } catch (error) {
    const message = errorText(error);
    runError.value = message;
    resetProgress();
    return { error: message };
  } finally {
    setTraceProgressListener(undefined);
    running.value = false;
  }
}

export function useAttestationComparison() {
  return { running, runError, progressStage, runComparison, resetAttestationComparison };
}
