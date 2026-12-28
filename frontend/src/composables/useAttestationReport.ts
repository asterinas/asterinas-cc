// 远程证明最新对比：模块级状态，切换菜单不丢；重启后由历史恢复。
// 报告与记录摘要只存在于 GUI 进程内存，不写设置缓存。
import { ref, type Ref } from "vue";
import {
  traceHistoryGet,
  traceHistoryLatest,
  type TraceHistorySummary,
  type TraceReport,
} from "../tauri";

export interface LatestAttestation {
  report: TraceReport;
  /** 存档记录摘要；恢复的历史记录才有完成时间。 */
  summary?: TraceHistorySummary;
  /** 本次探测标识，用于结果区展示。 */
  nonce?: string;
}

const report: Ref<TraceReport | undefined> = ref();
const summary: Ref<TraceHistorySummary | undefined> = ref();
const nonce: Ref<string | undefined> = ref();
const restoring = ref(false);

/**
 * 本次进程内用在线参考值服务完成对比时取回的那份基线。
 *
 * 只由本进程的对比写入，恢复历史不会填充它——因此重开客户端后一定从「尚未拉取」开始。
 */
const rvsBaseline: Ref<TraceReport["references"]["corims"] | undefined> = ref();

/** 记录一次刚完成的对比。 */
function setLatest(next: LatestAttestation): void {
  report.value = next.report;
  summary.value = next.summary;
  nonce.value = next.nonce;
  if (next.report.references.mode === "rvs") {
    rvsBaseline.value = next.report.references.corims;
  }
}

/** 切回在线来源时重新变成「尚未拉取」。 */
function clearRvsBaseline(): void {
  rvsBaseline.value = undefined;
}

/** 用当前基线复核返回的在线基线，同步到本页的当前基线展示。 */
function setRvsBaseline(corims: TraceReport["references"]["corims"]): void {
  rvsBaseline.value = corims;
}

/** 清空内存态；仅用于进程内重置与测试。 */
function resetAttestationReport(): void {
  report.value = undefined;
  summary.value = undefined;
  nonce.value = undefined;
  rvsBaseline.value = undefined;
  restoring.value = false;
}

/**
 * 从历史恢复最新一条对比。
 *
 * 已有结果时不重复读取；读取失败保持空态，由历史记录区域单独报错，不阻塞页面。
 */
async function restoreLatest(): Promise<void> {
  if (report.value !== undefined || restoring.value) return;
  restoring.value = true;
  try {
    const latest = await traceHistoryLatest();
    if (!latest) return;
    const detail = await traceHistoryGet(latest.id);
    if (!detail) return;
    report.value = detail.report;
    summary.value = latest;
    nonce.value = detail.nonce;
  } catch {
    // 读取失败不把页面变成错误态：历史记录区域会展示具体失败原因。
  } finally {
    restoring.value = false;
  }
}

export function useAttestationReport() {
  return {
    report,
    summary,
    nonce,
    restoring,
    rvsBaseline,
    setLatest,
    clearRvsBaseline,
    setRvsBaseline,
    restoreLatest,
    resetAttestationReport,
  };
}
