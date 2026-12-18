// 全链路远程证明对比的纯配置逻辑：默认值、输入规整与缓存恢复。
// 这里不依赖 Tauri，也不碰 GUI 状态，便于单独测试。

export type TraceReferenceMode = "bundle" | "rvs";

export interface TraceRecheckSettings {
  /** 证明记录服务地址。 */
  infravsUrl: string;
  /** 证明记录服务访问凭据。 */
  infravsApiKey: string;
  /** 参考值来源。 */
  referenceMode: TraceReferenceMode;
  /** 本地参考值容器路径。 */
  bundlePath: string;
  /** 参考值服务租户标识。 */
  tenantId: string;
  /** 跳过证明记录服务与参考值服务的证书校验，仅用于自签证书环境。 */
  acceptAnyCert: boolean;
}

export const DEFAULT_TENANT_ID = "00000000-0000-0000-0000-000000000002";

export const DEFAULT_TRACE_RECHECK: TraceRecheckSettings = {
  infravsUrl: "",
  infravsApiKey: "",
  referenceMode: "bundle",
  bundlePath: "",
  tenantId: DEFAULT_TENANT_ID,
  // 自签证书环境的默认值，保留用户显式配置的严格校验。
  acceptAnyCert: true,
};

function restoredString(value: unknown, fallback: string): string {
  return typeof value === "string" ? value : fallback;
}

/** 逐字段校验并恢复缓存；缺失或非法字段各自回落默认值。 */
export function restoredTraceRecheck(value: unknown): TraceRecheckSettings {
  const raw = (value ?? {}) as Record<string, unknown>;
  const tenantId = restoredString(raw.tenantId, DEFAULT_TRACE_RECHECK.tenantId).trim();
  return {
    infravsUrl: restoredString(raw.infravsUrl, DEFAULT_TRACE_RECHECK.infravsUrl),
    infravsApiKey: restoredString(raw.infravsApiKey, DEFAULT_TRACE_RECHECK.infravsApiKey),
    referenceMode: raw.referenceMode === "rvs" ? "rvs" : "bundle",
    bundlePath: restoredString(raw.bundlePath, DEFAULT_TRACE_RECHECK.bundlePath),
    tenantId: tenantId === "" ? DEFAULT_TENANT_ID : tenantId,
    acceptAnyCert:
      typeof raw.acceptAnyCert === "boolean"
        ? raw.acceptAnyCert
        : DEFAULT_TRACE_RECHECK.acceptAnyCert,
  };
}

/** 当前参考值来源缺少的配置；在线来源使用设置页共享的 RVS 地址。 */
export function traceRecheckBlockedReason(settings: TraceRecheckSettings, rvsUrl: string): string {
  if (settings.infravsUrl.trim() === "") return "请填写证明服务地址";
  if (settings.referenceMode === "bundle") {
    return settings.bundlePath.trim() === "" ? "请导入本地参考值容器" : "";
  }
  return rvsUrl.trim() === "" ? "请在「设置」的参考值服务配置中填写地址" : "";
}
