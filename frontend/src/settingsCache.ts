// Cross-session settings cache: snapshot only the committed structured model, API Key,
// RVS URL and Key, and cache salt settings.
// 未应用原始 JSON 文本、推理 model/prompt 绝不在这里出现。
import { parse } from "./configmodel";
import { DEFAULT_RVS_URL, defaultModel, type ConfigModel } from "./formspec";
import { validateServiceUrl } from "./rvsAddress";
import { DEFAULT_CACHE_SALT, restoredCacheSalt, type CacheSaltSettings } from "./cacheSaltConfig";
import {
  DEFAULT_ATTESTATION_SCHEDULE,
  restoredAttestationSchedule,
  type AttestationScheduleSettings,
} from "./attestationSchedule";
import {
  DEFAULT_TRACE_RECHECK,
  restoredTraceRecheck,
  type TraceRecheckSettings,
} from "./traceRecheckConfig";
import type { SettingsCachePayload } from "./tauri";

export interface SettingsState {
  config: ConfigModel;
  apiKey: string;
  rvsUrl: string;
  rvsApiKey: string;
  cacheSalt: CacheSaltSettings;
  traceRecheck: TraceRecheckSettings;
  attestationSchedule: AttestationScheduleSettings;
}

function restoredRvsUrl(value: unknown): string {
  if (typeof value !== "string") return DEFAULT_RVS_URL;
  const trimmed = value.trim();
  return trimmed !== "" && validateServiceUrl(trimmed) ? trimmed : DEFAULT_RVS_URL;
}

/** The RVS API Key has no default: missing or invalid falls back to an empty string
 * (the variable is not injected). */
function restoredRvsApiKey(value: unknown): string {
  return typeof value === "string" ? value : "";
}

export function buildSettingsCacheSnapshot(
  configJson: string,
  apiKey: string,
  rvsUrl: string,
  rvsApiKey: string,
  cacheSalt: CacheSaltSettings = DEFAULT_CACHE_SALT,
  traceRecheck: TraceRecheckSettings = DEFAULT_TRACE_RECHECK,
  attestationSchedule: AttestationScheduleSettings = DEFAULT_ATTESTATION_SCHEDULE,
): SettingsCachePayload {
  return {
    schemaVersion: 1,
    tng: {
      configJson,
      apiKey,
      rvsUrl,
      rvsApiKey,
      cacheSalt: { ...cacheSalt },
      traceRecheck: { ...traceRecheck },
      attestationSchedule: { ...attestationSchedule },
    },
  };
}

/** 语义校验并恢复设置。TNG 配置与 API Key 独立判断，一个非法不阻止另一个恢复。 */
export function parseSettingsCache(payload: unknown): SettingsState {
  const envelope = payload as {
    schemaVersion?: unknown;
    tng?: {
      configJson?: unknown;
      apiKey?: unknown;
      rvsUrl?: unknown;
      rvsApiKey?: unknown;
      cacheSalt?: unknown;
      traceRecheck?: unknown;
      attestationSchedule?: unknown;
    };
  } | null;
  if (!envelope || typeof envelope !== "object" || envelope.schemaVersion !== 1) {
    return {
      config: defaultModel(),
      apiKey: "",
      rvsUrl: DEFAULT_RVS_URL,
      rvsApiKey: "",
      cacheSalt: { ...DEFAULT_CACHE_SALT },
      traceRecheck: { ...DEFAULT_TRACE_RECHECK },
      attestationSchedule: { ...DEFAULT_ATTESTATION_SCHEDULE },
    };
  }

  const cachedTng = envelope.tng;
  const configJson = typeof cachedTng?.configJson === "string" ? cachedTng.configJson : "";
  const rvsUrl = restoredRvsUrl(cachedTng?.rvsUrl);
  const parsedConfig = configJson ? parse(configJson, rvsUrl) : { error: "missing" };
  const apiKey = typeof cachedTng?.apiKey === "string" ? cachedTng.apiKey : "";
  const rvsApiKey = restoredRvsApiKey(cachedTng?.rvsApiKey);
  // 盐配置独立回落：非法字段不影响 apiKey 与 TNG 配置的恢复。
  const cacheSalt = restoredCacheSalt(cachedTng?.cacheSalt);
  // 全链路远程证明配置同样独立回落，旧缓存缺失该字段时整块使用默认值。
  const traceRecheck = restoredTraceRecheck(cachedTng?.traceRecheck);
  // 定期对比配置独立回落：旧缓存没有该字段时保持停用。
  const attestationSchedule = restoredAttestationSchedule(cachedTng?.attestationSchedule);
  if (parsedConfig.error) {
    // 配置 JSON 无效只回退 TNG 配置；独立缓存中的有效 RVS 地址仍属于用户显式值，
    // 不得被默认值覆盖。
    const config = defaultModel();
    config.rvsUrl = rvsUrl;
    return { config, apiKey, rvsUrl, rvsApiKey, cacheSalt, traceRecheck, attestationSchedule };
  }
  const config = parsedConfig.model!;
  return { config, apiKey, rvsUrl, rvsApiKey, cacheSalt, traceRecheck, attestationSchedule };
}

/** 关闭请求回调：无论 flush 成败都继续关闭，且错误信息绝不携带快照内容。 */
export async function flushSettingsAndClose(
  snapshot: SettingsCachePayload,
  flush: (payload: SettingsCachePayload) => Promise<void>,
  close: () => Promise<void>,
): Promise<void> {
  try {
    await flush(snapshot);
  } catch (error) {
    console.error("设置缓存写入失败", error);
  }
  await close();
}
