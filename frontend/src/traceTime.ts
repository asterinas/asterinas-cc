// 远程证明相关的时间展示：统一按本地时区格式化，精确到秒。
// 不依赖 Tauri，便于组件与纯逻辑模块共用。

/** 毫秒时间戳按本地时区展示，精确到秒。 */
export function formatTraceTime(epochMs: number): string {
  return new Intl.DateTimeFormat("zh-CN", {
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  }).format(new Date(epochMs));
}

/**
 * 把证明结果里的时间字符串（RFC3339，通常带 `Z` 或 `+00:00`）转成本地时区文本。
 *
 * 无法解析时原样返回：后端给出未知格式时应暴露原值，而不是静默显示占位。
 */
export function formatTraceTimestamp(value: string): string {
  const parsed = Date.parse(value);
  return Number.isNaN(parsed) ? value : formatTraceTime(parsed);
}
