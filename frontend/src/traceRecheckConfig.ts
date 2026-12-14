// 全链路远程证明对比的纯配置逻辑：默认值、输入规整与缓存恢复。
// 这里不依赖 Tauri，也不碰 GUI 状态，便于单独测试。

export type TraceReferenceMode = "bundle" | "rvs";

export interface TraceRecheckSettings {
  /** 是否启用该功能卡。 */
  enabled: boolean;
  /** 证明记录服务地址。 */
  infravsUrl: string;
  /** 证明记录服务访问凭据。 */
  infravsApiKey: string;
  /** 参考值来源。 */
  referenceMode: TraceReferenceMode;
  /** 本地参考值容器路径。 */
  bundlePath: string;
  /** 参考值服务地址。 */
  rvsUrl: string;
  /** 参考值服务访问凭据。 */
  rvsApiKey: string;
  /** 参考值服务租户标识。 */
  tenantId: string;
  /** 跳过证明记录服务与参考值服务的证书校验，仅用于自签证书环境。 */
  acceptAnyCert: boolean;
  /** 期望 hop 数；null 表示不判完整性。 */
  expectedHops: number | null;
  /** 采集窗口（秒）。 */
  pollTimeoutSeconds: number;
  /** 轮询间隔（毫秒）。 */
  pollIntervalMs: number;
}

export const DEFAULT_TENANT_ID = "00000000-0000-0000-0000-000000000002";

export const DEFAULT_TRACE_RECHECK: TraceRecheckSettings = {
  // 配置已并入远程证明报告页，不再提供启用开关，因此恒为启用。
  enabled: true,
  infravsUrl: "",
  infravsApiKey: "",
  referenceMode: "bundle",
  bundlePath: "",
  rvsUrl: "",
  rvsApiKey: "",
  tenantId: DEFAULT_TENANT_ID,
  // 部署环境普遍使用自签证书，界面不再提供证书校验开关，固定放行任何证书。
  acceptAnyCert: true,
  // 默认按 2 跳判定完整性；留空仍表示不判完整性。
  expectedHops: 2,
  pollTimeoutSeconds: 10,
  pollIntervalMs: 500,
};

export const MIN_POLL_TIMEOUT_SECONDS = 1;
export const MAX_POLL_TIMEOUT_SECONDS = 120;
export const MIN_POLL_INTERVAL_MS = 100;
export const MAX_POLL_INTERVAL_MS = 5000;
export const MAX_EXPECTED_HOPS = 16;

const MODES: readonly TraceReferenceMode[] = ["bundle", "rvs"];

function isIntegerInRange(value: unknown, min: number, max: number): value is number {
  return typeof value === "number" && Number.isInteger(value) && value >= min && value <= max;
}

/** 采集窗口只接受 [1, 120] 的整数秒，其余回落默认 10。 */
export function normalizePollTimeoutSeconds(value: unknown): number {
  return isIntegerInRange(value, MIN_POLL_TIMEOUT_SECONDS, MAX_POLL_TIMEOUT_SECONDS)
    ? value
    : DEFAULT_TRACE_RECHECK.pollTimeoutSeconds;
}

/** 轮询间隔只接受 [100, 5000] 的整数毫秒，其余回落默认 500。 */
export function normalizePollIntervalMs(value: unknown): number {
  return isIntegerInRange(value, MIN_POLL_INTERVAL_MS, MAX_POLL_INTERVAL_MS)
    ? value
    : DEFAULT_TRACE_RECHECK.pollIntervalMs;
}

/** 期望 hop 数只接受 [1, 16] 的整数，空值与非法值都表示不判完整性。 */
export function normalizeExpectedHops(value: unknown): number | null {
  if (value === null || value === undefined || value === "") return null;
  return isIntegerInRange(value, 1, MAX_EXPECTED_HOPS) ? value : null;
}

function restoredString(value: unknown, fallback: string): string {
  return typeof value === "string" ? value : fallback;
}

/** 逐字段校验并恢复缓存；缺失或非法字段各自回落默认值。 */
export function restoredTraceRecheck(value: unknown): TraceRecheckSettings {
  const raw = (value ?? {}) as Record<string, unknown>;
  const mode = MODES.includes(raw.referenceMode as TraceReferenceMode)
    ? (raw.referenceMode as TraceReferenceMode)
    : DEFAULT_TRACE_RECHECK.referenceMode;
  const tenantId = restoredString(raw.tenantId, DEFAULT_TRACE_RECHECK.tenantId).trim();
  return {
    // 旧缓存里的 enabled: false 一并忽略：界面已没有该开关，功能恒为启用。
    enabled: true,
    infravsUrl: restoredString(raw.infravsUrl, DEFAULT_TRACE_RECHECK.infravsUrl),
    infravsApiKey: restoredString(raw.infravsApiKey, DEFAULT_TRACE_RECHECK.infravsApiKey),
    referenceMode: mode,
    bundlePath: restoredString(raw.bundlePath, DEFAULT_TRACE_RECHECK.bundlePath),
    rvsUrl: restoredString(raw.rvsUrl, DEFAULT_TRACE_RECHECK.rvsUrl),
    rvsApiKey: restoredString(raw.rvsApiKey, DEFAULT_TRACE_RECHECK.rvsApiKey),
    tenantId: tenantId === "" ? DEFAULT_TENANT_ID : tenantId,
    acceptAnyCert:
      typeof raw.acceptAnyCert === "boolean"
        ? raw.acceptAnyCert
        : DEFAULT_TRACE_RECHECK.acceptAnyCert,
    // 期望跳数固定 2 跳，界面不再提供调整入口；旧缓存里的其它取值一律按 2 处理。
    expectedHops: DEFAULT_TRACE_RECHECK.expectedHops,
    pollTimeoutSeconds: normalizePollTimeoutSeconds(raw.pollTimeoutSeconds),
    pollIntervalMs: normalizePollIntervalMs(raw.pollIntervalMs),
  };
}

/** 判断当前来源是否已具备执行对比的最小配置。 */
export function isTraceRecheckReady(settings: TraceRecheckSettings): boolean {
  if (settings.infravsUrl.trim() === "") return false;
  if (settings.referenceMode === "bundle") return settings.bundlePath.trim() !== "";
  return settings.rvsUrl.trim() !== "";
}
