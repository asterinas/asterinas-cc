import { beforeEach, describe, expect, it, vi } from "vitest";
import { bootstrapSettings, createSettingsCommitter } from "./settingsLifecycle";
import type { CommitDependencies } from "./settingsLifecycle";
import { DEFAULT_ATTESTATION_SCHEDULE } from "./attestationSchedule";
import { DEFAULT_CACHE_SALT } from "./cacheSaltConfig";
import { DEFAULT_TRACE_RECHECK } from "./traceRecheckConfig";
import { DEFAULT_RVS_URL, defaultModel } from "./formspec";
import { serialize } from "./configmodel";
import { buildSettingsCacheSnapshot, parseSettingsCache } from "./settingsCache";
import { resetSettingsCommitSuspension, suspendSettingsCommit } from "./dialogGuard";

describe("settings bootstrap", () => {
  const makeTarget = () => ({
    initialize: vi.fn(),
    initializeApiKey: vi.fn(),
    initializeRvsUrl: vi.fn(),
    initializeRvsApiKey: vi.fn(),
    initializeCacheSalt: vi.fn(),
    initializeTraceRecheck: vi.fn(),
    initializeAttestationSchedule: vi.fn(),
  });

  it("restores cached settings without exposing or calling a launch path", async () => {
    const target = makeTarget();
    const model = defaultModel();
    model.ingress.outward = { host: "0.0.0.0", port: 9443 };
    await bootstrapSettings(
      () =>
        Promise.resolve({
          schemaVersion: 1,
          tng: {
            configJson: serialize(model),
            apiKey: "key",
            rvsUrl: "https://private-rvs.example.com:8443",
            rvsApiKey: "adm-key",
            cacheSalt: {
              mode: "overwrite",
              timerEnabled: false,
              refreshMinutes: 30,
              countEnabled: true,
              countThreshold: 80,
            },
          },
        }),
      target,
    );
    const restored = target.initialize.mock.calls[0][0];
    expect(restored.ingress.outward).toEqual({ host: "0.0.0.0", port: 9443 });
    expect(target.initializeApiKey).toHaveBeenCalledWith("key");
    expect(target.initializeRvsUrl).toHaveBeenCalledWith("https://private-rvs.example.com:8443");
    expect(target.initializeRvsApiKey).toHaveBeenCalledWith("adm-key");
    // bootstrap 把恢复后的盐配置推给命令，配置变更不落入 launch 路径。
    expect(target.initializeCacheSalt).toHaveBeenCalledWith({
      mode: "overwrite",
      timerEnabled: false,
      refreshMinutes: 30,
      countEnabled: true,
      countThreshold: 80,
    });

    // The RVS API Key is not part of ConfigModel, so it is read back from the restore
    // entry point separately.
    const snapshot = buildSettingsCacheSnapshot(
      serialize(restored),
      "key",
      restored.rvsUrl,
      target.initializeRvsApiKey.mock.calls[0][0],
    );
    expect(parseSettingsCache(snapshot).rvsUrl).toBe("https://private-rvs.example.com:8443");
    expect(parseSettingsCache(snapshot).rvsApiKey).toBe("adm-key");
  });

  it("falls back to defaults when loading throws and still does not launch", async () => {
    const target = makeTarget();
    await bootstrapSettings(() => Promise.reject(new Error("missing backend")), target);
    expect(target.initialize).toHaveBeenCalledWith(defaultModel());
    expect(target.initializeApiKey).toHaveBeenCalledWith("");
    expect(target.initializeRvsUrl).toHaveBeenCalledWith(DEFAULT_RVS_URL);
    expect(target.initializeRvsApiKey).toHaveBeenCalledWith("");
    expect(target.initializeCacheSalt).toHaveBeenCalledWith(DEFAULT_CACHE_SALT);
  });

  it("falls back to defaults for an empty cache envelope", async () => {
    const target = makeTarget();
    await bootstrapSettings(() => Promise.resolve({}), target);
    expect(target.initialize).toHaveBeenCalledWith(defaultModel());
    expect(target.initializeApiKey).toHaveBeenCalledWith("");
    expect(target.initializeRvsUrl).toHaveBeenCalledWith(DEFAULT_RVS_URL);
    expect(target.initializeRvsApiKey).toHaveBeenCalledWith("");
    expect(target.initializeCacheSalt).toHaveBeenCalledWith(DEFAULT_CACHE_SALT);
  });

  it("缺失盐配置时按默认（添加/定时 30 分钟/不开定量）推给命令", async () => {
    const target = makeTarget();
    await bootstrapSettings(
      () =>
        Promise.resolve({
          schemaVersion: 1,
          tng: { configJson: serialize(defaultModel()), apiKey: "", rvsUrl: DEFAULT_RVS_URL },
        }),
      target,
    );
    expect(target.initializeCacheSalt).toHaveBeenCalledWith(DEFAULT_CACHE_SALT);
  });

  it("盐配置非法时回落默认并推给命令，不影响配置与 API Key 恢复", async () => {
    const target = makeTarget();
    await bootstrapSettings(
      () =>
        Promise.resolve({
          schemaVersion: 1,
          tng: {
            configJson: serialize(defaultModel()),
            apiKey: "key",
            rvsUrl: DEFAULT_RVS_URL,
            rvsApiKey: "adm-key",
            cacheSalt: { mode: "nope", timerEnabled: "yes" },
          },
        }),
      target,
    );
    expect(target.initializeCacheSalt).toHaveBeenCalledWith(DEFAULT_CACHE_SALT);
    expect(target.initializeApiKey).toHaveBeenCalledWith("key");
    expect(target.initializeRvsApiKey).toHaveBeenCalledWith("adm-key");
  });
});

describe("settings commit", () => {
  const makeDeps = (overrides: Partial<CommitDependencies> = {}): CommitDependencies => ({
    isDirty: () => false,
    serializeCurrent: () => "{}",
    currentRvsUrl: () => DEFAULT_RVS_URL,
    currentRvsApiKey: () => "",
    apiKey: () => "",
    cacheSaltSnapshot: () => DEFAULT_CACHE_SALT,
    traceRecheckSnapshot: () => DEFAULT_TRACE_RECHECK,
    attestationScheduleSnapshot: () => DEFAULT_ATTESTATION_SCHEDULE,
    markSaved: vi.fn(),
    flushCache: vi.fn().mockResolvedValue(undefined),
    getStatus: vi.fn().mockResolvedValue({ reachable: true }),
    launchTng: vi.fn().mockResolvedValue(1),
    showError: vi.fn(),
    ...overrides,
  });

  beforeEach(() => {
    resetSettingsCommitSuspension();
  });

  it("不 dirty 时只落盘，不重启", async () => {
    const deps = makeDeps();
    await createSettingsCommitter(deps).commit();

    expect(deps.flushCache).toHaveBeenCalledTimes(1);
    expect(deps.launchTng).not.toHaveBeenCalled();
    expect(deps.markSaved).not.toHaveBeenCalled();
  });

  it("dirty 时同一次提交里落盘并重启", async () => {
    const deps = makeDeps({ isDirty: () => true, currentRvsApiKey: () => "adm-key" });
    await createSettingsCommitter(deps).commit();

    expect(deps.flushCache).toHaveBeenCalledTimes(1);
    expect(deps.launchTng).toHaveBeenCalledWith("{}", DEFAULT_RVS_URL, "adm-key");
    expect(deps.markSaved).toHaveBeenCalledTimes(1);
  });

  it("tng 未运行时只落盘并重置基线", async () => {
    const deps = makeDeps({
      isDirty: () => true,
      getStatus: vi.fn().mockResolvedValue({ reachable: false }),
    });
    await createSettingsCommitter(deps).commit();

    expect(deps.flushCache).toHaveBeenCalledTimes(1);
    expect(deps.launchTng).not.toHaveBeenCalled();
    expect(deps.markSaved).toHaveBeenCalledTimes(1);
  });

  it("重启失败时报错且不重置 dirty 基线", async () => {
    const deps = makeDeps({
      isDirty: () => true,
      launchTng: vi.fn().mockRejectedValue(new Error("bind failed")),
    });
    await createSettingsCommitter(deps).commit();

    expect(deps.markSaved).not.toHaveBeenCalled();
    expect(deps.showError).toHaveBeenCalledWith(expect.stringContaining("bind failed"));
  });

  it("落盘失败时报错，且不继续重启", async () => {
    const deps = makeDeps({
      isDirty: () => true,
      flushCache: vi.fn().mockRejectedValue(new Error("disk full")),
    });
    await createSettingsCommitter(deps).commit();

    expect(deps.launchTng).not.toHaveBeenCalled();
    expect(deps.showError).toHaveBeenCalledWith(expect.stringContaining("disk full"));
  });

  it("并发两次 commit 串行执行，且只产生一次重启", async () => {
    let dirty = true;
    const deps = makeDeps({
      isDirty: () => dirty,
      markSaved: vi.fn(() => {
        dirty = false;
      }),
    });
    const committer = createSettingsCommitter(deps);

    await Promise.all([committer.commit(), committer.commit()]);

    expect(deps.flushCache).toHaveBeenCalledTimes(2);
    expect(deps.launchTng).toHaveBeenCalledTimes(1);
  });

  it("原生对话框打开期间跳过整次提交", async () => {
    const deps = makeDeps({ isDirty: () => true });
    const committer = createSettingsCommitter(deps);

    suspendSettingsCommit();
    await committer.commit();

    expect(deps.flushCache).not.toHaveBeenCalled();
    expect(deps.launchTng).not.toHaveBeenCalled();
  });

  it("waitForIdle 等待进行中的提交完成", async () => {
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const deps = makeDeps({
      isDirty: () => true,
      flushCache: vi.fn(() => gate.then(() => undefined)),
    });
    const committer = createSettingsCommitter(deps);

    const pending = committer.commit();
    let idle = false;
    const waiting = committer.waitForIdle().then(() => {
      idle = true;
    });

    await Promise.resolve();
    expect(idle).toBe(false);

    release();
    await Promise.all([pending, waiting]);
    expect(idle).toBe(true);
  });
});
