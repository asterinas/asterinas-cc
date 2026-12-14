// 定期对比的纯调度逻辑：默认值、字段规整与下次执行时间计算。
// 这里不依赖 Tauri、计时器或任何 GUI 状态，便于单独测试。

export type AttestationScheduleMode = "interval" | "daily";

export interface AttestationScheduleSettings {
  /** 是否启用定期对比。 */
  enabled: boolean;
  /** 执行方式：按时间间隔 / 每天固定时间一次。 */
  mode: AttestationScheduleMode;
  /** 间隔方式：分钟数。 */
  intervalMinutes: number;
  /** 每天方式：本地时刻，`HH:mm`。 */
  dailyTime: string;
}

/** 默认停用、按间隔 30 分钟、每天 09:00。 */
export const DEFAULT_ATTESTATION_SCHEDULE: AttestationScheduleSettings = {
  enabled: false,
  mode: "interval",
  intervalMinutes: 30,
  dailyTime: "09:00",
};

export const MIN_INTERVAL_MINUTES = 1;
export const MAX_INTERVAL_MINUTES = 1440;
/** 界面提供的常用间隔；自定义值仍走同一套规整。 */
export const INTERVAL_PRESETS: readonly number[] = [15, 30, 60];

const MODES: readonly AttestationScheduleMode[] = ["interval", "daily"];
const DAILY_TIME_PATTERN = /^([01]\d|2[0-3]):([0-5]\d)$/;
const MINUTE_MS = 60_000;

/** 间隔只接受 [1, 1440] 的整数分钟，其余回落默认 30。 */
export function normalizeIntervalMinutes(value: unknown): number {
  if (
    typeof value === "number" &&
    Number.isInteger(value) &&
    value >= MIN_INTERVAL_MINUTES &&
    value <= MAX_INTERVAL_MINUTES
  ) {
    return value;
  }
  return DEFAULT_ATTESTATION_SCHEDULE.intervalMinutes;
}

/** 每日时刻只接受 `HH:mm`（00:00–23:59），其余回落默认 09:00。 */
export function normalizeDailyTime(value: unknown): string {
  if (typeof value === "string" && DAILY_TIME_PATTERN.test(value)) return value;
  return DEFAULT_ATTESTATION_SCHEDULE.dailyTime;
}

/** 逐字段校验并恢复缓存；缺失或非法字段各自回落默认值。 */
export function restoredAttestationSchedule(value: unknown): AttestationScheduleSettings {
  const raw = (value ?? {}) as Record<string, unknown>;
  return {
    enabled: typeof raw.enabled === "boolean" ? raw.enabled : DEFAULT_ATTESTATION_SCHEDULE.enabled,
    mode: MODES.includes(raw.mode as AttestationScheduleMode)
      ? (raw.mode as AttestationScheduleMode)
      : DEFAULT_ATTESTATION_SCHEDULE.mode,
    intervalMinutes: normalizeIntervalMinutes(raw.intervalMinutes),
    dailyTime: normalizeDailyTime(raw.dailyTime),
  };
}

/** 按本地时区把 `HH:mm` 落到给定日期上。 */
function atLocalTime(day: Date, dailyTime: string): Date {
  const [hours, minutes] = normalizeDailyTime(dailyTime)
    .split(":")
    .map((part) => Number.parseInt(part, 10));
  return new Date(day.getFullYear(), day.getMonth(), day.getDate(), hours, minutes, 0, 0);
}

/**
 * 计算严格晚于 `now` 的下一次执行时刻。
 *
 * 间隔方式以 `anchor`（保存设置的时刻）为基准按固定分钟数落格：即使某次触发迟到，
 * 后续执行仍回到原网格上，不会把迟到量累积成漂移。每天方式按本地时区取当天或次日
 * 的 `dailyTime`，跨夏令时由本地时间构造自然处理。
 */
export function nextRunAt(
  settings: AttestationScheduleSettings,
  now: Date,
  anchor: Date = now,
): Date {
  if (settings.mode === "daily") {
    const today = atLocalTime(now, settings.dailyTime);
    if (today.getTime() > now.getTime()) return today;
    return atLocalTime(
      new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1),
      settings.dailyTime,
    );
  }

  const interval = normalizeIntervalMinutes(settings.intervalMinutes) * MINUTE_MS;
  const elapsed = now.getTime() - anchor.getTime();
  const steps = elapsed < 0 ? 1 : Math.floor(elapsed / interval) + 1;
  return new Date(anchor.getTime() + steps * interval);
}

/** 执行频率的中文描述，供状态栏展示。 */
export function scheduleFrequencyText(settings: AttestationScheduleSettings): string {
  if (settings.mode === "daily") return `每天 ${normalizeDailyTime(settings.dailyTime)}`;
  return `每 ${normalizeIntervalMinutes(settings.intervalMinutes)} 分钟`;
}
