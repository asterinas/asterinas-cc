import type { CallRecord } from "./tauri";

export type Metric = "proxy" | "tps" | "itl" | "success";

export const metricTitles: Record<Metric, string> = {
  proxy: "TTFT · 首 Token 时延",
  tps: "TPS · 单请求生成速率",
  itl: "ITL · 均摊 Token 间隔",
  success: "调用成功率",
};

export const units: Record<Metric, string> = {
  proxy: "ms",
  tps: "Token/s",
  itl: "ms/Token",
  success: "%",
};

export const callSourceLabels: Record<string, string> = {
  client_ui: "客户端界面",
  external_proxy: "外部程序（本地代理）",
};

export const labels: Record<string, string> = {
  running: "进行中",
  success: "成功",
  failure: "失败",
  interrupted: "中断",
  cancelled: "主动取消",
  unknown: "结果未知",
};

export function callResult(record: CallRecord): CallRecord["status"] {
  if (record.status !== "interrupted") return record.status;
  return record.error_code === "process_stopped" ? "unknown" : "failure";
}

export function callErrorSummary(record: CallRecord, view: "list" | "detail"): string {
  if (record.error_code === "client_response_wait_failed") {
    return view === "list" ? "响应超时" : "本地代理等待上游响应超时";
  }
  if (view === "detail" || callResult(record) === "unknown") {
    return record.error_message ?? "未知错误";
  }
  switch (record.error_code) {
    case "client_tng_connection_failed":
      return "连接 TNG 失败";
    case "client_response_delivery_failed":
      return record.error_message === "响应无法解析" ? "响应无法解析" : "响应未完整返回";
    case "client_request_failed":
      return "未知异常";
  }
  if (record.status === "interrupted") return "响应未完整返回";
  // Locally detected failures have reserved codes. Other HTTP-backed failures
  // reflect an error response from TNG, including explicit protocol errors on HTTP 200.
  return record.status === "failure" && record.http_status != null
    ? "密态网关返回错误"
    : "未知异常";
}

const clock = new Intl.DateTimeFormat("zh-CN", {
  hour: "2-digit",
  minute: "2-digit",
  hour12: false,
});

const clockWithSeconds = new Intl.DateTimeFormat("zh-CN", {
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
  hour12: false,
});

const shortDate = new Intl.DateTimeFormat("zh-CN", { month: "2-digit", day: "2-digit" });

export { clock, clockWithSeconds, shortDate };

export function rangeTime(value: number, rangeHours: string) {
  return `${rangeHours === "168" ? shortDate.format(value) + " " : ""}${clock.format(value)}`;
}

export function time(value: number | null) {
  return value == null ? "—" : new Date(value).toLocaleString("zh-CN", { hour12: false });
}

export function recordTime(value: number) {
  return `${shortDate.format(value)} ${clockWithSeconds.format(value)}`;
}

export function token(value: number | null) {
  return value == null ? "未知" : value.toLocaleString("zh-CN");
}

export function duration(value: number | null) {
  if (value == null) return "—";
  return value >= 1000 ? `${(value / 1000).toFixed(2)} s` : `${Math.round(value)} ms`;
}

export function totalDuration(call: CallRecord) {
  if (call.duration_ms != null) return duration(call.duration_ms);
  return call.status === "running" ? "尚未结束" : "未知";
}

export function metricValue(value: number | null, kind: Metric) {
  if (value == null) return "无数据";
  if (kind === "proxy") return duration(value);
  return kind === "success" ? `${value.toFixed(2)}%` : `${value.toFixed(1)} ${units[kind]}`;
}

const insufficientRateReason = "不可计算：有效输出间隔或Token数量不足";

export const rateReasons: Record<string, string> = {
  not_success: "调用未完整成功",
  output_before_retry: "输出后重试，速率不可计算",
  output_usage_unavailable: insufficientRateReason,
  output_interval_unavailable: insufficientRateReason,
};

export function rateFor(record: CallRecord) {
  const rate = record.rate;
  if (rate?.reason === "output_usage_unavailable" && record.output_tokens == null) {
    return { reason: "不可计算：Token 用量缺失" };
  }
  if (!rate || rate.reason) {
    return { reason: rateReasons[rate?.reason ?? ""] ?? "缺少速率数据" };
  }
  return { tps: rate.tps, itl: rate.itl_ms_per_token, estimated: rate.first_chunk_estimated };
}
