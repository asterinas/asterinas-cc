// 全链路远程证明对比的纯配置逻辑：默认值、输入规整与缓存恢复。
// 这里不依赖 Tauri，也不碰 GUI 状态，便于单独测试。
import { validateServiceUrl } from "./rvsAddress";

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
}

export const DEFAULT_TENANT_ID = "00000000-0000-0000-0000-000000000002";

export const DEFAULT_TRACE_RECHECK: TraceRecheckSettings = {
  infravsUrl: "",
  infravsApiKey: "",
  referenceMode: "bundle",
  bundlePath: "",
};

function restoredString(value: unknown, fallback: string): string {
  return typeof value === "string" ? value : fallback;
}

function restoredInfravsUrl(value: unknown): string {
  if (typeof value !== "string") return DEFAULT_TRACE_RECHECK.infravsUrl;
  const trimmed = value.trim();
  if (trimmed === "" || !validateServiceUrl(trimmed)) {
    return DEFAULT_TRACE_RECHECK.infravsUrl;
  }
  return trimmed;
}

/** 逐字段校验并恢复缓存；缺失或非法字段各自回落默认值。 */
export function restoredTraceRecheck(value: unknown): TraceRecheckSettings {
  const raw = (value ?? {}) as Record<string, unknown>;
  return {
    infravsUrl: restoredInfravsUrl(raw.infravsUrl),
    infravsApiKey: restoredString(raw.infravsApiKey, DEFAULT_TRACE_RECHECK.infravsApiKey),
    referenceMode: raw.referenceMode === "rvs" ? "rvs" : "bundle",
    bundlePath: restoredString(raw.bundlePath, DEFAULT_TRACE_RECHECK.bundlePath),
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
