import { describe, expect, it } from "vitest";
import {
  DEFAULT_ATTESTATION_SCHEDULE,
  MAX_INTERVAL_MINUTES,
  MIN_INTERVAL_MINUTES,
  nextRunAt,
  normalizeDailyTime,
  normalizeIntervalMinutes,
  restoredAttestationSchedule,
  scheduleFrequencyText,
  type AttestationScheduleSettings,
} from "./attestationSchedule";

function settings(patch: Partial<AttestationScheduleSettings> = {}): AttestationScheduleSettings {
  return { ...DEFAULT_ATTESTATION_SCHEDULE, ...patch };
}

describe("间隔分钟数规整", () => {
  it("接受区间内的整数分钟", () => {
    expect(normalizeIntervalMinutes(MIN_INTERVAL_MINUTES)).toBe(1);
    expect(normalizeIntervalMinutes(15)).toBe(15);
    expect(normalizeIntervalMinutes(MAX_INTERVAL_MINUTES)).toBe(1440);
  });

  it("非整数、越界与非法类型一律回落默认 30", () => {
    for (const value of [0, -5, 1441, 1.5, Number.NaN, "30", null, undefined, {}]) {
      expect(normalizeIntervalMinutes(value)).toBe(DEFAULT_ATTESTATION_SCHEDULE.intervalMinutes);
    }
  });
});

describe("每日时刻规整", () => {
  it("接受合法的 24 小时时刻", () => {
    expect(normalizeDailyTime("00:00")).toBe("00:00");
    expect(normalizeDailyTime("09:00")).toBe("09:00");
    expect(normalizeDailyTime("23:59")).toBe("23:59");
  });

  it("非法时刻与非法类型一律回落默认 09:00", () => {
    for (const value of ["24:00", "9:00", "09:60", "09:00:00", "", 900, null, undefined]) {
      expect(normalizeDailyTime(value)).toBe(DEFAULT_ATTESTATION_SCHEDULE.dailyTime);
    }
  });
});

describe("缓存里的调度配置恢复", () => {
  it("缺失整块时使用默认值并保持停用", () => {
    expect(restoredAttestationSchedule(undefined)).toEqual(DEFAULT_ATTESTATION_SCHEDULE);
    expect(restoredAttestationSchedule({}).enabled).toBe(false);
  });

  it("合法字段原样恢复", () => {
    expect(
      restoredAttestationSchedule({
        enabled: true,
        mode: "daily",
        intervalMinutes: 15,
        dailyTime: "21:30",
      }),
    ).toEqual({ enabled: true, mode: "daily", intervalMinutes: 15, dailyTime: "21:30" });
  });

  it("非法字段各自回落，不影响其余字段", () => {
    expect(
      restoredAttestationSchedule({
        enabled: "yes",
        mode: "cron",
        intervalMinutes: 0,
        dailyTime: "25:00",
      }),
    ).toEqual(DEFAULT_ATTESTATION_SCHEDULE);
    expect(
      restoredAttestationSchedule({ enabled: true, mode: "interval", intervalMinutes: 45 }),
    ).toEqual({ enabled: true, mode: "interval", intervalMinutes: 45, dailyTime: "09:00" });
  });
});

describe("下次执行时间", () => {
  it("间隔方式从保存时刻起算一个周期", () => {
    const anchor = new Date(2026, 11, 14, 8, 0, 0, 0);
    expect(nextRunAt(settings(), anchor, anchor).getTime()).toBe(anchor.getTime() + 30 * 60_000);
  });

  it("间隔方式落回原网格，迟到不累积漂移", () => {
    const anchor = new Date(2026, 11, 14, 8, 0, 0, 0);
    const onTime = new Date(2026, 11, 14, 8, 30, 0, 0);
    expect(nextRunAt(settings(), onTime, anchor).getTime()).toBe(anchor.getTime() + 60 * 60_000);

    const late = new Date(2026, 11, 14, 8, 33, 0, 0);
    expect(nextRunAt(settings(), late, anchor).getTime()).toBe(anchor.getTime() + 60 * 60_000);
  });

  it("时钟回拨时排到锚点后的第一个周期", () => {
    const anchor = new Date(2026, 11, 14, 8, 0, 0, 0);
    const earlier = new Date(2026, 11, 14, 7, 0, 0, 0);
    expect(nextRunAt(settings(), earlier, anchor).getTime()).toBe(anchor.getTime() + 30 * 60_000);
  });

  it("自定义间隔按分钟数计算", () => {
    const anchor = new Date(2026, 11, 14, 8, 0, 0, 0);
    const daily = settings({ intervalMinutes: 1 });
    expect(nextRunAt(daily, anchor, anchor).getTime()).toBe(anchor.getTime() + 60_000);
  });

  it("每天方式当天未到取当天", () => {
    const now = new Date(2026, 11, 14, 8, 0, 0, 0);
    expect(nextRunAt(settings({ mode: "daily" }), now)).toEqual(new Date(2026, 11, 14, 9, 0, 0, 0));
  });

  it("每天方式当天已到取次日", () => {
    const now = new Date(2026, 11, 14, 10, 0, 0, 0);
    expect(nextRunAt(settings({ mode: "daily" }), now)).toEqual(new Date(2026, 11, 15, 9, 0, 0, 0));
  });

  it("每天方式在时刻正点上排到次日", () => {
    const now = new Date(2026, 11, 14, 9, 0, 0, 0);
    expect(nextRunAt(settings({ mode: "daily" }), now)).toEqual(new Date(2026, 11, 15, 9, 0, 0, 0));
  });

  it("每天方式跨月排期", () => {
    const now = new Date(2026, 0, 31, 12, 0, 0, 0);
    expect(nextRunAt(settings({ mode: "daily", dailyTime: "09:00" }), now)).toEqual(
      new Date(2026, 1, 1, 9, 0, 0, 0),
    );
  });
});

describe("执行频率描述", () => {
  it("按方式给出中文描述", () => {
    expect(scheduleFrequencyText(settings({ intervalMinutes: 30 }))).toBe("每 30 分钟");
    expect(scheduleFrequencyText(settings({ mode: "daily", dailyTime: "21:05" }))).toBe(
      "每天 21:05",
    );
  });
});
