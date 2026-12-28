import { beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { flushPromises, mount } from "@vue/test-utils";
import { nextTick } from "vue";
import {
  Alert,
  Button,
  Card,
  Checkbox,
  Descriptions,
  DescriptionsItem,
  Form,
  Input,
  InputGroup,
  InputNumber,
  InputPassword,
  Modal,
  RadioButton,
  RadioGroup,
  Select,
  Space,
  Switch,
  TabPane,
  Tabs,
  Tag,
  Textarea,
  Tooltip,
} from "ant-design-vue";
import SettingsView from "./SettingsView.vue";
import EntryEditor from "../components/EntryEditor.vue";
import {
  DEFAULT_HTTP_PROXY_DOMAIN,
  DEFAULT_RVS_URL,
  DOMAIN_PLACEHOLDER,
  OPTIONAL_PORT_PLACEHOLDER,
  defaultModel,
} from "../formspec";
import { serialize } from "../configmodel";
import { useTngConfig } from "../composables/useTngConfig";
import { useInferenceConfig } from "../composables/useInferenceConfig";
import { useCacheSaltConfig } from "../composables/useCacheSaltConfig";
import { useTraceRecheckConfig } from "../composables/useTraceRecheckConfig";
import { DEFAULT_CACHE_SALT } from "../cacheSaltConfig";
import { DEFAULT_TRACE_RECHECK } from "../traceRecheckConfig";

const messageMocks = vi.hoisted(() => ({
  success: vi.fn(),
  error: vi.fn(),
  warning: vi.fn(),
}));

vi.mock("ant-design-vue", async () => {
  const actual = await vi.importActual<typeof import("ant-design-vue")>("ant-design-vue");
  return { ...actual, message: messageMocks };
});

const tauriMocks = vi.hoisted(() => ({
  appInfo: vi.fn(),
  tngBinaryStatus: vi.fn(),
  selectTngBinary: vi.fn(),
  getCallLogCleanupSettings: vi.fn(),
  saveCallLogCleanupSettings: vi.fn(),
  openDataDirectory: vi.fn(),
  configureCacheSalt: vi.fn(),
  currentCacheSalt: vi.fn(),
  setCacheSaltValue: vi.fn(),
  exportConfig: vi.fn(),
  exportTngLog: vi.fn(),
  getStatus: vi.fn(),
  getOutput: vi.fn(),
  importConfig: vi.fn(),
  removeEntryCa: vi.fn(),
  pickExportPath: vi.fn(),
  pickImportPath: vi.fn(),
  pickLogPath: vi.fn(),
  pickTraceBundlePath: vi.fn(),
  traceBegin: vi.fn(),
  traceProbe: vi.fn(),
  traceReport: vi.fn(),
  traceInspectBundle: vi.fn(),
  flushSettingsCache: vi.fn(),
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

const notRunningReport = { ...statusReport, livez_ok: false, ready: false, status_json: null };

const binaryPath = "/data/app/tng/tng";
const notInstalledStatus = {
  state: "notInstalled",
  path: binaryPath,
  expected: { version: "2.9.0", branch: null, commit: null },
  actual: null,
  reason: null,
};
const readyStatus = {
  state: "ready",
  path: binaryPath,
  expected: { version: "2.9.0", branch: null, commit: null },
  actual: { version: "2.9.0", branch: "fix-x", commit: "2ae1768" },
  reason: null,
};
const invalidStatus = {
  state: "invalid",
  path: binaryPath,
  expected: { version: "2.9.0", branch: null, commit: null },
  actual: { version: "2.8.0", branch: null, commit: null },
  reason: "版本: 期望 2.9.0，实际 2.8.0",
};

const globalComponents = {
  components: {
    "a-alert": Alert,
    "a-button": Button,
    "a-card": Card,
    "a-checkbox": Checkbox,
    "a-descriptions": Descriptions,
    "a-descriptions-item": DescriptionsItem,
    "a-form": Form,
    "a-form-item": Form.Item,
    "a-input": Input,
    "a-input-group": InputGroup,
    "a-input-number": InputNumber,
    "a-input-password": InputPassword,
    "a-modal": Modal,
    "a-radio-button": RadioButton,
    "a-radio-group": RadioGroup,
    "a-select": Select,
    "a-space": Space,
    "a-switch": Switch,
    "a-tab-pane": TabPane,
    "a-tabs": Tabs,
    "a-tag": Tag,
    "a-textarea": Textarea,
    "a-tooltip": Tooltip,
  },
};

const { model, markSaved } = useTngConfig();
const { cacheSalt } = useCacheSaltConfig();
const { traceRecheck } = useTraceRecheckConfig();

async function mountView() {
  const wrapper = mount(SettingsView, { global: globalComponents });
  await flushPromises();
  return wrapper;
}

function buttonByText(wrapper: ReturnType<typeof mount>, text: string) {
  return wrapper.findAll("button").find((button) => button.text().includes(text));
}

/** 设置页 TNG Gateway 区域的第一张状态卡（运行状态）。 */
function runtimeCard(wrapper: ReturnType<typeof mount>) {
  return wrapper.get(".gateway-status-strip").findAll(".ingress-card")[0];
}

function expectButtonEnabled(button: ReturnType<typeof buttonByText>) {
  expect(button).toBeDefined();
  expect(button!.attributes("disabled")).toBeUndefined();
}

beforeEach(() => {
  vi.clearAllMocks();
  model.value = defaultModel();
  markSaved();
  useInferenceConfig().initializeApiKey("");
  cacheSalt.value = { ...DEFAULT_CACHE_SALT };
  traceRecheck.value = { ...DEFAULT_TRACE_RECHECK };
  tauriMocks.appInfo.mockResolvedValue({ version: "0.0.0-test", os: "Linux" });
  tauriMocks.tngBinaryStatus.mockResolvedValue(notInstalledStatus);
  tauriMocks.getCallLogCleanupSettings.mockResolvedValue({ enabled: true, retentionDays: 30 });
  tauriMocks.saveCallLogCleanupSettings.mockResolvedValue(undefined);
  tauriMocks.getStatus.mockResolvedValue(statusReport);
  tauriMocks.getOutput.mockResolvedValue([]);
  tauriMocks.removeEntryCa.mockResolvedValue(undefined);
  tauriMocks.configureCacheSalt.mockResolvedValue(undefined);
  tauriMocks.setCacheSaltValue.mockResolvedValue(undefined);
  tauriMocks.currentCacheSalt.mockResolvedValue(null);
  tauriMocks.flushSettingsCache.mockResolvedValue(undefined);
});

async function unlockConfig(wrapper: ReturnType<typeof mount>) {
  await wrapper.get('[aria-label="锁定可信服务配置"]').trigger("click");
  await nextTick();
}

async function selectSaltMode(wrapper: ReturnType<typeof mount>, mode: string) {
  const group = wrapper.find('[data-test="salt-mode"]');
  const radio = group
    .findAll('input[type="radio"]')
    .find((item) => (item.element as HTMLInputElement).value === mode);
  expect(radio).toBeDefined();
  await radio!.setValue();
  await flushPromises();
}

describe("SettingsView TNG 配置布局与默认值", () => {
  it("修改日志保留天数时先确认，取消恢复原值", async () => {
    const wrapper = await mountView();
    await selectSaltMode(wrapper, "ignore");
    const card = wrapper.get('[data-test="inference-card"]');
    const input = card.get('[aria-label="客户端调用日志保存时间"]');
    expect((input.element as HTMLInputElement).value).toBe("30");
    expect(card.find('[data-test="save-call-log-retention"]').exists()).toBe(false);
    expect(card.text()).not.toContain("至少保留 7 天");

    await input.setValue("7");
    expect(tauriMocks.saveCallLogCleanupSettings).not.toHaveBeenCalled();
    await input.trigger("blur");
    const modal = wrapper.getComponent(Modal);
    expect(modal.props("open")).toBe(true);
    expect(modal.text()).toContain("分批删除");
    expect(tauriMocks.saveCallLogCleanupSettings).not.toHaveBeenCalled();
    await modal.get(".ant-modal-footer button:not(.ant-btn-primary)").trigger("click");
    expect((input.element as HTMLInputElement).value).toBe("30");

    await input.setValue("7");
    await input.trigger("keydown", { key: "Enter", which: 13 });
    expect(modal.props("open")).toBe(true);
    await modal.get(".ant-modal-footer .ant-btn-primary").trigger("click");
    await flushPromises();

    expect(tauriMocks.saveCallLogCleanupSettings).toHaveBeenCalledTimes(1);
    expect(tauriMocks.saveCallLogCleanupSettings).toHaveBeenCalledWith({
      enabled: true,
      retentionDays: 7,
    });
    expect(modal.props("open")).toBe(false);
    expect((input.element as HTMLInputElement).value).toBe("7");
    wrapper.unmount();
  });

  it("无文字清理开关可以在开启弹窗修改天数，确认后才生效", async () => {
    const wrapper = await mountView();
    const card = wrapper.get('[data-test="inference-card"]');
    const toggle = card.get('[aria-label="客户端调用日志清理"]');

    await toggle.trigger("click");
    const modal = wrapper.getComponent(Modal);
    expect(modal.props("open")).toBe(true);
    expect(modal.text()).toContain("停止自动清理");
    expect(toggle.attributes("aria-checked")).toBe("true");
    expect(tauriMocks.saveCallLogCleanupSettings).not.toHaveBeenCalled();
    await modal.get(".ant-modal-footer .ant-btn-primary").trigger("click");
    await flushPromises();
    expect(toggle.attributes("aria-checked")).toBe("false");
    expect(card.find('[aria-label="客户端调用日志保存时间"]').exists()).toBe(false);
    expect(tauriMocks.saveCallLogCleanupSettings).toHaveBeenLastCalledWith({
      enabled: false,
      retentionDays: 30,
    });

    await toggle.trigger("click");
    const daysInput = modal.get('[aria-label="日志保留天数"]');
    const confirm = modal.get(".ant-modal-footer .ant-btn-primary");
    expect((daysInput.element as HTMLInputElement).value).toBe("30");
    expect(modal.text()).toContain("保留 30 天");
    await daysInput.setValue("");
    expect(confirm.attributes("disabled")).toBeDefined();
    await daysInput.setValue("6");
    expect(confirm.attributes("disabled")).toBeDefined();
    await daysInput.setValue("14");
    expect(modal.text()).toContain("保留 14 天");
    expect(confirm.attributes("disabled")).toBeUndefined();
    expect(tauriMocks.saveCallLogCleanupSettings).toHaveBeenCalledTimes(1);
    await confirm.trigger("click");
    await flushPromises();

    const input = card.get('[aria-label="客户端调用日志保存时间"]');
    expect((input.element as HTMLInputElement).value).toBe("14");
    expect(tauriMocks.saveCallLogCleanupSettings).toHaveBeenLastCalledWith({
      enabled: true,
      retentionDays: 14,
    });
    expect(toggle.text()).toBe("");
    wrapper.unmount();
  });

  it("从客户端信息打开数据目录，无需解锁配置", async () => {
    tauriMocks.openDataDirectory.mockResolvedValueOnce(undefined);
    const wrapper = await mountView();

    const openButton = buttonByText(wrapper, "打开数据目录");
    expectButtonEnabled(openButton);
    await openButton!.trigger("click");
    await flushPromises();

    expect(tauriMocks.openDataDirectory).toHaveBeenCalledTimes(1);
    wrapper.unmount();
  });

  it("二进制未安装时运行状态卡改显未安装并给出选择入口", async () => {
    tauriMocks.getStatus.mockResolvedValue(notRunningReport);
    tauriMocks.tngBinaryStatus.mockResolvedValue(notInstalledStatus);
    const wrapper = await mountView();
    const card = runtimeCard(wrapper);

    expect(card.text()).toContain("未安装 TNG 二进制");
    const selectButton = card.findAll("button").find((b) => b.text().includes("选择二进制"));
    expect(selectButton).toBeDefined();
    expect(selectButton!.attributes("disabled")).toBeUndefined();
    // 不再存在独立的 TNG 运行时卡片。
    expect(wrapper.find(".tng-runtime-card").exists()).toBe(false);
    wrapper.unmount();
  });

  it("二进制校验失败时运行状态卡展示期望与实际", async () => {
    tauriMocks.getStatus.mockResolvedValue(notRunningReport);
    tauriMocks.tngBinaryStatus.mockResolvedValue(invalidStatus);
    const wrapper = await mountView();
    const card = runtimeCard(wrapper);

    expect(card.text()).toContain("二进制校验失败");
    expect(card.text()).toContain("期望 2.9.0，实际 2.8.0");
    wrapper.unmount();
  });

  it("二进制可用时运行状态卡呈现运行状态且仍可选择二进制", async () => {
    tauriMocks.tngBinaryStatus.mockResolvedValue(readyStatus);
    const wrapper = await mountView();
    const card = runtimeCard(wrapper);

    expect(card.text()).not.toContain("未安装 TNG 二进制");
    expect(card.text()).not.toContain("二进制校验失败");
    expect(card.findAll("button").some((b) => b.text().includes("选择二进制"))).toBe(true);
    wrapper.unmount();
  });

  it("选择二进制后运行状态卡不再显示未安装", async () => {
    tauriMocks.getStatus.mockResolvedValue(notRunningReport);
    tauriMocks.tngBinaryStatus.mockResolvedValue(notInstalledStatus);
    tauriMocks.selectTngBinary.mockResolvedValueOnce(readyStatus);
    const wrapper = await mountView();
    expect(runtimeCard(wrapper).text()).toContain("未安装 TNG 二进制");

    const selectButton = runtimeCard(wrapper)
      .findAll("button")
      .find((b) => b.text().includes("选择二进制"));
    await selectButton!.trigger("click");
    await flushPromises();

    expect(tauriMocks.selectTngBinary).toHaveBeenCalledTimes(1);
    expect(runtimeCard(wrapper).text()).not.toContain("未安装 TNG 二进制");
    wrapper.unmount();
  });

  it("导出日志按钮位于 TNG Gateway 标题栏右侧", async () => {
    const wrapper = await mountView();
    const gateway = wrapper.get(".gateway-settings-card");

    const exportButton = gateway.findAll("button").find((b) => b.text().includes("导出日志"));
    expect(exportButton).toBeDefined();
    // 标题栏 extra 区域内的按钮，不再位于卡片内容区的动作行。
    expect(exportButton!.element.closest(".ant-card-head")).not.toBeNull();
    expect(wrapper.find(".gateway-actions").exists()).toBe(false);
    wrapper.unmount();
  });

  it("客户端信息卡仍恰好包含客户端版本与操作系统", async () => {
    const wrapper = await mountView();
    const labels = wrapper
      .get(".client-info-card")
      .findAll(".ant-descriptions-item-label")
      .map((item) => item.text());

    expect(labels).toEqual(["客户端版本", "操作系统"]);
    wrapper.unmount();
  });

  it("设置页不提供单独的外部 CFCA 选择", async () => {
    const wrapper = await mountView();
    await wrapper.get('[aria-label="锁定可信服务配置"]').trigger("click");
    expect(wrapper.find('[data-test="external-cfca"]').exists()).toBe(false);
    wrapper.unmount();
  });

  it("仅渲染一个入口配置，默认使用中文域名代理和常用默认值", async () => {
    const wrapper = await mountView();

    expect(wrapper.findAllComponents(EntryEditor)).toHaveLength(1);
    expect(model.value.ingress.mode).toBe("http_proxy");
    expect((model.value.ingress.fields.dst_filters as { domain: string }).domain).toBe(
      DEFAULT_HTTP_PROXY_DOMAIN,
    );
    expect((model.value.ingress.fields.dst_filters as { port: number }).port).toBe(443);
    expect(model.value.rvsUrl).toBe(DEFAULT_RVS_URL);

    const select = wrapper.getComponent(Select);
    expect(select.props("options")).toEqual([
      { value: "mapping", label: "端点映射" },
      { value: "http_proxy", label: "域名代理" },
    ]);
    expect(select.props("value")).toBe("http_proxy");
    expect(
      (wrapper.find('input[placeholder^="如 https://"]').element as HTMLInputElement).value,
    ).toBe(DEFAULT_HTTP_PROXY_DOMAIN);
    expect(
      (wrapper.find('input[placeholder="端口（可留空）"]').element as HTMLInputElement).value,
    ).toBe("443");

    expect(wrapper.text()).not.toContain("添加 ingress");
    expect(wrapper.text()).not.toContain("新增 ingress");
    expect(wrapper.findAll(".ant-card-head-title").map((item) => item.text())).not.toContain(
      "add_ingress",
    );
    wrapper.unmount();
  });

  it("默认锁定开启，禁用全部 TNG 配置编辑控件", async () => {
    const wrapper = await mountView();
    const lock = wrapper.find('[aria-label="锁定可信服务配置"]');
    const remoteAttestation = wrapper.find('[aria-label="远程证明"]');
    const outwardBinding = wrapper.find('[aria-label="反代对外绑定"]');
    const domain = wrapper.find('input[placeholder^="如 https://"]');
    const remotePort = wrapper.find('input[placeholder="端口（可留空）"]');
    const outwardPort = wrapper.find('input[placeholder="端口（必填）"]');
    const rvsUrl = wrapper.find('[data-test="rvs-host"]');
    const rvsApiKey = wrapper.find('input[placeholder="请输入 RVS API Key"]');
    const rawJson = wrapper.find("textarea.json-editor");
    const applyRaw = buttonByText(wrapper, "应用回填表单");

    expect(lock.classes()).toContain("ant-switch-checked");
    expect(remoteAttestation.classes()).toContain("ant-switch-disabled");
    expect(outwardBinding.classes()).toContain("ant-switch-disabled");
    expect(wrapper.getComponent(Select).props("disabled")).toBe(true);
    expect((domain.element as HTMLInputElement).disabled).toBe(true);
    expect((remotePort.element as HTMLInputElement).disabled).toBe(true);
    expect((outwardPort.element as HTMLInputElement).disabled).toBe(true);
    expect((rvsUrl.element as HTMLInputElement).disabled).toBe(true);
    expect((rvsApiKey.element as HTMLInputElement).disabled).toBe(true);
    expect((rawJson.element as HTMLTextAreaElement).disabled).toBe(true);
    expect(applyRaw!.attributes("disabled")).toBeDefined();
    wrapper.unmount();
  });

  it("关闭锁定后全部 TNG 配置编辑控件恢复可交互", async () => {
    const wrapper = await mountView();
    const lock = wrapper.find('[aria-label="锁定可信服务配置"]');

    await lock.trigger("click");
    await nextTick();

    const remoteAttestation = wrapper.find('[aria-label="远程证明"]');
    const outwardBinding = wrapper.find('[aria-label="反代对外绑定"]');
    const domain = wrapper.find('input[placeholder^="如 https://"]');
    const remotePort = wrapper.find('input[placeholder="端口（可留空）"]');
    const outwardPort = wrapper.find('input[placeholder="端口（必填）"]');
    const rvsUrl = wrapper.find('[data-test="rvs-host"]');
    const rvsApiKey = wrapper.find('input[placeholder="请输入 RVS API Key"]');
    const rawJson = wrapper.find("textarea.json-editor");
    const applyRaw = buttonByText(wrapper, "应用回填表单");

    expect(remoteAttestation.classes()).not.toContain("ant-switch-disabled");
    expect(outwardBinding.classes()).not.toContain("ant-switch-disabled");
    expect(wrapper.getComponent(Select).props("disabled")).toBe(false);
    expect((domain.element as HTMLInputElement).disabled).toBe(false);
    expect((remotePort.element as HTMLInputElement).disabled).toBe(false);
    expect((outwardPort.element as HTMLInputElement).disabled).toBe(false);
    expect((rvsUrl.element as HTMLInputElement).disabled).toBe(false);
    expect((rvsApiKey.element as HTMLInputElement).disabled).toBe(false);
    expect((rawJson.element as HTMLTextAreaElement).disabled).toBe(false);
    expect(applyRaw!.attributes("disabled")).toBeUndefined();
    wrapper.unmount();
  });

  it("关闭远程证明后参考值服务子分区仍然渲染，且已填值留在模型中", async () => {
    const wrapper = await mountView();
    await wrapper.get('[aria-label="锁定可信服务配置"]').trigger("click");
    await nextTick();

    const { rvsApiKey } = useTngConfig();
    rvsApiKey.value = "adm-kept";
    expect(wrapper.find('input[placeholder="请输入 RVS API Key"]').exists()).toBe(true);

    await wrapper.get('[aria-label="远程证明"]').trigger("click");
    await nextTick();

    // 关闭远程证明不再隐藏子分区：地址与 Key 仍会被保存，隐藏会让人以为值丢了。
    expect(wrapper.text()).toContain("参考值服务配置");
    expect(wrapper.find('input[placeholder="请输入 RVS API Key"]').exists()).toBe(true);
    expect(rvsApiKey.value).toBe("adm-kept");
    wrapper.unmount();
  });

  it("可信服务配置大框内是可信网关与参考值服务两个子分区", async () => {
    const wrapper = await mountView();
    const outer = wrapper.get('[data-test="trusted-service-block"]');
    const tngBlock = outer.get('[data-test="tng-config-block"]');
    const rvsBlock = outer.get('[data-test="rvs-config-block"]');

    expect(outer.text()).toContain("可信服务配置");
    expect(tngBlock.text()).toContain("可信网关配置");
    expect(rvsBlock.text()).toContain("参考值服务配置");
    // 说明 RVS 配置不只服务 TNG。
    expect(rvsBlock.text()).toContain("远程证明报告页");
    // 两个子分区同属外层大框，且 RVS 不在网关子分区内部。
    expect(outer.findAll(".settings-subblock")).toHaveLength(2);
    expect(tngBlock.find('[data-test="rvs-config-block"]').exists()).toBe(false);
    wrapper.unmount();
  });

  it("两个子分区的域名端口控件结构、宽度与占位文案一致", async () => {
    const wrapper = await mountView();
    const tngBlock = wrapper.get('[data-test="tng-config-block"]');
    const rvsBlock = wrapper.get('[data-test="rvs-config-block"]');

    for (const block of [tngBlock, rvsBlock]) {
      const group = block.get(".ant-input-group-compact");
      expect(group.findAll("input")).toHaveLength(2);
      expect(group.get(`input[placeholder="${DOMAIN_PLACEHOLDER}"]`).attributes("style")).toContain(
        "calc(100% - 112px)",
      );
      expect(
        group
          .get(`input[placeholder="${OPTIONAL_PORT_PLACEHOLDER}"]`)
          .element.parentElement?.getAttribute("style"),
      ).toContain("width: 112px");
    }

    // 远端类型与远端字段分属两个表单项，不再挤在同一横排。
    const selectItem = tngBlock
      .findAll(".ant-form-item")
      .find((item) => item.text().includes("远端类型"));
    const remoteItem = tngBlock
      .findAll(".ant-form-item")
      .find((item) => item.text().includes("远端域名端口"));
    expect(selectItem).toBeDefined();
    expect(remoteItem).toBeDefined();
    expect(selectItem!.element.contains(remoteItem!.element)).toBe(false);
    expect(remoteItem!.element.contains(selectItem!.element)).toBe(false);
    wrapper.unmount();
  });

  it("配置锁定开启时显示可见说明，解锁后隐藏", async () => {
    const wrapper = await mountView();
    expect(wrapper.find('[data-test="settings-lock-hint"]').text()).toContain("关闭");

    await wrapper.get('[aria-label="锁定可信服务配置"]').trigger("click");
    await nextTick();
    expect(wrapper.find('[data-test="settings-lock-hint"]').exists()).toBe(false);
    wrapper.unmount();
  });

  it("配置锁定 toggle 只出现在外层大框标题行", async () => {
    const wrapper = await mountView();
    const outer = wrapper.get('[data-test="trusted-service-block"]');
    const lock = outer.find('[aria-label="锁定可信服务配置"]');

    expect(lock.exists()).toBe(true);
    expect(lock.element.closest(".ant-card-head")).not.toBeNull();
    expect(
      outer.get('[data-test="tng-config-block"]').find('[aria-label="锁定可信服务配置"]').exists(),
    ).toBe(false);
    expect(
      outer.get('[data-test="rvs-config-block"]').find('[aria-label="锁定可信服务配置"]').exists(),
    ).toBe(false);
    expect(wrapper.findAll('[aria-label="锁定可信服务配置"]')).toHaveLength(1);
    wrapper.unmount();
  });

  it("远程证明开关位于可信网关子分区标题行并切换 no_ra", async () => {
    const wrapper = await mountView();
    await wrapper.get('[aria-label="锁定可信服务配置"]').trigger("click");
    await nextTick();

    const tngBlock = wrapper.get('[data-test="tng-config-block"]');
    const raSwitch = tngBlock.find('[aria-label="远程证明"]');
    expect(raSwitch.element.closest(".ant-card-head")).not.toBeNull();
    expect(model.value.ingress.no_ra).toBe(false);

    await raSwitch.trigger("click");
    await nextTick();

    expect(model.value.ingress.no_ra).toBe(true);
    const serialized = JSON.parse(serialize(model.value)) as {
      add_ingress: Array<{ no_ra?: boolean; verify?: unknown }>;
    };
    expect(serialized.add_ingress[0].no_ra).toBe(true);
    expect(serialized.add_ingress[0].verify).toBeUndefined();
    wrapper.unmount();
  });

  it("锁定时禁用导入但导出可用，解锁后导入恢复可用，且锁定状态不写入 JSON", async () => {
    const wrapper = await mountView();
    const importButton = buttonByText(wrapper, "导入 JSON")!;
    const exportButton = buttonByText(wrapper, "导出 JSON")!;
    expect(importButton.attributes("disabled")).toBeDefined();
    expectButtonEnabled(exportButton);

    tauriMocks.pickExportPath.mockResolvedValue("/tmp/tng-config.json");
    tauriMocks.exportConfig.mockResolvedValue(undefined);
    await exportButton.trigger("click");
    await flushPromises();

    expect(tauriMocks.exportConfig).toHaveBeenCalledTimes(1);
    const exportedJson = tauriMocks.exportConfig.mock.calls[0][1] as string;
    const exported = JSON.parse(exportedJson) as Record<string, unknown>;
    expect(Array.isArray(exported.add_ingress)).toBe(true);
    expect(exported.add_ingress).toHaveLength(1);
    expect(exported.configLocked).toBeUndefined();

    await unlockConfig(wrapper);
    expectButtonEnabled(buttonByText(wrapper, "导入 JSON"));
    wrapper.unmount();
  });

  it("锁定开启时导入按钮禁用且不会触发导入", async () => {
    const before = serialize(model.value);
    const wrapper = await mountView();
    const importButton = buttonByText(wrapper, "导入 JSON")!;
    expect(importButton.attributes("disabled")).toBeDefined();

    await importButton.trigger("click");
    await flushPromises();

    expect(tauriMocks.pickImportPath).not.toHaveBeenCalled();
    expect(serialize(model.value)).toBe(before);
    wrapper.unmount();
  });

  it("导入导出按钮位于原始 JSON 选项卡内，不在标题行或结构化选项卡", async () => {
    const wrapper = await mountView();
    const outer = wrapper.get('[data-test="trusted-service-block"]');
    const importButton = buttonByText(wrapper, "导入 JSON")!;
    const exportButton = buttonByText(wrapper, "导出 JSON")!;

    for (const button of [importButton, exportButton]) {
      const pane = button.element.closest(".ant-tabs-tabpane");
      expect(pane).not.toBeNull();
      // 与原始 JSON 编辑区同区，而不是结构化表单那一页。
      expect(pane!.querySelector("textarea.json-editor")).not.toBeNull();
      // 不在分区标题行。
      expect(button.element.closest(".ant-card-head")).toBeNull();
    }

    // 标题行只剩配置锁定 toggle。
    expect(outer.get(".ant-card-head").text()).not.toContain("导入 JSON");
    expect(outer.get(".ant-card-head").text()).not.toContain("导出 JSON");
    wrapper.unmount();
  });

  it("解锁后导入多条 ingress 仅保留第一条，并忽略文件中的 RVS 地址", async () => {
    const before = "https://current-rvs.example.com:8443";
    model.value.rvsUrl = before;
    markSaved();
    const wrapper = await mountView();
    await unlockConfig(wrapper);
    const importedJson = JSON.stringify({
      client_rvs_url: "https://private-rvs.example.com:8443",
      add_ingress: [
        {
          mapping: {
            rules: [{ in: {}, out: { host: "10.0.0.8", port: 8443 } }],
          },
          verify: {},
          client_outward: { host: "127.0.0.1", port: 9443 },
        },
        {
          http_proxy: {
            proxy_listen: {},
            dst_filters: [{ domain: "second.example.com", port: 443 }],
          },
          no_ra: true,
          client_outward: { host: "127.0.0.1", port: 9443 },
        },
      ],
    });
    tauriMocks.pickImportPath.mockResolvedValue("/tmp/import.json");
    tauriMocks.importConfig.mockResolvedValue(importedJson);

    await buttonByText(wrapper, "导入 JSON")!.trigger("click");
    await flushPromises();

    expect(model.value.ingress.mode).toBe("mapping");
    expect(
      (
        model.value.ingress.fields.rules as Array<{
          out: { host: string; port: number };
        }>
      )[0].out,
    ).toEqual({ host: "10.0.0.8", port: 8443 });
    expect(model.value.ingress.no_ra).toBe(false);
    // client_rvs_url 不属于 TNG 配置 JSON：忽略该字段，参考值服务地址保持当前值。
    expect(model.value.rvsUrl).toBe(before);
    expect(messageMocks.warning).toHaveBeenCalledWith(
      expect.stringContaining("已丢弃 add_ingress[1]"),
    );
    expect(messageMocks.warning).toHaveBeenCalledWith(expect.stringContaining("client_rvs_url"));
    wrapper.unmount();
  });

  it("导入 JSON 丢弃旧入口 CA 引用时清理受管文件", async () => {
    const oldId = "d".repeat(64);
    model.value.ingress.entryCa = {
      id: oldId,
      name: "old.crt",
      origin: "https://inference.cloud.misuan.com:443",
    };
    markSaved();
    const wrapper = await mountView();
    await unlockConfig(wrapper);
    tauriMocks.pickImportPath.mockResolvedValue("/tmp/import.json");
    tauriMocks.importConfig.mockResolvedValue(serialize(defaultModel()));

    await buttonByText(wrapper, "导入 JSON")!.trigger("click");
    await flushPromises();

    expect(model.value.ingress.entryCa).toBeUndefined();
    expect(tauriMocks.removeEntryCa).toHaveBeenCalledWith(oldId);
    wrapper.unmount();
  });

  it("导入 JSON 保留同一入口 CA 引用时不清理受管文件", async () => {
    const keptId = "f".repeat(64);
    model.value.ingress.entryCa = {
      id: keptId,
      name: "kept.crt",
      origin: "https://inference.cloud.misuan.com:443",
    };
    markSaved();
    const wrapper = await mountView();
    await unlockConfig(wrapper);
    tauriMocks.pickImportPath.mockResolvedValue("/tmp/import.json");
    tauriMocks.importConfig.mockResolvedValue(serialize(model.value));

    await buttonByText(wrapper, "导入 JSON")!.trigger("click");
    await flushPromises();

    expect(model.value.ingress.entryCa?.id).toBe(keptId);
    expect(tauriMocks.removeEntryCa).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it("应用原始 JSON 回填丢弃旧入口 CA 引用时清理受管文件", async () => {
    const oldId = "d".repeat(64);
    model.value.ingress.entryCa = {
      id: oldId,
      name: "old.crt",
      origin: "https://inference.cloud.misuan.com:443",
    };
    markSaved();
    const wrapper = await mountView();
    await wrapper.get('[aria-label="锁定可信服务配置"]').trigger("click");
    await nextTick();
    const rawTab = wrapper.findAll(".ant-tabs-tab").find((tab) => tab.text().includes("原始 JSON"));
    await rawTab!.trigger("click");
    await nextTick();
    await wrapper.find("textarea.json-editor").setValue(serialize(defaultModel()));
    await buttonByText(wrapper, "应用回填表单")!.trigger("click");
    await flushPromises();

    expect(model.value.ingress.entryCa).toBeUndefined();
    expect(tauriMocks.removeEntryCa).toHaveBeenCalledWith(oldId);
    wrapper.unmount();
  });

  it("清理受管文件失败不阻塞导入配置应用", async () => {
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    tauriMocks.removeEntryCa.mockRejectedValueOnce(new Error("disk"));
    const oldId = "d".repeat(64);
    model.value.ingress.entryCa = {
      id: oldId,
      name: "old.crt",
      origin: "https://inference.cloud.misuan.com:443",
    };
    markSaved();
    const wrapper = await mountView();
    await unlockConfig(wrapper);
    const importedJson = JSON.stringify({
      add_ingress: [
        {
          mapping: { rules: [{ in: {}, out: { host: "10.0.0.8", port: 8443 } }] },
          verify: {},
          client_outward: { host: "127.0.0.1", port: 9443 },
        },
      ],
    });
    tauriMocks.pickImportPath.mockResolvedValue("/tmp/import.json");
    tauriMocks.importConfig.mockResolvedValue(importedJson);

    await buttonByText(wrapper, "导入 JSON")!.trigger("click");
    await flushPromises();

    expect(model.value.ingress.mode).toBe("mapping");
    expect(model.value.ingress.entryCa).toBeUndefined();
    expect(tauriMocks.removeEntryCa).toHaveBeenCalledWith(oldId);
    expect(errorSpy).toHaveBeenCalled();
    errorSpy.mockRestore();
    wrapper.unmount();
  });

  it("应用原始 JSON 回填保留自定义 RVS 地址且不因 RVS 触发 dirty", async () => {
    const customRvs = "https://private-rvs.example.com:8443";
    model.value.rvsUrl = customRvs;
    markSaved();
    const wrapper = await mountView();
    await wrapper.get('[aria-label="锁定可信服务配置"]').trigger("click");
    await nextTick();
    const rawTab = wrapper.findAll(".ant-tabs-tab").find((tab) => tab.text().includes("原始 JSON"));
    expect(rawTab).toBeDefined();
    await rawTab!.trigger("click");
    await nextTick();
    const applyRaw = buttonByText(wrapper, "应用回填表单")!;
    expect(applyRaw.attributes("disabled")).toBeUndefined();
    await applyRaw.trigger("click");
    await flushPromises();

    expect(model.value.rvsUrl).toBe(customRvs);
    expect(useTngConfig().isDirty()).toBe(false);
    wrapper.unmount();
  });

  it("切换选项卡保留未应用原始 JSON 草稿且说明文案准确", async () => {
    const wrapper = await mountView();
    await wrapper.get('[aria-label="锁定可信服务配置"]').trigger("click");
    await nextTick();
    const rawTab = wrapper.findAll(".ant-tabs-tab").find((tab) => tab.text().includes("原始 JSON"));
    const formTab = wrapper.findAll(".ant-tabs-tab").find((tab) => tab.text().includes("结构化"));
    await rawTab!.trigger("click");
    await nextTick();

    await wrapper.find("textarea.json-editor").setValue('{"draft": true}');
    await formTab!.trigger("click");
    await nextTick();
    await rawTab!.trigger("click");
    await nextTick();

    expect((wrapper.find("textarea.json-editor").element as HTMLTextAreaElement).value).toBe(
      '{"draft": true}',
    );
    const hint = wrapper.find('[data-test="raw-json-hint"]').text();
    expect(hint).toContain("verify");
    expect(hint).toContain("应用回填表单");
    expect(hint).not.toContain("未结构化字段");
    wrapper.unmount();
  });

  it("导入 JSON 保留自定义 RVS 地址且不因 RVS 触发 dirty", async () => {
    const customRvs = "https://private-rvs.example.com:8443";
    model.value.rvsUrl = customRvs;
    markSaved();
    const wrapper = await mountView();
    await unlockConfig(wrapper);
    tauriMocks.pickImportPath.mockResolvedValue("/tmp/import.json");
    tauriMocks.importConfig.mockResolvedValue(serialize(model.value));

    await buttonByText(wrapper, "导入 JSON")!.trigger("click");
    await flushPromises();

    expect(model.value.rvsUrl).toBe(customRvs);
    expect(useTngConfig().isDirty()).toBe(false);
    wrapper.unmount();
  });
});

describe("SettingsView 远端证明卡片", () => {
  it("不再提供导出报告按钮", async () => {
    const wrapper = await mountView();

    expect(wrapper.find('[aria-label="导出远程证明报告"]').exists()).toBe(false);
    expect(wrapper.text()).not.toContain("导出报告");
    wrapper.unmount();
  });
});

describe("密态推理缓存盐配置", () => {
  const CONFIG_CONTROLS = [
    "salt-value",
    "salt-generate",
    "salt-timer-enabled",
    "salt-refresh-minutes",
    "salt-count-enabled",
    "salt-count-threshold",
  ];

  function switchChecked(wrapper: ReturnType<typeof mount>, test: string) {
    return wrapper.find(`button[data-test="${test}"]`).classes().includes("ant-switch-checked");
  }

  it("默认添加模式、定时 30 分钟、不开定量刷新", async () => {
    const wrapper = await mountView();

    const radioChecked = wrapper
      .findAll('[data-test="salt-mode"] input[type="radio"]')
      .find((item) => (item.element as HTMLInputElement).checked);
    expect((radioChecked!.element as HTMLInputElement).value).toBe("add");

    const minutes = wrapper.find('[data-test="salt-refresh-minutes"]');
    expect((minutes.element as HTMLInputElement).value).toBe("30");

    expect(switchChecked(wrapper, "salt-timer-enabled")).toBe(true);
    expect(switchChecked(wrapper, "salt-count-enabled")).toBe(false);
    wrapper.unmount();
  });

  it("忽略模式隐藏下方全部盐配置控件", async () => {
    const wrapper = await mountView();
    await selectSaltMode(wrapper, "ignore");

    for (const test of CONFIG_CONTROLS) {
      expect(wrapper.find(`[data-test="${test}"]`).exists(), test).toBe(false);
    }
    wrapper.unmount();
  });

  it("添加与覆盖模式显示同一组控件", async () => {
    const wrapper = await mountView();
    for (const mode of ["add", "overwrite"]) {
      await selectSaltMode(wrapper, mode);
      for (const test of CONFIG_CONTROLS) {
        expect(wrapper.find(`[data-test="${test}"]`).exists(), `${mode}:${test}`).toBe(true);
      }
    }
    wrapper.unmount();
  });

  it("盐模式说明与盐值失焦生效提示可见", async () => {
    const wrapper = await mountView();

    const modeHint = wrapper.find('[data-test="salt-mode-hint"]').text();
    expect(modeHint).toContain("忽略");
    expect(modeHint).toContain("添加");
    expect(modeHint).toContain("覆盖");
    expect(wrapper.find('[data-test="salt-blur-hint"]').text()).toContain("失焦");
    wrapper.unmount();
  });

  it("盐配置控件用默认表单行高，不放大密态推理卡", async () => {
    const wrapper = await mountView();
    expect(wrapper.find(".feature-card .ant-input-lg").exists()).toBe(false);
    expect(wrapper.find(".feature-card .ant-input-number-lg").exists()).toBe(false);
    expect(wrapper.find(".feature-card .ant-input-password-lg").exists()).toBe(false);
    wrapper.unmount();
  });

  it("密态推理卡表单项保留 12px 行间距且末项为 0", () => {
    const css = readFileSync(resolve(process.cwd(), "src/assets/theme.css"), "utf8");
    expect(css).toMatch(/\.feature-card \.ant-form-item\s*\{[^}]*margin-bottom:\s*12px;/);
    expect(css).toMatch(/\.feature-card \.ant-form-item:last-child\s*\{[^}]*margin-bottom:\s*0;/);
  });

  it("刷新和保留期限的单位与输入框同一行，沿用表单字号与颜色", async () => {
    const wrapper = await mountView();

    const units = wrapper.findAll(".salt-unit");
    expect(units.map((unit) => unit.text())).toEqual(["分钟", "个请求", "天"]);
    for (const unit of units) {
      expect(unit.classes()).not.toContain("small-text");
      expect(unit.element.closest(".salt-refresh-row")).not.toBeNull();
    }

    const cardText = wrapper.find(".feature-card").text();
    expect(cardText).not.toContain("cache_salt 会作为顶层字段注入");
    expect(cardText).not.toContain("请求体里已有 cache_salt 时保留原值");
    expect(cardText).not.toContain("到点后自动换新随机盐");
    wrapper.unmount();
  });

  it("改刷新参数只下发配置，不动盐值", async () => {
    const wrapper = await mountView();

    await wrapper.find('button[data-test="salt-timer-enabled"]').trigger("click");
    await flushPromises();
    expect(tauriMocks.configureCacheSalt).toHaveBeenLastCalledWith({
      mode: "add",
      timerEnabled: false,
      refreshMinutes: 30,
      countEnabled: false,
      countThreshold: 50,
    });
    expect(tauriMocks.setCacheSaltValue).not.toHaveBeenCalled();

    await wrapper.find('button[data-test="salt-count-enabled"]').trigger("click");
    await flushPromises();
    await wrapper.find('[data-test="salt-count-threshold"]').setValue("80");
    await flushPromises();
    expect(tauriMocks.configureCacheSalt).toHaveBeenLastCalledWith({
      mode: "add",
      timerEnabled: false,
      refreshMinutes: 30,
      countEnabled: true,
      countThreshold: 80,
    });
    expect(tauriMocks.setCacheSaltValue).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it("盐值输入框失焦时内容有变化则提交为新盐", async () => {
    tauriMocks.currentCacheSalt.mockResolvedValue("server-salt");
    const wrapper = await mountView();
    const input = wrapper.find('input[data-test="salt-value"]');
    expect((input.element as HTMLInputElement).value).toBe("server-salt");

    await input.trigger("focus");
    await input.setValue("my-salt");
    await input.trigger("blur");
    await flushPromises();

    expect(tauriMocks.setCacheSaltValue).toHaveBeenCalledWith("my-salt");
    expect(tauriMocks.configureCacheSalt).not.toHaveBeenCalled();
    wrapper.unmount();
  });

  it("失焦时内容为空则回填当前盐，不提交空串", async () => {
    tauriMocks.currentCacheSalt.mockResolvedValue("server-salt");
    const wrapper = await mountView();
    const input = wrapper.find('input[data-test="salt-value"]');

    await input.trigger("focus");
    await input.setValue("");
    await input.trigger("blur");
    await flushPromises();

    expect(tauriMocks.setCacheSaltValue).not.toHaveBeenCalled();
    expect((wrapper.find('input[data-test="salt-value"]').element as HTMLInputElement).value).toBe(
      "server-salt",
    );
    wrapper.unmount();
  });

  it("失焦时内容未变则保持当前盐，不提交", async () => {
    tauriMocks.currentCacheSalt.mockResolvedValue("server-salt");
    const wrapper = await mountView();
    const input = wrapper.find('input[data-test="salt-value"]');

    await input.trigger("focus");
    await input.trigger("blur");
    await flushPromises();

    expect(tauriMocks.setCacheSaltValue).not.toHaveBeenCalled();
    expect((wrapper.find('input[data-test="salt-value"]').element as HTMLInputElement).value).toBe(
      "server-salt",
    );
    wrapper.unmount();
  });

  it("后台轮询把新盐回填进未聚焦的输入框", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
    try {
      tauriMocks.currentCacheSalt.mockResolvedValue("salt-1");
      const wrapper = await mountView();
      const input = () => wrapper.find('input[data-test="salt-value"]');
      expect((input().element as HTMLInputElement).value).toBe("salt-1");

      tauriMocks.currentCacheSalt.mockResolvedValue("salt-2");
      await vi.advanceTimersByTimeAsync(2000);
      await flushPromises();
      expect((input().element as HTMLInputElement).value).toBe("salt-2");
      wrapper.unmount();
    } finally {
      vi.useRealTimers();
    }
  });

  it("编辑期间后台换盐不回填输入框", async () => {
    const wrapper = await mountView();
    const input = wrapper.find('input[data-test="salt-value"]');

    await input.trigger("focus");
    await input.setValue("typing");

    // 后台换了盐，但输入框有焦点，回填路径应当跳过。
    tauriMocks.currentCacheSalt.mockResolvedValue("salt-2");
    await selectSaltMode(wrapper, "overwrite");
    await flushPromises();

    expect((wrapper.find('input[data-test="salt-value"]').element as HTMLInputElement).value).toBe(
      "typing",
    );
    wrapper.unmount();
  });

  it("生成随机值等同直接改盐值", async () => {
    tauriMocks.currentCacheSalt.mockResolvedValue("server-salt");
    const wrapper = await mountView();

    await wrapper.find('[data-test="salt-generate"]').trigger("click");
    await flushPromises();

    const value = tauriMocks.setCacheSaltValue.mock.calls.at(-1)![0] as string;
    expect(value).toMatch(/^[0-9a-f]{32}$/);
    expect((wrapper.find('input[data-test="salt-value"]').element as HTMLInputElement).value).toBe(
      value,
    );
    expect(tauriMocks.configureCacheSalt).not.toHaveBeenCalled();
    wrapper.unmount();
  });
});

describe("设置页不再承载全链路远程证明配置", () => {
  it("功能配置区只剩密态推理功能卡", async () => {
    const wrapper = await mountView();
    const order = wrapper.findAll(".feature-card").map((card) => card.attributes("data-test"));
    expect(order).toEqual(["inference-card"]);
    expect(wrapper.find('[data-test="trace-recheck-card"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="trace-enabled"]').exists()).toBe(false);
    expect(wrapper.find('[data-test="trace-rvs-url"]').exists()).toBe(false);
    wrapper.unmount();
  });

  it("已启用功能计数由实际功能卡数量推导", async () => {
    const wrapper = await mountView();
    const cardCount = wrapper.findAll(".feature-card").length;
    expect(wrapper.find('[data-test="enabled-feature-count"]').text()).toContain(
      `已启用 ${cardCount} 个功能`,
    );
    wrapper.unmount();
  });

  it("远程证明凭据不进入配置导出", async () => {
    traceRecheck.value = {
      ...DEFAULT_TRACE_RECHECK,
      referenceMode: "rvs",
      infravsApiKey: "sentinel-infravs-key",
    };
    useTngConfig().initializeRvsApiKey("sentinel-rvs-key");
    const wrapper = await mountView();
    tauriMocks.pickExportPath.mockResolvedValue("/tmp/tng-config.json");
    tauriMocks.exportConfig.mockResolvedValue(undefined);

    await buttonByText(wrapper, "导出 JSON")!.trigger("click");
    await flushPromises();

    const exportedJson = tauriMocks.exportConfig.mock.calls[0][1] as string;
    expect(exportedJson).not.toContain("sentinel-infravs-key");
    expect(exportedJson).not.toContain("sentinel-rvs-key");
    expect(exportedJson).not.toContain("traceRecheck");
    wrapper.unmount();
  });
});

describe("设置项落盘时机", () => {
  it("推理 API Key 失焦时仅写设置缓存", async () => {
    const wrapper = await mountView();
    tauriMocks.flushSettingsCache.mockClear();
    const input = wrapper.get('input[placeholder="请输入 API Key"]');

    await input.setValue("new-api-key");
    await flushPromises();
    expect(tauriMocks.flushSettingsCache).not.toHaveBeenCalled();

    await input.trigger("blur");
    await flushPromises();
    expect(tauriMocks.flushSettingsCache).toHaveBeenCalledTimes(1);
    const snapshot = tauriMocks.flushSettingsCache.mock.calls.at(-1)?.[0];
    expect(snapshot.tng.apiKey).toBe("new-api-key");
    wrapper.unmount();
  });

  it("缓存盐模式与开关变更即仅写设置缓存", async () => {
    const wrapper = await mountView();
    tauriMocks.flushSettingsCache.mockClear();
    await selectSaltMode(wrapper, "overwrite");
    expect(tauriMocks.flushSettingsCache).toHaveBeenCalledTimes(1);
    const snapshot = tauriMocks.flushSettingsCache.mock.calls.at(-1)?.[0];
    expect(snapshot.tng.cacheSalt.mode).toBe("overwrite");

    tauriMocks.flushSettingsCache.mockClear();
    await wrapper.find('button[data-test="salt-timer-enabled"]').trigger("click");
    await flushPromises();
    expect(tauriMocks.flushSettingsCache).toHaveBeenCalledTimes(1);

    tauriMocks.flushSettingsCache.mockClear();
    await wrapper.find('button[data-test="salt-count-enabled"]').trigger("click");
    await flushPromises();
    expect(tauriMocks.flushSettingsCache).toHaveBeenCalledTimes(1);
    wrapper.unmount();
  });

  it("缓存盐分钟与阈值输入失焦后才写设置缓存", async () => {
    const wrapper = await mountView();
    const minutes = wrapper.get('[data-test="salt-refresh-minutes"]');
    tauriMocks.flushSettingsCache.mockClear();
    await minutes.setValue("45");
    await flushPromises();
    expect(tauriMocks.flushSettingsCache).not.toHaveBeenCalled();
    await minutes.trigger("blur");
    await flushPromises();
    expect(tauriMocks.flushSettingsCache).toHaveBeenCalledTimes(1);
    const snapshot = tauriMocks.flushSettingsCache.mock.calls.at(-1)?.[0];
    expect(snapshot.tng.cacheSalt.refreshMinutes).toBe(45);

    await wrapper.find('button[data-test="salt-count-enabled"]').trigger("click");
    await flushPromises();
    const threshold = wrapper.get('[data-test="salt-count-threshold"]');
    tauriMocks.flushSettingsCache.mockClear();
    await threshold.setValue("80");
    await flushPromises();
    expect(tauriMocks.flushSettingsCache).not.toHaveBeenCalled();
    await threshold.trigger("blur");
    await flushPromises();
    expect(tauriMocks.flushSettingsCache).toHaveBeenCalledTimes(1);
    const countSnapshot = tauriMocks.flushSettingsCache.mock.calls.at(-1)?.[0];
    expect(countSnapshot.tng.cacheSalt.countThreshold).toBe(80);
    wrapper.unmount();
  });
});
