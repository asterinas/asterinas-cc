import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { readFileSync } from "node:fs";
import { Alert, Button, Card, Tooltip } from "ant-design-vue";
import Overview from "./Overview.vue";

const tauriMocks = vi.hoisted(() => ({
  launchTng: vi.fn(),
  getStatus: vi.fn(),
  getOutput: vi.fn(async () => []),
  tngBinaryStatus: vi.fn(),
  pickRemoteAttestationReportPath: vi.fn(),
  exportRemoteAttestationReport: vi.fn(),
}));

vi.mock("../tauri", () => tauriMocks);

const ingressKeys = {
  servers: [{ server_public_key: "key", server_attestation: "jwt" }],
};

const statusReport = {
  reachable: true,
  livez_ok: true,
  ready: true,
  status_json: ["ingress"],
  ingress_ids: ["ingress-1"],
  ingress_keys: ingressKeys,
  ingress_keys_error: null,
  process_error: null,
  error: null,
};

const globalComponents = {
  components: {
    "a-alert": Alert,
    "a-button": Button,
    "a-card": Card,
    "a-tooltip": Tooltip,
  },
};

const binaryReady = {
  state: "ready",
  path: "/data/app/tng/tng",
  expected: { version: "2.9.0", branch: null, commit: null },
  actual: { version: "2.9.0", branch: null, commit: null },
  reason: null,
};
const binaryNotInstalled = {
  ...binaryReady,
  state: "notInstalled",
  actual: null,
};
const binaryInvalid = {
  ...binaryReady,
  state: "invalid",
  actual: { version: "2.8.0", branch: null, commit: null },
  reason: "版本: 期望 2.9.0，实际 2.8.0",
};
const notRunningReport = { ...statusReport, livez_ok: false, ready: false, status_json: null };

describe("Overview layout", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    tauriMocks.getOutput.mockResolvedValue([]);
    tauriMocks.getStatus.mockResolvedValue(statusReport);
    tauriMocks.tngBinaryStatus.mockResolvedValue(binaryReady);
  });

  it("lets overview debug panels grow with the available window height", async () => {
    const wrapper = mount(Overview, { global: globalComponents });
    await flushPromises();

    const logs = wrapper.findAll(".overview-log");
    expect(logs).toHaveLength(2);
    for (const log of logs) {
      expect(log.attributes("style")).not.toContain("max-height");
    }

    const themeCss = readFileSync("src/assets/theme.css", "utf8");
    expect(themeCss).toContain(".overview-shell,\n.inference-shell {");
    expect(themeCss).toContain("height: calc(100vh - 32px)");
    expect(themeCss).toContain(".overview-shell .ingress-debug-grid {\n  flex: 1;");
    expect(themeCss).toContain(".overview-shell .overview-log {\n  flex: 1;\n  max-height: none;");
    wrapper.unmount();
  });

  it("远程证明卡片不再提供导出报告按钮", async () => {
    const wrapper = mount(Overview, { global: globalComponents });
    await flushPromises();

    expect(wrapper.find('[aria-label="导出远程证明报告"]').exists()).toBe(false);
    expect(wrapper.text()).not.toContain("导出报告");
    wrapper.unmount();
  });
});

describe("Overview TNG binary gating", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    tauriMocks.getOutput.mockResolvedValue([]);
    tauriMocks.getStatus.mockResolvedValue(notRunningReport);
    tauriMocks.tngBinaryStatus.mockResolvedValue(binaryReady);
  });

  function buttonByText(wrapper: ReturnType<typeof mount>, text: string) {
    // ant-design-vue 会在两个汉字的按钮文字间插入空格（"启 动"），比较前统一去空白。
    return wrapper.findAll("button").find((button) => button.text().replace(/\s+/g, "") === text);
  }

  it("未安装时禁用启动并引导到设置", async () => {
    tauriMocks.tngBinaryStatus.mockResolvedValue(binaryNotInstalled);
    const wrapper = mount(Overview, { global: globalComponents });
    await flushPromises();

    expect(buttonByText(wrapper, "启动")!.attributes("disabled")).toBeDefined();
    expect(wrapper.text()).toContain("尚未提供 TNG 二进制");
    expect(wrapper.text()).toContain("前往设置");
    wrapper.unmount();
  });

  it("校验失败时禁用启动并说明原因", async () => {
    tauriMocks.tngBinaryStatus.mockResolvedValue(binaryInvalid);
    const wrapper = mount(Overview, { global: globalComponents });
    await flushPromises();

    expect(buttonByText(wrapper, "启动")!.attributes("disabled")).toBeDefined();
    expect(wrapper.text()).toContain("TNG 二进制校验失败");
    expect(wrapper.text()).toContain("期望 2.9.0，实际 2.8.0");
    wrapper.unmount();
  });

  it("可用时启动控件可交互且无二进制引导", async () => {
    const wrapper = mount(Overview, { global: globalComponents });
    await flushPromises();

    expect(buttonByText(wrapper, "启动")!.attributes("disabled")).toBeUndefined();
    expect(wrapper.text()).not.toContain("尚未提供 TNG 二进制");
    expect(wrapper.text()).not.toContain("TNG 二进制校验失败");
    wrapper.unmount();
  });

  it("运行中二进制不可用时停止控件仍可用", async () => {
    tauriMocks.getStatus.mockResolvedValue(statusReport);
    tauriMocks.tngBinaryStatus.mockResolvedValue(binaryInvalid);
    const wrapper = mount(Overview, { global: globalComponents });
    await flushPromises();

    const stop = buttonByText(wrapper, "停止");
    expect(stop).toBeDefined();
    expect(stop!.attributes("disabled")).toBeUndefined();
    wrapper.unmount();
  });
});
