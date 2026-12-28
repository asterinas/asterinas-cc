import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import App from "./App.vue";
import { useTngConfig } from "./composables/useTngConfig";
import { useTraceRecheckConfig } from "./composables/useTraceRecheckConfig";
import { DEFAULT_TRACE_RECHECK } from "./traceRecheckConfig";
import { defaultModel } from "./formspec";
import { DEFAULT_ATTESTATION_SCHEDULE } from "./attestationSchedule";
import { resetSettingsCommitSuspension, suspendSettingsCommit } from "./dialogGuard";
const themeCss = readFileSync(resolve(process.cwd(), "src/assets/theme.css"), "utf8");

const invokeMock = vi.hoisted(() =>
  vi.fn(async (command: string) => {
    if (command === "get_status") {
      return { reachable: true, livez_ok: true, ready: false };
    }
    return undefined;
  }),
);
const windowMocks = vi.hoisted(() => ({
  onCloseRequested: vi.fn(),
  onFocusChanged: vi.fn(),
  destroy: vi.fn(),
}));
const tauriMocks = vi.hoisted(() => ({
  loadSettingsCache: vi.fn(),
  flushSettingsCache: vi.fn(),
  configureCacheSalt: vi.fn(),
  traceHistoryLatestScheduled: vi.fn(),
  removeEntryCa: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    onCloseRequested: async (handler: (event: { preventDefault: () => void }) => unknown) => {
      windowMocks.onCloseRequested(handler);
      return () => {};
    },
    onFocusChanged: async (handler: (event: { payload: boolean }) => unknown) => {
      windowMocks.onFocusChanged(handler);
      return () => {};
    },
    destroy: windowMocks.destroy,
  }),
}));

vi.mock("./tauri", () => ({
  loadSettingsCache: tauriMocks.loadSettingsCache,
  flushSettingsCache: tauriMocks.flushSettingsCache,
  configureCacheSalt: tauriMocks.configureCacheSalt,
  traceHistoryLatestScheduled: tauriMocks.traceHistoryLatestScheduled,
  removeEntryCa: tauriMocks.removeEntryCa,
}));

const globalStubs = {
  stubs: {
    "a-config-provider": { template: "<div><slot /></div>" },
    "a-layout": { template: "<section><slot /></section>" },
    "a-layout-sider": { template: "<aside><slot /></aside>" },
    "a-badge": true,
    "a-button": { template: "<button><slot /></button>" },
    "a-layout-content": { template: "<main><slot /></main>" },
    Overview: { template: "<div />" },
    InferenceView: { template: "<div />" },
    SettingsView: { template: "<div />" },
    RemoteAttestationReportView: { template: "<div>远程证明报告页面</div>" },
    CertificateManagementView: { template: "<div>证书管理页面</div>" },
  },
};

async function mountApp() {
  const wrapper = mount(App, { global: globalStubs });
  await flushPromises();
  return wrapper;
}

async function clickNav(wrapper: Awaited<ReturnType<typeof mountApp>>, label: string) {
  const buttons = wrapper.findAll(".sidebar-menu button");
  const labels = wrapper.findAll(".sidebar-menu-label").map((item) => item.text());
  await buttons[labels.indexOf(label)].trigger("click");
  await flushPromises();
}

beforeEach(() => {
  invokeMock.mockClear();
  windowMocks.onCloseRequested.mockReset();
  windowMocks.onFocusChanged.mockReset();
  windowMocks.destroy.mockReset();
  tauriMocks.loadSettingsCache.mockReset();
  tauriMocks.loadSettingsCache.mockResolvedValue(null);
  tauriMocks.flushSettingsCache.mockReset();
  tauriMocks.flushSettingsCache.mockResolvedValue(undefined);
  tauriMocks.configureCacheSalt.mockReset();
  tauriMocks.configureCacheSalt.mockResolvedValue(undefined);
  tauriMocks.traceHistoryLatestScheduled.mockReset();
  tauriMocks.traceHistoryLatestScheduled.mockResolvedValue(null);
  tauriMocks.removeEntryCa.mockReset();
  tauriMocks.removeEntryCa.mockResolvedValue(undefined);
  resetSettingsCommitSuspension();
  // Shared state is a module-level singleton: restore the baseline before each case
  // so dirty state cannot leak.
  useTngConfig().initialize(defaultModel());
  useTngConfig().initializeRvsApiKey("");
  useTraceRecheckConfig().initializeTraceRecheck({ ...DEFAULT_TRACE_RECHECK });
});

describe("客户端安全菜单", () => {
  it("在侧栏提供远程证明报告和证书管理入口", async () => {
    const wrapper = await mountApp();
    const labels = wrapper.findAll(".sidebar-menu-label").map((item) => item.text());
    expect(labels).toContain("远程证明报告");
    expect(labels).toContain("证书管理");
    await clickNav(wrapper, "远程证明报告");
    expect(wrapper.get("main").text()).toBe("远程证明报告页面");
    await clickNav(wrapper, "证书管理");
    expect(wrapper.get("main").text()).toBe("证书管理页面");
    wrapper.unmount();
  });
});

describe("App 品牌区", () => {
  it("品牌图标与中文标题一行，英文全名在下方且无截断样式", async () => {
    const wrapper = await mountApp();
    const brand = wrapper.find(".brand");
    const row = brand.find(".brand-row");
    const subtitle = brand.find(".brand-subtitle");

    expect(brand.find(".brand-mark").exists()).toBe(true);
    expect(row.text()).toContain("密态推理客户端");
    expect(row.text()).not.toContain("Trusted");
    expect(subtitle.text()).toBe("Trusted Network Gateway");
    expect(subtitle.attributes("style")).toBeUndefined();

    await wrapper.unmount();
  });

  it("品牌图标容器使用 4px 圆角", async () => {
    const wrapper = await mountApp();
    expect(themeCss).toMatch(/\.brand-mark\s*\{[^}]*border-radius:\s*4px/s);

    await wrapper.unmount();
  });
});

describe("设置提交时机", () => {
  it("离开设置视图时落盘并重启", async () => {
    const wrapper = await mountApp();
    await clickNav(wrapper, "设置");
    useTngConfig().model.value.rvsUrl = "https://changed.example.com:8443";
    invokeMock.mockClear();

    await clickNav(wrapper, "概览");

    expect(tauriMocks.flushSettingsCache).toHaveBeenCalledTimes(1);
    expect(invokeMock).toHaveBeenCalledWith("launch_tng", {
      configJson: expect.any(String),
      rvsUrl: "https://changed.example.com:8443",
      rvsApiKey: "",
    });
    wrapper.unmount();
  });

  it("离开远程证明报告视图时落盘证明服务配置", async () => {
    const wrapper = await mountApp();
    await clickNav(wrapper, "远程证明报告");
    useTraceRecheckConfig().patchTraceRecheck({
      infravsUrl: "https://proof.example.com:8443",
    });
    tauriMocks.flushSettingsCache.mockClear();

    await clickNav(wrapper, "概览");

    expect(tauriMocks.flushSettingsCache).toHaveBeenCalledTimes(1);
    const snapshot = tauriMocks.flushSettingsCache.mock.calls.at(-1)?.[0];
    expect(snapshot.tng.traceRecheck.infravsUrl).toBe("https://proof.example.com:8443");
    wrapper.unmount();
  });

  it("窗口失焦时落盘并重启", async () => {
    const wrapper = await mountApp();
    useTngConfig().rvsApiKey.value = "adm-key";
    invokeMock.mockClear();

    const onFocusChanged = windowMocks.onFocusChanged.mock.calls[0][0];
    onFocusChanged({ payload: false });
    await flushPromises();

    expect(tauriMocks.flushSettingsCache).toHaveBeenCalledTimes(1);
    expect(invokeMock).toHaveBeenCalledWith("launch_tng", {
      configJson: expect.any(String),
      rvsUrl: expect.any(String),
      rvsApiKey: "adm-key",
    });
    wrapper.unmount();
  });

  it("统一提交成功落盘后清理不再匹配入口 origin 的 CA 引用与受管文件", async () => {
    const wrapper = await mountApp();
    const model = useTngConfig().model;
    const staleId = "d".repeat(64);
    model.value.ingress.entryCa = {
      id: staleId,
      name: "old-entry.crt",
      origin: "https://old.example.com:443",
    };

    const onFocusChanged = windowMocks.onFocusChanged.mock.calls[0][0];
    onFocusChanged({ payload: false });
    await flushPromises();

    expect(tauriMocks.flushSettingsCache).toHaveBeenCalledTimes(1);
    expect(model.value.ingress.entryCa).toBeUndefined();
    expect(tauriMocks.removeEntryCa).toHaveBeenCalledWith(staleId);
    wrapper.unmount();
  });

  it("统一提交时保留与当前入口 origin 匹配的 CA 引用", async () => {
    const wrapper = await mountApp();
    const model = useTngConfig().model;
    const ca = {
      id: "e".repeat(64),
      name: "entry.crt",
      origin: "https://inference.cloud.misuan.com:443",
    };
    model.value.ingress.entryCa = ca;

    const onFocusChanged = windowMocks.onFocusChanged.mock.calls[0][0];
    onFocusChanged({ payload: false });
    await flushPromises();

    expect(tauriMocks.flushSettingsCache).toHaveBeenCalledTimes(1);
    expect(model.value.ingress.entryCa).toEqual(ca);
    expect(tauriMocks.removeEntryCa).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it("窗口重新获得焦点不提交", async () => {
    const wrapper = await mountApp();
    const onFocusChanged = windowMocks.onFocusChanged.mock.calls[0][0];

    onFocusChanged({ payload: true });
    await flushPromises();

    expect(tauriMocks.flushSettingsCache).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it("设置恢复完成前的失焦不提交", async () => {
    // While restore has not returned, memory still holds defaults and flushing would
    // overwrite the user's settings.
    let release: (value: null) => void = () => {};
    tauriMocks.loadSettingsCache.mockImplementation(
      () =>
        new Promise<null>((resolve) => {
          release = resolve;
        }),
    );
    const wrapper = mount(App, { global: globalStubs });
    await flushPromises();

    const onFocusChanged = windowMocks.onFocusChanged.mock.calls[0][0];
    onFocusChanged({ payload: false });
    await flushPromises();

    expect(tauriMocks.flushSettingsCache).not.toHaveBeenCalled();
    release(null);
    await flushPromises();
    wrapper.unmount();
  });

  it("原生对话框打开期间失焦不提交", async () => {
    const wrapper = await mountApp();
    useTngConfig().rvsApiKey.value = "adm-key";
    suspendSettingsCommit();

    const onFocusChanged = windowMocks.onFocusChanged.mock.calls[0][0];
    onFocusChanged({ payload: false });
    await flushPromises();

    expect(tauriMocks.flushSettingsCache).not.toHaveBeenCalled();
    expect(invokeMock).not.toHaveBeenCalledWith("launch_tng", expect.anything());
    wrapper.unmount();
  });

  it("关闭窗口时先等待进行中的提交，再落盘并销毁窗口", async () => {
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    tauriMocks.flushSettingsCache.mockImplementation(() => gate);

    const wrapper = await mountApp();
    useTngConfig().rvsApiKey.value = "adm-key";

    const onFocusChanged = windowMocks.onFocusChanged.mock.calls[0][0];
    onFocusChanged({ payload: false });
    await flushPromises();
    expect(tauriMocks.flushSettingsCache).toHaveBeenCalledTimes(1);

    const onCloseRequested = windowMocks.onCloseRequested.mock.calls[0][0];
    const preventDefault = vi.fn();
    const closing = onCloseRequested({ preventDefault });
    await flushPromises();

    expect(preventDefault).toHaveBeenCalled();
    expect(windowMocks.destroy).not.toHaveBeenCalled();

    release();
    await closing;
    await flushPromises();

    expect(windowMocks.destroy).toHaveBeenCalledTimes(1);
    // 关闭时的快照必须带上定期对比配置，默认停用。
    const snapshot = tauriMocks.flushSettingsCache.mock.calls.at(-1)?.[0];
    expect(snapshot.tng.attestationSchedule).toEqual(DEFAULT_ATTESTATION_SCHEDULE);
    wrapper.unmount();
  });
});
