// Testable entry points for the App lifecycle: restore settings on startup and one
// unified commit (flush + optional tng restart).
import type { ConfigModel } from "./formspec";
import type { AttestationScheduleSettings } from "./attestationSchedule";
import type { CacheSaltSettings } from "./cacheSaltConfig";
import type { TraceRecheckSettings } from "./traceRecheckConfig";
import { buildSettingsCacheSnapshot, parseSettingsCache } from "./settingsCache";
import { isSettingsCommitSuspended } from "./dialogGuard";
import type { SettingsCachePayload } from "./tauri";

export interface SettingsRestoreTarget {
  initialize(config: ConfigModel): void;
  initializeApiKey(apiKey: string): void;
  initializeRvsUrl(rvsUrl: string): void;
  /** Restore the RVS API Key; an empty string means the variable is not injected. */
  initializeRvsApiKey(rvsApiKey: string): void;
  /** 恢复盐配置并即时下发反代；与 TNG 配置的 dirty 基线无关。 */
  initializeCacheSalt(cacheSalt: CacheSaltSettings): void | Promise<void>;
  /** 恢复全链路远程证明对比配置；同样与 TNG 配置的 dirty 基线无关。 */
  initializeTraceRecheck(traceRecheck: TraceRecheckSettings): void | Promise<void>;
  /** 恢复定期对比配置；只影响客户端调度，与 TNG 配置的 dirty 基线无关。 */
  initializeAttestationSchedule(schedule: AttestationScheduleSettings): void | Promise<void>;
}

export async function bootstrapSettings(
  load: () => Promise<unknown>,
  target: SettingsRestoreTarget,
): Promise<void> {
  try {
    // 调用方不能在这里注入 launchTng：该函数类型本身不暴露启动入口。
    const restored = parseSettingsCache(await load());
    target.initialize(restored.config);
    target.initializeApiKey(restored.apiKey);
    target.initializeRvsUrl(restored.rvsUrl);
    target.initializeRvsApiKey(restored.rvsApiKey);
    await target.initializeCacheSalt(restored.cacheSalt);
    await target.initializeTraceRecheck(restored.traceRecheck);
    await target.initializeAttestationSchedule(restored.attestationSchedule);
  } catch (error) {
    console.error("读取设置缓存失败", error);
    const fallback = parseSettingsCache({});
    target.initialize(fallback.config);
    target.initializeApiKey(fallback.apiKey);
    target.initializeRvsUrl(fallback.rvsUrl);
    target.initializeRvsApiKey(fallback.rvsApiKey);
    await target.initializeCacheSalt(fallback.cacheSalt);
    await target.initializeTraceRecheck(fallback.traceRecheck);
    await target.initializeAttestationSchedule(fallback.attestationSchedule);
  }
}

/** Every external dependency a commit needs; App injects shared state and commands. */
export interface CommitDependencies {
  /** Whether this commit must restart tng: the config model or the RVS API Key differs
   * from the last commit. */
  isDirty(): boolean;
  serializeCurrent(): string;
  currentRvsUrl(): string;
  currentRvsApiKey(): string;
  /** Inference API Key: applied per request, flushed only with the snapshot and never
   * part of the restart decision. */
  apiKey(): string;
  cacheSaltSnapshot(): CacheSaltSettings;
  /** 全链路远程证明配置：只随快照持久化，不影响重启决策。 */
  traceRecheckSnapshot(): TraceRecheckSettings;
  /** 定期对比配置：只随快照持久化，不影响重启决策。 */
  attestationScheduleSnapshot(): AttestationScheduleSettings;
  markSaved(): void;
  flushCache(payload: SettingsCachePayload): Promise<void>;
  getStatus(): Promise<{ reachable: boolean }>;
  launchTng(configJson: string, rvsUrl: string, rvsApiKey: string): Promise<unknown>;
  showError(message: string): void;
}

export interface SettingsCommitter {
  /** Flush the settings cache; restart tng inside the same commit when needed. */
  commit(): Promise<void>;
  /** Wait for the in-flight commit to finish (called before closing the window). */
  waitForIdle(): Promise<void>;
}

/**
 * One unified commit: flush the settings cache, restart tng when needed, reset the
 * dirty baseline.
 *
 * - Serialized: concurrent triggers (blur + leaving settings) queue up, and the later
 *   one no longer restarts because the baseline was already reset.
 * - Skipped entirely while a native file dialog is open: that blur does not mean the
 *   user left settings.
 * - Flushed even when not dirty: inference apiKey and cache salt changes need no
 *   restart but must still be persisted.
 */
export function createSettingsCommitter(deps: CommitDependencies): SettingsCommitter {
  let inFlight: Promise<void> = Promise.resolve();

  async function run(): Promise<void> {
    const snapshot = buildSettingsCacheSnapshot(
      deps.serializeCurrent(),
      deps.apiKey(),
      deps.currentRvsUrl(),
      deps.currentRvsApiKey(),
      deps.cacheSaltSnapshot(),
      deps.traceRecheckSnapshot(),
      deps.attestationScheduleSnapshot(),
    );
    try {
      await deps.flushCache(snapshot);
    } catch (error) {
      // Error messages never carry snapshot content.
      deps.showError("保存设置失败: " + String(error));
      return;
    }

    if (!deps.isDirty()) return;

    const configJson = deps.serializeCurrent();
    const rvsUrl = deps.currentRvsUrl();
    const rvsApiKey = deps.currentRvsApiKey();
    try {
      const status = await deps.getStatus();
      if (status.reachable) {
        await deps.launchTng(configJson, rvsUrl, rvsApiKey);
      }
      // Not running still counts as committed: the config stays in the settings cache and
      // applies on the next launch.
      deps.markSaved();
    } catch (error) {
      deps.showError("自动重启 tng 失败: " + String(error));
    }
  }

  function commit(): Promise<void> {
    if (isSettingsCommitSuspended()) return inFlight;
    inFlight = inFlight.then(run, run);
    return inFlight;
  }

  async function waitForIdle(): Promise<void> {
    await inFlight;
  }

  return { commit, waitForIdle };
}

export type SettingsCloseSnapshot = SettingsCachePayload;
