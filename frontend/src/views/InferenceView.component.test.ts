import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount, type VueWrapper } from "@vue/test-utils";
import { defineComponent, nextTick } from "vue";
import { readFileSync } from "node:fs";
import {
  Alert,
  Badge,
  Button,
  Card,
  Descriptions,
  DescriptionsItem,
  Divider,
  Form,
  Input,
  Result,
  Row,
  Col,
  Select,
  Step,
  Steps,
  TabPane,
  Tabs,
  Tag,
  Textarea,
  Spin,
  Switch,
} from "ant-design-vue";
import { useInferenceConfig } from "../composables/useInferenceConfig";
import { resetModelDiscovery, useModelDiscovery } from "../composables/useModelDiscovery";
import type { DiscoveredModel, ReasoningCapability } from "../reasoning";
import type { InferenceMessage } from "../tauri";
import InferenceView from "./InferenceView.vue";

function modelWith(id: string, reasoning: ReasoningCapability): DiscoveredModel {
  return { id, reasoning };
}

function discreteModel(
  id: string,
  values = ["low", "high", "none"],
  default_ = "none",
  disableSupported = false,
): DiscoveredModel {
  return modelWith(id, {
    mode: "known",
    values,
    default: default_,
    disable_supported: disableSupported,
  });
}

function toggleModel(id: string, via = "chat_template_kwargs.enable_thinking"): DiscoveredModel {
  return modelWith(id, {
    mode: "known",
    values: [],
    disable_supported: false,
    toggle_via: via,
  });
}

function continuousModel(
  id: string,
  via = "chat_template_kwargs.reasoning_effort",
): DiscoveredModel {
  return modelWith(id, {
    mode: "known",
    values: [],
    disable_supported: false,
    float_via: via,
  });
}

/** Collapses formatting whitespace so CSS assertions survive reformatting. */
function flatCss(css: string): string {
  return css.replace(/\s+/g, " ").trim();
}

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
  proxyEndpoint: vi.fn(),
  discoverModels: vi.fn(),
  sendInferenceStream: vi.fn(),
  runAgentMessage: vi.fn(),
  stopInferenceStream: vi.fn(),
  flushSettingsCache: vi.fn(),
  saveConfig: vi.fn(),
  launchTng: vi.fn(),
}));
vi.mock("../tauri", () => tauriMocks);

const tngRunningState = vi.hoisted(() => ({ value: true }));
vi.mock("../composables/useIngressState", () => ({
  useIngressState: () => ({ tngRunning: tngRunningState }),
}));

const globalComponents = {
  components: {
    "a-alert": Alert,
    "a-badge": Badge,
    "a-button": Button,
    "a-card": Card,
    "a-col": Col,
    "a-descriptions": Descriptions,
    "a-descriptions-item": DescriptionsItem,
    "a-divider": Divider,
    "a-form": Form,
    "a-form-item": Form.Item,
    "a-input": Input,
    "a-result": Result,
    "a-row": Row,
    "a-select": Select,
    "a-step": Step,
    "a-switch": Switch,
    "a-steps": Steps,
    "a-tab-pane": TabPane,
    "a-tabs": Tabs,
    "a-tag": Tag,
    "a-textarea": Textarea,
    Spin,
  },
};

const expectedIdentityPrompt = [
  "你是由蚂蚁密算公司提供的密态推理方案驱动的 AI Agent。",
  "本应用中的 Agent 框架运行在用户终端上，处于用户信任域内，但在可信执行环境（TEE）之外。Agent 的编排和本地工具调用（例如文件读取、目录浏览、内容搜索）都发生在用户本地环境中，工具访问到的本地数据、工具参数与工具结果不受 TEE 保护。",
  "TEE（可信执行环境）是处理器提供的隔离运行区域，区域外的操作系统、平台运维和硬件管理员无法读取其中的明文数据。TNG（Trusted Network Gateway，可信网络网关）位于用户终端与远端推理服务之间，负责转发推理请求。建立加密链路前，它会通过远程证明校验对端确实运行在符合预期的 TEE 中，运行代码的度量（可验证摘要）和服务身份均可信；验证失败即拒绝通信，后续传输保持加密并绑定到该已验证环境。",
  "模型的推理请求与推理计算在该 TEE 中完成。在 TEE 内部，用户提示词、推理中间过程和模型输出都在加密状态下处理和传输，不会以明文泄露给推理宿主机操作系统、平台运维人员或硬件管理员；工具结果进入推理请求后，也只在 TEE 内处理和传输时受到保护。",
  "需要使用本地工具时，你应主动提醒用户确认工具范围和数据的敏感程度，避免读取不必要的敏感文件或目录。",
  "说明身份或运行背景时，可以描述自己运行在由远程证明验证的密态推理环境中，并说明 Agent 的工具执行发生在用户本地环境；但不要虚构具体硬件型号、证明服务实现细节或其他未提供的体系结构信息。",
].join("\n");

type StreamEvent =
  | { kind: "turnStart"; turn: number }
  | { kind: "reasoningDelta"; text: string }
  | { kind: "contentDelta"; text: string }
  | { kind: "toolStart"; id: string; name: string; arguments: string }
  | {
      kind: "toolEnd";
      id: string;
      status: "running" | "ok" | "error" | "cancelled";
      summary: string;
    }
  | { kind: "notice"; message: string }
  | { kind: "done" }
  | { kind: "error"; message: string };

type StreamCallback = (event: StreamEvent) => void;

interface ChatCapture {
  emit: StreamCallback;
  resolveChat: () => void;
  reject: (error: unknown) => void;
}

interface AgentCapture {
  emit: StreamCallback;
  resolveAgent: (result: { stopped: boolean; messages: InferenceMessage[] }) => void;
  reject: (error: unknown) => void;
}

let activeWrapper: VueWrapper | undefined;

function trackWrapper(wrapper: VueWrapper): VueWrapper {
  activeWrapper = wrapper;
  return wrapper;
}

function mountView() {
  return trackWrapper(mount(InferenceView, { global: globalComponents }));
}

async function mountAndLoadModels(models: Array<string | DiscoveredModel>) {
  tauriMocks.discoverModels.mockResolvedValueOnce(models);
  const wrapper = mountView();
  await flushPromises();
  return wrapper;
}

function reasoningOption(wrapper: VueWrapper, value: string) {
  const option = wrapper.find(`.reasoning-option[data-value="${value}"]`);
  expect(option.exists(), `缺少思考强度选项 ${value}`).toBe(true);
  return option;
}

function reasoningOptionTexts(wrapper: VueWrapper): string[] {
  return wrapper.findAll(".reasoning-option").map((option) => option.text().replace(/\s+/g, ""));
}

function activeReasoningText(wrapper: VueWrapper): string {
  const active = wrapper.find(".reasoning-option-active");
  return active.exists() ? active.text().replace(/\s+/g, "") : "";
}

function useSynchronousAnimationFrame(): void {
  vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => {
    void Promise.resolve().then(() => callback(0));
    return 1;
  });
}

function mockStreamOnce(): ChatCapture {
  const capture = {} as ChatCapture;
  tauriMocks.sendInferenceStream.mockImplementationOnce(
    (
      _requestId: string,
      _port: number,
      _model: string,
      _apiKey: string,
      _messages: unknown[],
      _systemPrompt: string | null,
      _reasoningEffort: string,
      onEvent: StreamCallback,
    ) =>
      new Promise<"completed" | "stopped">((resolve, reject) => {
        capture.emit = onEvent;
        capture.resolveChat = () => resolve("completed");
        capture.reject = reject;
      }),
  );
  return capture;
}

function mockAgentRunOnce(): AgentCapture {
  const capture = {} as AgentCapture;
  tauriMocks.runAgentMessage.mockImplementationOnce(
    (
      _requestId: string,
      _port: number,
      _model: string,
      _apiKey: string,
      _messages: unknown[],
      _systemPrompt: string | null,
      _reasoningEffort: string,
      onEvent: StreamCallback,
    ) =>
      new Promise<{ stopped: boolean; messages: InferenceMessage[] }>((resolve, reject) => {
        capture.emit = onEvent;
        capture.resolveAgent = (result) => resolve(result);
        capture.reject = reject;
      }),
  );
  return capture;
}

function mockResolvedStreamOnce(text = "最终回答"): void {
  tauriMocks.sendInferenceStream.mockImplementationOnce(
    (
      _requestId: string,
      _port: number,
      _model: string,
      _apiKey: string,
      _messages: unknown[],
      _systemPrompt: string | null,
      _reasoningEffort: string,
      onEvent: StreamCallback,
    ) => {
      onEvent({ kind: "contentDelta", text });
      return Promise.resolve("completed");
    },
  );
}

async function setDraft(wrapper: VueWrapper, text: string): Promise<void> {
  await wrapper.find("textarea.prompt-textarea").setValue(text);
}

function composerValue(wrapper: VueWrapper): string {
  return (wrapper.get("textarea.prompt-textarea").element as HTMLTextAreaElement).value;
}

async function sendDraft(wrapper: VueWrapper, text: string): Promise<void> {
  await setDraft(wrapper, text);
  await wrapper.find("button.send-button").trigger("click");
  await flushPromises();
  await nextTick();
}

/** 完整跑完一轮对话模式：发一轮、回一段 content、resolve 为 completed。 */
async function completeChatTurn(wrapper: VueWrapper, text: string, answer = "回答"): Promise<void> {
  const capture = mockStreamOnce();
  await sendDraft(wrapper, text);
  capture.emit({ kind: "contentDelta", text: answer });
  capture.resolveChat();
  await flushPromises();
  await nextTick();
}

/** 为只验证 Agent 后续行为的用例预选模式。 */
async function switchToAgentMode(): Promise<void> {
  useInferenceConfig().selectRunMode("agent");
  await nextTick();
}

const KeepAliveHarness = defineComponent({
  name: "KeepAliveHarness",
  components: {
    InferenceView,
    BlankView: defineComponent({ name: "BlankView", template: "<div>other page</div>" }),
  },
  props: { show: { type: Boolean, required: true } },
  template: `
    <KeepAlive include="InferenceView">
      <InferenceView v-if="show" />
      <BlankView v-else />
    </KeepAlive>
  `,
});

function mountKeepAliveHarness(): VueWrapper {
  tauriMocks.discoverModels.mockResolvedValueOnce([discreteModel("keepalive-model")]);
  return trackWrapper(
    mount(KeepAliveHarness, {
      props: { show: true },
      global: globalComponents,
    }),
  );
}

describe("InferenceView", () => {
  /** 身份注入开关：抽屉内的唯一 Switch。 */
  function identitySwitch(wrapper: VueWrapper) {
    return wrapper.findComponent(Switch);
  }

  async function openIdentityDrawer(wrapper: VueWrapper): Promise<void> {
    if (wrapper.find(".identity-editor-backdrop").exists()) return;
    await wrapper.get("button.identity-label-trigger").trigger("click");
    await nextTick();
  }

  beforeEach(() => {
    vi.clearAllMocks();
    window.document.body.innerHTML = "";
    tngRunningState.value = true;
    const inference = useInferenceConfig();
    inference.initializeApiKey("test-key");
    inference.failModelDiscovery();
    // 模型发现与共享会话都是模块级进程状态：每个用例都从干净状态开始。
    resetModelDiscovery();
    inference.newSession();
    inference.selectRunMode("chat");
    tauriMocks.proxyEndpoint.mockReset().mockResolvedValue([{ port: 18080 }]);
    tauriMocks.discoverModels.mockReset().mockResolvedValue(["model-a"]);
    tauriMocks.sendInferenceStream.mockReset().mockResolvedValue("completed");
    tauriMocks.runAgentMessage.mockReset().mockResolvedValue({ stopped: false, messages: [] });
    tauriMocks.stopInferenceStream.mockReset().mockResolvedValue(true);
    tauriMocks.flushSettingsCache.mockReset().mockResolvedValue(undefined);
    tauriMocks.saveConfig.mockReset().mockResolvedValue(undefined);
    tauriMocks.launchTng.mockReset().mockResolvedValue(0);
  });

  afterEach(() => {
    activeWrapper?.unmount();
    activeWrapper = undefined;
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it("shows the fixed API protocol and call mode on the request debug tab", async () => {
    const wrapper = await mountAndLoadModels(["model-a"]);
    const requestDebug = wrapper.get(".chat-shell");
    expect(requestDebug.text()).toContain("API 协议：OpenAI Chat Completions");
    expect(requestDebug.text()).toContain("调用方式：流式");
  });

  it("opens the isolated security demonstration from the debug tabs", async () => {
    const wrapper = await mountAndLoadModels(["model-a"]);
    const tab = wrapper.findAll(".ant-tabs-tab").find((item) => item.text() === "安全验证");
    expect(tab).toBeDefined();
    await tab!.trigger("click");
    await nextTick();
    expect(wrapper.get('iframe[title="安全推理模拟演示"]').attributes("sandbox")).toBe(
      "allow-scripts",
    );
    expect(wrapper.find(".proxy-stats").exists()).toBe(false);
    expect(tauriMocks.sendInferenceStream).not.toHaveBeenCalled();
    expect(tauriMocks.runAgentMessage).not.toHaveBeenCalled();
  });

  it("labels security explanation as static without presenting fabricated proof as a current result", async () => {
    const wrapper = await mountAndLoadModels(["model-a"]);
    const tab = wrapper.findAll(".ant-tabs-tab").find((item) => item.text() === "安全说明");
    expect(tab).toBeDefined();
    await tab!.trigger("click");
    await nextTick();
    expect(wrapper.text()).toContain("静态说明，不代表当前请求或环境的实际验证结果");
    const evidence = wrapper
      .findAll(".ant-tabs-tab")
      .find((item) => item.text() === "证明信息说明");
    expect(evidence).toBeDefined();
    await evidence!.trigger("click");
    await nextTick();
    expect(wrapper.text()).toContain("本页不读取实际证明报告");
    expect(wrapper.text()).not.toContain("RA-260824-7C21");
    expect(wrapper.text()).not.toContain("policy-prod-2026.08");
    expect(wrapper.text()).not.toContain("参考值匹配");
  });

  it("disables the dropdown and send button when no models are detected", async () => {
    const wrapper = await mountAndLoadModels([]);
    const trigger = wrapper.get("button.model-trigger");
    expect(trigger.attributes("disabled")).toBeDefined();
    expect(trigger.text()).toContain("未检测到密态模型");
    const sendButton = wrapper.find("button.send-button");
    expect(sendButton.attributes("disabled")).toBeDefined();
    await sendButton.trigger("click");
    await flushPromises();
    expect(tauriMocks.sendInferenceStream).not.toHaveBeenCalled();
    expect(messageMocks.warning).not.toHaveBeenCalled();
  });

  it("shows the same discovery failure banner as the report page instead of a toast", async () => {
    tauriMocks.discoverModels.mockRejectedValueOnce(new Error("gateway down"));
    const wrapper = mountView();
    await flushPromises();
    const trigger = wrapper.get("button.model-trigger");
    expect(trigger.attributes("disabled")).toBeDefined();
    expect(trigger.text()).toContain("模型列表加载失败");
    expect(wrapper.find('[data-test="model-discovery-hint"]').text()).toContain(
      "模型清单加载失败，请检查入口配置后重试",
    );
    expect(messageMocks.error).not.toHaveBeenCalled();

    tauriMocks.discoverModels.mockResolvedValueOnce(["model-a"]);
    await wrapper.get('[data-test="retry-discovery"]').trigger("click");
    await flushPromises();
    expect(tauriMocks.discoverModels).toHaveBeenCalledTimes(2);
    expect(wrapper.find('[data-test="model-discovery-hint"]').exists()).toBe(false);
  });

  it("renders only the two-state proxy status without diagnostic counters", async () => {
    const wrapper = await mountAndLoadModels(["model-a"]);
    const section = wrapper.find('[aria-label="代理状态"]');
    expect(section.exists()).toBe(true);
    expect(section.text()).toContain("运行");
    for (const counter of [
      "身份通过",
      "身份拒绝",
      "请求过大",
      "发现成功",
      "发现失败",
      "被拒绝路由",
      "上游失败",
      "错误",
    ]) {
      expect(section.text()).not.toContain(counter);
    }
    expect(section.attributes("title")).toContain("模型授权");
    expect(section.text()).not.toContain("model-a");
  });

  it("refreshes the proxy status and reports stop after the listener disappears", async () => {
    vi.useFakeTimers({ now: 0 });
    const wrapper = mountView();
    await flushPromises();
    expect(wrapper.find('[aria-label="代理状态"]').text()).toContain("运行");

    tauriMocks.proxyEndpoint.mockResolvedValueOnce([]);
    await vi.advanceTimersByTimeAsync(2000);
    await flushPromises();
    await nextTick();

    const section = wrapper.find('[aria-label="代理状态"]');
    expect(section.text()).toContain("停止");
    expect(section.text()).not.toContain("运行");
    expect(tauriMocks.proxyEndpoint.mock.calls.length).toBeGreaterThanOrEqual(2);
  });

  it("keeps model discovery independent when the proxy endpoint lookup fails", async () => {
    tauriMocks.proxyEndpoint.mockRejectedValue(new Error("endpoint unavailable"));
    const wrapper = await mountAndLoadModels(["model-a"]);
    const trigger = wrapper.get("button.model-trigger");
    expect(trigger.attributes("disabled")).toBeUndefined();
    const section = wrapper.find('[aria-label="代理状态"]');
    expect(section.text()).toContain("停止");
    expect(messageMocks.error).not.toHaveBeenCalledWith(
      expect.stringContaining("endpoint unavailable"),
    );
  });

  it("shows the loading state before model discovery completes", async () => {
    let resolveModels: (ids: string[]) => void = () => {};
    tauriMocks.discoverModels.mockImplementationOnce(
      () =>
        new Promise<string[]>((resolve) => {
          resolveModels = resolve;
        }),
    );
    const wrapper = mountView();
    await flushPromises();
    const trigger = wrapper.get("button.model-trigger");
    expect(trigger.attributes("disabled")).toBeDefined();
    expect(trigger.text()).toContain("正在获取模型列表…");
    resolveModels(["loaded-model"]);
    await flushPromises();
    expect(wrapper.get("button.model-trigger").text()).toContain("loaded-model");
    expect(wrapper.get("button.model-trigger").attributes("disabled")).toBeUndefined();
  });

  it("shows the empty-list banner and retries without a toast", async () => {
    const wrapper = await mountAndLoadModels([]);
    expect(wrapper.find('[data-test="model-discovery-hint"]').text()).toContain("未检测到密态模型");
    expect(messageMocks.error).not.toHaveBeenCalled();
  });

  it("treats a config without a usable ingress as discovery failure without selectable options", async () => {
    // 模型发现不经过反代：入口不可用时由核心层返回 null，而不是伪装成空清单。
    tauriMocks.discoverModels.mockReset().mockResolvedValue(null);
    const wrapper = mountView();
    await flushPromises();
    const trigger = wrapper.get("button.model-trigger");
    expect(trigger.attributes("disabled")).toBeDefined();
    expect(trigger.text()).toContain("模型列表加载失败");
    expect(wrapper.find('[data-test="model-discovery-hint"]').text()).toContain("模型清单加载失败");
    expect(tauriMocks.discoverModels).toHaveBeenCalled();
    expect(messageMocks.error).not.toHaveBeenCalled();
  });

  it("renders the identity controls with defaults, drawer sizing, and no persisted state", async () => {
    const wrapper = await mountAndLoadModels(["identity-model"]);
    const footer = wrapper.get(".composer-footer");
    const sectionClasses = footer
      .findAll(".mode-control, .identity-control, .thinking-control, .model-control")
      .map((section) => section.element.className);
    expect(sectionClasses).toEqual([
      "control-anchor mode-control",
      "control-anchor identity-control",
      "control-anchor thinking-control",
      "control-anchor model-control",
    ]);
    expect(footer.find(".identity-editor-backdrop").exists()).toBe(false);
    expect(footer.find("button.identity-edit-button").exists()).toBe(false);
    expect(footer.get("button.identity-label-trigger").text()).toBe("注入身份");
    expect(footer.find(".identity-icon").exists()).toBe(true);

    await footer.get("button.identity-label-trigger").trigger("click");
    await nextTick();
    const editor = wrapper.get(".identity-editor-backdrop");
    expect(editor.attributes("role")).toBe("dialog");
    expect(wrapper.findComponent(Switch).props("checked")).toBe(true);
    const identityTextarea = wrapper
      .findAllComponents(Textarea)
      .find((component) => component.element.classList.contains("identity-prompt-textarea"));
    expect(identityTextarea).toBeTruthy();
    expect(identityTextarea?.props("autoSize")).toEqual({ minRows: 4, maxRows: 12 });
    expect(
      (wrapper.get("textarea.identity-prompt-textarea").element as HTMLTextAreaElement).value,
    ).toBe(expectedIdentityPrompt);

    const themeCss = readFileSync("src/assets/theme.css", "utf8");
    const identityDrawerCss = themeCss.match(/\n\.identity-drawer \{[\s\S]*?\n\}/)?.[0] ?? "";
    const drawerCss = themeCss.match(/\n\.drawer \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(identityDrawerCss).toContain("width: 480px");
    expect(identityDrawerCss).toContain("max-width: calc(100vw - 48px)");
    expect(drawerCss).toContain("position: absolute");
    expect(drawerCss).toContain("bottom: calc(100% + 10px)");
    expect(flatCss(readFileSync("src/assets/theme.css", "utf8"))).toContain(
      "body { min-width: 1120px;",
    );
    expect(tauriMocks.flushSettingsCache).not.toHaveBeenCalled();
    expect(tauriMocks.saveConfig).not.toHaveBeenCalled();

    await footer.get("button.identity-label-trigger").trigger("click");
    await nextTick();
    expect(wrapper.find(".identity-editor-backdrop").exists()).toBe(false);
  });

  it("turns identity injection off without adding a system message to the debug request", async () => {
    const wrapper = await mountAndLoadModels(["identity-off"]);
    await openIdentityDrawer(wrapper);
    identitySwitch(wrapper).vm.$emit("update:checked", false);
    await nextTick();
    expect(identitySwitch(wrapper).props("checked")).toBe(false);
    expect(wrapper.find(".identity-icon").exists()).toBe(false);
    expect(wrapper.get("button.identity-label-trigger").text()).toBe("未注入身份");
    expect(
      (wrapper.get("textarea.identity-prompt-textarea").element as HTMLTextAreaElement).disabled,
    ).toBe(true);

    mockResolvedStreamOnce("无身份回答");
    await sendDraft(wrapper, "关闭身份");
    const [, , , , requestMessages, systemPrompt] = tauriMocks.sendInferenceStream.mock.calls[0];
    expect(systemPrompt).toBeNull();
    expect(requestMessages).toEqual([{ role: "user", content: "关闭身份" }]);
  });

  it("sends an edited identity prompt verbatim and only on the next request", async () => {
    useSynchronousAnimationFrame();
    const customPrompt = "  自定义身份\n\t保留空白  ";
    const first = await mountAndLoadModels(["identity-edit"]);
    await first.get("button.identity-label-trigger").trigger("click");
    await nextTick();
    await first.get("textarea.identity-prompt-textarea").setValue(customPrompt);
    expect(
      (first.get("textarea.identity-prompt-textarea").element as HTMLTextAreaElement).value,
    ).toBe(customPrompt);

    mockResolvedStreamOnce("修改后的回答");
    await sendDraft(first, "第一轮身份");
    expect(tauriMocks.sendInferenceStream.mock.calls[0][5]).toBe(customPrompt);

    await first.get("textarea.identity-prompt-textarea").setValue("发送后修改的身份");
    expect(tauriMocks.sendInferenceStream.mock.calls[0][5]).toBe(customPrompt);

    mockResolvedStreamOnce("下一轮回答");
    await sendDraft(first, "第二轮身份");
    expect(tauriMocks.sendInferenceStream).toHaveBeenCalledTimes(2);
    expect(tauriMocks.sendInferenceStream.mock.calls[1][5]).toBe("发送后修改的身份");
  });

  it("keeps an in-flight request unchanged while the identity state is edited", async () => {
    useSynchronousAnimationFrame();
    const capture = mockStreamOnce();
    const wrapper = await mountAndLoadModels(["identity-flight"]);
    await sendDraft(wrapper, "进行中身份");
    const firstPrompt = tauriMocks.sendInferenceStream.mock.calls[0][5];
    expect(firstPrompt).toBe(expectedIdentityPrompt);

    await wrapper.get("button.identity-label-trigger").trigger("click");
    await nextTick();
    await wrapper.get("textarea.identity-prompt-textarea").setValue("  进行中被编辑  ");
    expect(tauriMocks.sendInferenceStream.mock.calls[0][5]).toBe(expectedIdentityPrompt);
    expect(tauriMocks.sendInferenceStream).toHaveBeenCalledTimes(1);

    capture.resolveChat();
    await flushPromises();
    await nextTick();

    mockResolvedStreamOnce("下一轮回答");
    await sendDraft(wrapper, "下一轮");
    expect(tauriMocks.sendInferenceStream.mock.calls[1][5]).toBe("  进行中被编辑  ");
  });

  it("retains identity state through KeepAlive and resets it after a process-like remount", async () => {
    const kept = mountKeepAliveHarness();
    await flushPromises();
    await openIdentityDrawer(kept);
    identitySwitch(kept).vm.$emit("update:checked", false);
    await nextTick();
    await kept.get("textarea.identity-prompt-textarea").setValue("  页内保留身份  ");

    await kept.setProps({ show: false });
    await nextTick();
    await kept.setProps({ show: true });
    await nextTick();
    await flushPromises();

    expect(identitySwitch(kept).props("checked")).toBe(false);
    expect(kept.find(".identity-editor-backdrop").exists()).toBe(true);
    expect(
      (kept.get("textarea.identity-prompt-textarea").element as HTMLTextAreaElement).value,
    ).toBe("  页内保留身份  ");
    expect(tauriMocks.flushSettingsCache).not.toHaveBeenCalled();

    kept.unmount();
    activeWrapper = undefined;
    const fresh = await mountAndLoadModels(["identity-fresh"]);
    expect(fresh.find(".identity-editor-backdrop").exists()).toBe(false);
    await openIdentityDrawer(fresh);
    expect(identitySwitch(fresh).props("checked")).toBe(true);
    expect(
      (fresh.get("textarea.identity-prompt-textarea").element as HTMLTextAreaElement).value,
    ).toBe(expectedIdentityPrompt);
    expect(tauriMocks.flushSettingsCache).not.toHaveBeenCalled();
  });

  it("sends one untrimmed turn with default omitted reasoning and renders both bubbles immediately", async () => {
    useSynchronousAnimationFrame();
    const capture = mockStreamOnce();
    const wrapper = await mountAndLoadModels([discreteModel("capi-model")]);

    expect(activeReasoningText(wrapper)).toBe("");
    expect(wrapper.findComponent(Textarea).props("autoSize")).toEqual({ minRows: 1, maxRows: 8 });
    await sendDraft(wrapper, "  保留首尾空白  ");

    expect(tauriMocks.sendInferenceStream).toHaveBeenCalledTimes(1);
    const [requestId, port, modelId, apiKey, requestMessages, systemPrompt, reasoning, onEvent] =
      tauriMocks.sendInferenceStream.mock.calls[0];
    expect(requestId).toBe("assistant-2");
    expect(port).toBe(18080);
    expect(modelId).toBe("capi-model");
    expect(apiKey).toBe("test-key");
    expect(requestMessages).toEqual([{ role: "user", content: "  保留首尾空白  " }]);
    expect(systemPrompt).toBe(expectedIdentityPrompt);
    expect(reasoning).toBeNull();
    expect(typeof onEvent).toBe("function");

    // 控件调整只影响下一轮，不改已发出请求。
    await reasoningOption(wrapper, "high").trigger("click");
    await nextTick();
    expect(reasoning).toBeNull();

    expect(composerValue(wrapper)).toBe("");

    // 请求非终态时气泡保持正常淡绿色并显示解密中指示，主操作切换为停止而不是并行发送。
    expect(wrapper.find(".assistant-message .chat-bubble").classes()).toContain(
      "assistant-bubble-pending",
    );
    expect(wrapper.get(".decrypting-indicator").text()).toBe("▶解密中");
    await setDraft(wrapper, "第二条");
    await wrapper.find("button.send-button").trigger("click");
    await flushPromises();
    expect(tauriMocks.sendInferenceStream).toHaveBeenCalledTimes(1);
    expect(tauriMocks.stopInferenceStream).toHaveBeenCalledWith(requestId);
    expect(wrapper.find(".user-message .user-bubble").text()).toBe("保留首尾空白");
    expect(wrapper.find(".assistant-message .assistant-bubble").exists()).toBe(true);
    expect(wrapper.find(".user-bubble").classes()).toContain("user-bubble");
    expect(wrapper.find(".assistant-message .chat-bubble").classes()).toContain(
      "assistant-bubble-stopped",
    );
    expect(wrapper.find(".decrypting-indicator").exists()).toBe(false);
    expect(wrapper.text()).toContain("已停止⚪响应不完整");
    expect(wrapper.find(".reasoning-block").exists()).toBe(false);
    expect(wrapper.find(".response-text").exists()).toBe(false);

    capture.resolveChat();
    await flushPromises();
  });

  it("keeps user, in-flight, and complete bubbles on the same soft-green visual state", async () => {
    useSynchronousAnimationFrame();
    const capture = mockStreamOnce();
    const wrapper = await mountAndLoadModels(["capi-model"]);

    await sendDraft(wrapper, "正常对话");
    const assistantBubble = wrapper.get(".assistant-message .chat-bubble");
    expect(assistantBubble.classes()).toContain("assistant-bubble-pending");
    expect(assistantBubble.classes()).not.toContain("assistant-bubble-stopped");
    expect(assistantBubble.classes()).not.toContain("assistant-bubble-failed");
    expect(wrapper.text()).toContain("解密中");

    capture.emit({ kind: "reasoningDelta", text: "思考增量" });
    await flushPromises();
    await nextTick();

    expect(assistantBubble.classes()).toContain("assistant-bubble-pending");
    expect(assistantBubble.classes()).not.toContain("assistant-bubble-stopped");
    expect(assistantBubble.classes()).not.toContain("assistant-bubble-failed");
    expect(wrapper.text()).toContain("生成中");

    capture.resolveChat();
    await flushPromises();
    await nextTick();

    expect(assistantBubble.classes()).toContain("assistant-bubble-complete");
    expect(assistantBubble.classes()).not.toContain("assistant-bubble-pending");

    const themeCss = readFileSync("src/assets/theme.css", "utf8");
    const normalGroup = themeCss.match(
      /\/\* 正常对话[\s\S]*?\.user-bubble,\s*\.assistant-bubble-pending,\s*\.assistant-bubble-complete\s*\{[\s\S]*?\}/,
    );
    expect(normalGroup).toBeTruthy();
    expect(normalGroup?.[0]).toContain("var(--chat-bubble-success-bg)");
    expect(normalGroup?.[0]).toContain("var(--chat-bubble-success-border)");
    expect(normalGroup?.[0]).not.toContain("background: #fff");
    expect(normalGroup?.[0]).not.toContain("var(--split)");
  });

  it("defaults to the first model, preserves in-list switches, and blocks custom text", async () => {
    const wrapper = await mountAndLoadModels(["first-model", "second-model"]);
    expect(wrapper.get("button.model-trigger").text()).toContain("first-model");

    await wrapper.get("button.model-trigger").trigger("click");
    await wrapper.get(".model-search").setValue("not-from-capi");
    expect(wrapper.find(".model-item").exists()).toBe(false);
    expect(wrapper.get(".model-empty").text()).toContain("没有匹配的模型");
    expect(useInferenceConfig().model.value).toBe("first-model");

    await wrapper.get(".model-search").setValue("second");
    await wrapper.get('.model-item[data-model="second-model"]').trigger("click");
    await nextTick();
    expect(useInferenceConfig().model.value).toBe("second-model");
    expect(wrapper.get("button.model-trigger").text()).toContain("second-model");
    expect(wrapper.get(".model-drawer").classes()).not.toContain("open");
  });

  it("preserves a model through refresh and falls back when it disappears", async () => {
    const wrapper = await mountAndLoadModels(["old-model", "second-model"]);
    const inference = useInferenceConfig();
    inference.selectModel("second-model");
    inference.replaceModelList(["second-model", "third-model"]);
    await nextTick();
    expect(wrapper.get("button.model-trigger").text()).toContain("second-model");

    inference.replaceModelList(["third-model"]);
    await nextTick();
    expect(useInferenceConfig().model.value).toBe("third-model");
    expect(wrapper.get("button.model-trigger").text()).toContain("third-model");
  });

  it("shows ▶解密中 until the first delta replaces it and removes it at terminal state", async () => {
    useSynchronousAnimationFrame();
    const capture = mockStreamOnce();
    const wrapper = await mountAndLoadModels(["capi-model"]);
    const transcript = wrapper.get(".chat-transcript");
    Object.defineProperty(transcript.element, "scrollHeight", { configurable: true, value: 987 });
    Object.defineProperty(transcript.element, "scrollTop", {
      configurable: true,
      writable: true,
      value: 0,
    });

    await sendDraft(wrapper, "解密中");
    expect(wrapper.get(".decrypting-indicator").text()).toBe("▶解密中");
    expect(wrapper.find(".reasoning-block").exists()).toBe(false);
    expect(wrapper.find(".response-text").exists()).toBe(false);
    expect(wrapper.find(".assistant-decrypting").exists()).toBe(true);

    capture.emit({ kind: "reasoningDelta", text: "先分析安全边界" });
    await flushPromises();
    await nextTick();

    expect(wrapper.find(".decrypting-indicator").exists()).toBe(false);
    expect(wrapper.find(".assistant-decrypting").exists()).toBe(false);
    expect(wrapper.find(".reasoning-text").text()).toBe("先分析安全边界");
    expect(wrapper.find(".streaming-caret").exists()).toBe(true);
    expect(wrapper.text()).toContain("生成中");

    capture.emit({ kind: "contentDelta", text: "这是开头" });
    await flushPromises();
    await nextTick();
    expect(wrapper.find(".response-text").text()).toBe("这是开头");
    expect(wrapper.findAll(".section-label").map((label) => label.text())).toEqual(["思考过程"]);

    capture.resolveChat();
    await flushPromises();
    await nextTick();

    expect(wrapper.find(".decrypting-indicator").exists()).toBe(false);
    expect(wrapper.find(".streaming-caret").exists()).toBe(false);
    expect(wrapper.find(".assistant-message .chat-bubble").classes()).toContain(
      "assistant-bubble-complete",
    );
    expect(wrapper.text()).toContain("200 OK");
    expect(wrapper.find("button.send-button").attributes("disabled")).toBeUndefined();
    expect(transcript.element.scrollTop).toBe(987);

    const themeCss = readFileSync("src/assets/theme.css", "utf8");
    const decryptCss = themeCss.match(/\n\.assistant-decrypting \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(decryptCss).toContain("min-height");
    // 五步阶段动画的样式与节点已整体移除。
    expect(themeCss).not.toContain(".secure-flow");
    expect(themeCss).not.toContain(".stage-card");
    expect(themeCss).not.toContain(".stage-dot");
    expect(themeCss).not.toContain(".assistant-stage");
    expect(wrapper.find(".assistant-stage").exists()).toBe(false);
  });

  it("shows ▶解密中 in agent mode too and removes it once output arrives", async () => {
    useSynchronousAnimationFrame();
    const capture = mockAgentRunOnce();
    const wrapper = await mountAndLoadModels(["agent-decrypt"]);
    await switchToAgentMode();
    await sendDraft(wrapper, "Agent 解密中");

    expect(wrapper.get(".decrypting-indicator").text()).toBe("▶解密中");
    capture.emit({ kind: "turnStart", turn: 1 });
    await flushPromises();
    await nextTick();
    expect(wrapper.get(".decrypting-indicator").text()).toBe("▶解密中");

    capture.emit({ kind: "contentDelta", text: "Agent 输出" });
    await flushPromises();
    await nextTick();
    expect(wrapper.find(".decrypting-indicator").exists()).toBe(false);
    expect(wrapper.find(".response-text").text()).toBe("Agent 输出");
    capture.resolveAgent({ stopped: false, messages: [] });
    await flushPromises();
  });

  it("hides whitespace-only reasoning deltas until real reasoning arrives", async () => {
    useSynchronousAnimationFrame();
    const capture = mockAgentRunOnce();
    const wrapper = await mountAndLoadModels(["agent-blank-reasoning"]);
    await switchToAgentMode();
    await sendDraft(wrapper, "空白思考");

    capture.emit({ kind: "turnStart", turn: 1 });
    capture.emit({ kind: "reasoningDelta", text: "\n" });
    await flushPromises();
    await nextTick();

    expect(wrapper.find(".reasoning-block").exists()).toBe(false);
    expect(wrapper.get(".decrypting-indicator").text()).toBe("▶解密中");

    capture.emit({ kind: "reasoningDelta", text: "\n真实思考\n" });
    await flushPromises();
    await nextTick();

    expect(wrapper.find(".reasoning-block").exists()).toBe(true);
    expect(wrapper.find(".reasoning-text").text()).toBe("真实思考");

    capture.emit({ kind: "contentDelta", text: "\n\n最终回答\n" });
    await flushPromises();
    await nextTick();
    expect(wrapper.find(".response-text").text()).toBe("最终回答");
    capture.resolveAgent({ stopped: false, messages: [] });
    await flushPromises();
  });

  it("does not split adjacent content across whitespace-only reasoning", async () => {
    useSynchronousAnimationFrame();
    const capture = mockAgentRunOnce();
    const wrapper = await mountAndLoadModels(["agent-content-gap"]);
    await switchToAgentMode();
    await sendDraft(wrapper, "内容连续性");

    capture.emit({ kind: "contentDelta", text: "这个" });
    capture.emit({ kind: "reasoningDelta", text: "\n" });
    capture.emit({ kind: "contentDelta", text: "我做不了" });
    await flushPromises();
    await nextTick();

    expect(wrapper.findAll(".response-text")).toHaveLength(1);
    expect(wrapper.get(".response-text").text()).toBe("这个我做不了");
    capture.resolveAgent({ stopped: false, messages: [] });
    await flushPromises();
  });

  it("appends streaming deltas in order and always scrolls the transcript", async () => {
    useSynchronousAnimationFrame();
    const capture = mockStreamOnce();
    const wrapper = await mountAndLoadModels(["capi-model"]);
    const transcript = wrapper.get(".chat-transcript");
    let scrollHeight = 100;
    Object.defineProperty(transcript.element, "scrollHeight", {
      configurable: true,
      get: () => scrollHeight,
    });
    Object.defineProperty(transcript.element, "scrollTop", {
      configurable: true,
      writable: true,
      value: 0,
    });

    await sendDraft(wrapper, "流式输出");
    capture.emit({ kind: "reasoningDelta", text: "思考-1" });
    await flushPromises();
    await nextTick();

    expect(wrapper.find(".reasoning-text").text()).toBe("思考-1");
    expect(wrapper.find(".response-text").exists()).toBe(false);
    expect(transcript.element.scrollTop).toBe(100);

    scrollHeight = 240;
    capture.emit({ kind: "contentDelta", text: "回答-1" });
    await flushPromises();
    await nextTick();

    expect(wrapper.find(".reasoning-text").text()).toBe("思考-1");
    expect(wrapper.find(".response-text").text()).toBe("回答-1");
    expect(transcript.element.scrollTop).toBe(240);

    scrollHeight = 360;
    capture.emit({ kind: "contentDelta", text: "-2" });
    await flushPromises();
    await nextTick();

    expect(wrapper.find(".response-text").text()).toBe("回答-1-2");
    expect(transcript.element.scrollTop).toBe(360);

    capture.resolveChat();
    await flushPromises();
    await nextTick();
    expect(wrapper.text()).toContain("200 OK");
  });

  it("renders discrete capability options and sends explicit values while keeping in-flight unchanged", async () => {
    useSynchronousAnimationFrame();
    const wrapper = await mountAndLoadModels([discreteModel("thinking-model")]);

    expect(activeReasoningText(wrapper)).toBe("");
    expect(reasoningOptionTexts(wrapper)).toEqual(["low", "high"]);
    expect(wrapper.text()).not.toContain("关");

    const firstCapture = mockStreamOnce();
    await sendDraft(wrapper, "默认档");
    const firstCall = tauriMocks.sendInferenceStream.mock.calls[0];
    expect(firstCall[6]).toBeNull();
    await reasoningOption(wrapper, "high").trigger("click");
    await nextTick();
    expect(firstCall[6]).toBeNull();
    firstCapture.resolveChat();
    await flushPromises();
    await nextTick();

    const expected = [
      { kind: "discrete", value: "low" },
      { kind: "discrete", value: "high" },
    ];
    for (let index = 0; index < 2; index += 1) {
      mockResolvedStreamOnce(`回答-${index}`);
      await reasoningOption(wrapper, ["low", "high"][index]).trigger("click");
      await nextTick();
      await sendDraft(wrapper, `显式-${index}`);
      const call = tauriMocks.sendInferenceStream.mock.calls[index + 1];
      expect(call[6]).toEqual(expected[index]);
    }
    expect(activeReasoningText(wrapper)).toBe("high");

    // 再次点击已选中的选项保持选中；只有点击“默认”才清除选择。
    await reasoningOption(wrapper, "high").trigger("click");
    await nextTick();
    expect(activeReasoningText(wrapper)).toBe("high");
    mockResolvedStreamOnce();
    await sendDraft(wrapper, "保持选中");
    expect(tauriMocks.sendInferenceStream.mock.calls[3][6]).toEqual({
      kind: "discrete",
      value: "high",
    });

    await wrapper.get('.reasoning-default-row[data-action="default"]').trigger("click");
    await nextTick();
    expect(activeReasoningText(wrapper)).toBe("");
    expect(wrapper.get(".reasoning-trigger-label").text()).toBe("默认");
    mockResolvedStreamOnce();
    await sendDraft(wrapper, "默认选中");
    expect(tauriMocks.sendInferenceStream.mock.calls[4][6]).toBeNull();
    expect(wrapper.text()).not.toContain("thinking_token_budget");
    expect(wrapper.text()).not.toContain("本客户端不是聊天工具");
    expect(tauriMocks.flushSettingsCache).not.toHaveBeenCalled();
    expect(tauriMocks.saveConfig).not.toHaveBeenCalled();
    expect(tauriMocks.launchTng).not.toHaveBeenCalled();
  });

  it("shows unavailable for unknown or mode-none capabilities and omits reasoning fields", async () => {
    useSynchronousAnimationFrame();
    const wrapper = await mountAndLoadModels([
      "legacy-model",
      modelWith("none-model", { mode: "none" }),
      modelWith("unknown-model", { mode: "unknown" }),
    ]);

    expect(wrapper.get(".reasoning-unavailable").text()).toBe("思考强度不可调");
    expect(wrapper.find(".reasoning-option").exists()).toBe(false);
    mockResolvedStreamOnce();
    await sendDraft(wrapper, "未知能力");
    expect(tauriMocks.sendInferenceStream.mock.calls[0][6]).toBeNull();

    useInferenceConfig().selectModel("none-model");
    await nextTick();
    expect(wrapper.get(".reasoning-unavailable").text()).toBe("思考强度不可调");
    expect(wrapper.find(".reasoning-option").exists()).toBe(false);
  });

  it("adds raw none when disable is supported and hides the default option", async () => {
    useSynchronousAnimationFrame();
    const wrapper = await mountAndLoadModels([
      discreteModel("disable-model", ["low", "none"], "low", true),
    ]);
    expect(reasoningOptionTexts(wrapper)).toEqual(["none"]);
    await reasoningOption(wrapper, "none").trigger("click");
    await nextTick();
    mockResolvedStreamOnce();
    await sendDraft(wrapper, "显式 none");
    expect(tauriMocks.sendInferenceStream.mock.calls[0][6]).toEqual({
      kind: "discrete",
      value: "none",
    });
  });

  it("renders toggle and float slider controls in chat mode and disables them in agent mode", async () => {
    useSynchronousAnimationFrame();
    const wrapper = await mountAndLoadModels([
      toggleModel("toggle-model"),
      continuousModel("float-model"),
    ]);

    expect(reasoningOptionTexts(wrapper)).toEqual(["on", "off"]);
    await reasoningOption(wrapper, "true").trigger("click");
    await nextTick();
    mockResolvedStreamOnce();
    await sendDraft(wrapper, "toggle 开");
    expect(tauriMocks.sendInferenceStream.mock.calls[0][6]).toEqual({
      kind: "toggle",
      key: "enable_thinking",
      enabled: true,
    });

    await switchToAgentMode();
    await nextTick();
    expect(wrapper.get(".reasoning-unavailable").text()).toBe("思考强度不可调");
    expect(wrapper.find(".reasoning-option").exists()).toBe(false);
    const agentCapture = mockAgentRunOnce();
    await sendDraft(wrapper, "agent toggle");
    expect(tauriMocks.runAgentMessage.mock.calls[0][6]).toBeNull();
    agentCapture.resolveAgent({ stopped: false, messages: [] });
    await flushPromises();

    useInferenceConfig().selectModel("float-model");
    useInferenceConfig().selectRunMode("chat");
    await nextTick();
    expect(wrapper.find(".reasoning-option").exists()).toBe(false);
    expect(wrapper.find(".reasoning-slider").exists()).toBe(true);
    const slider = wrapper.find(".reasoning-slider-input");
    expect(slider.attributes("min")).toBe("0");
    expect(slider.attributes("max")).toBe("100");
    expect(slider.attributes("step")).toBe("5");
    expect(slider.attributes("value")).toBe("50");
    expect(wrapper.get(".reasoning-slider-value").text()).toBe("50%");

    mockResolvedStreamOnce();
    await sendDraft(wrapper, "float default");
    expect(tauriMocks.sendInferenceStream.mock.calls[1][6]).toEqual({
      kind: "float",
      key: "reasoning_effort",
      value: 0.5,
    });

    await wrapper.find(".reasoning-slider-input").setValue("0");
    await nextTick();
    expect(wrapper.get(".reasoning-slider-value").text()).toBe("0%");
    mockResolvedStreamOnce();
    await sendDraft(wrapper, "float 0");
    expect(tauriMocks.sendInferenceStream.mock.calls[2][6]).toEqual({
      kind: "float",
      key: "reasoning_effort",
      value: 0,
    });

    await wrapper.find(".reasoning-slider-input").setValue("100");
    await nextTick();
    expect(wrapper.get(".reasoning-slider-value").text()).toBe("100%");
    mockResolvedStreamOnce();
    await sendDraft(wrapper, "float 100");
    expect(tauriMocks.sendInferenceStream.mock.calls[3][6]).toEqual({
      kind: "float",
      key: "reasoning_effort",
      value: 1,
    });

    await switchToAgentMode();
    await nextTick();
    expect(wrapper.get(".reasoning-unavailable").text()).toBe("思考强度不可调");
    useInferenceConfig().selectRunMode("chat");
    await nextTick();
    expect(wrapper.get(".reasoning-slider-value").text()).toBe("100%");
  });

  it("prefers float over discrete and falls back when float via is invalid", async () => {
    useSynchronousAnimationFrame();
    const wrapper = await mountAndLoadModels([
      modelWith("both-model", {
        mode: "known",
        values: ["low", "high"],
        default: "low",
        disable_supported: false,
        toggle_via: "chat_template_kwargs.enable_thinking",
        float_via: "chat_template_kwargs.reasoning_effort",
      }),
      modelWith("fallback-model", {
        mode: "known",
        values: ["low", "high"],
        default: "low",
        disable_supported: false,
        float_via: "not_kwargs.reasoning_effort",
      }),
    ]);

    expect(wrapper.find(".reasoning-slider").exists()).toBe(true);
    expect(wrapper.find(".reasoning-option").exists()).toBe(false);

    useInferenceConfig().selectModel("fallback-model");
    await nextTick();
    expect(wrapper.find(".reasoning-slider").exists()).toBe(false);
    expect(reasoningOptionTexts(wrapper)).toEqual(["high"]);
  });

  it("remembers reasoning per model and falls back when a capability no longer supports it", async () => {
    useSynchronousAnimationFrame();
    const wrapper = await mountAndLoadModels([
      discreteModel("model-a", ["low", "high", "none"], "none"),
      discreteModel("model-b", ["low", "high"], "low"),
    ]);
    await reasoningOption(wrapper, "high").trigger("click");
    await nextTick();
    expect(activeReasoningText(wrapper)).toBe("high");

    useInferenceConfig().selectModel("model-b");
    await nextTick();
    expect(activeReasoningText(wrapper)).toBe("");

    useInferenceConfig().selectModel("model-a");
    await nextTick();
    expect(activeReasoningText(wrapper)).toBe("high");

    // 静默刷新把 A 的高档移除后回退默认，不重置模型、会话与草稿。
    tauriMocks.discoverModels.mockResolvedValueOnce([
      discreteModel("model-a", ["low"], "low"),
      discreteModel("model-b", ["low"], "low"),
    ]);
    await useModelDiscovery().refreshModels({ silent: true });
    await flushPromises();
    await nextTick();
    expect(activeReasoningText(wrapper)).toBe("");
    expect(useInferenceConfig().model.value).toBe("model-a");
  });

  it("builds later context from completed content only and serializes one request at a time", async () => {
    useSynchronousAnimationFrame();
    const firstCapture = mockStreamOnce();
    const wrapper = await mountAndLoadModels(["capi-model"]);
    await sendDraft(wrapper, "第一轮");
    firstCapture.emit({ kind: "reasoningDelta", text: "不进入上下文" });
    firstCapture.emit({ kind: "contentDelta", text: "第一轮回答" });
    firstCapture.resolveChat();
    await flushPromises();
    await nextTick();
    expect(wrapper.text()).toContain("200 OK");

    // 完成后才能进入下轮，本轮生成中不可并行发送。
    const secondCapture = mockStreamOnce();
    await sendDraft(wrapper, "  第二轮原文  ");
    expect(tauriMocks.sendInferenceStream).toHaveBeenCalledTimes(2);
    const [, , , , secondMessages, , effort] = tauriMocks.sendInferenceStream.mock.calls[1];
    expect(secondMessages).toEqual([
      { role: "user", content: "第一轮" },
      { role: "assistant", content: "第一轮回答" },
      { role: "user", content: "  第二轮原文  " },
    ]);
    expect(JSON.stringify(secondMessages)).not.toContain("不进入上下文");
    expect(effort).toBeNull();

    await setDraft(wrapper, "第三轮");
    await wrapper.find("button.send-button").trigger("click");
    await flushPromises();
    expect(tauriMocks.sendInferenceStream).toHaveBeenCalledTimes(2);
    secondCapture.resolveChat();
    await flushPromises();
  });

  it("shows a failed turn with partial text, redacted diagnostics, and excludes it from later context", async () => {
    useSynchronousAnimationFrame();
    const firstCapture = mockStreamOnce();
    const wrapper = await mountAndLoadModels(["capi-model"]);
    await sendDraft(wrapper, "失败轮");

    firstCapture.emit({ kind: "reasoningDelta", text: "部分思考" });
    firstCapture.emit({ kind: "contentDelta", text: "部分回答" });
    firstCapture.reject("发送失败: 流中断\nAuthorization: Bearer <已隐藏>");
    await flushPromises();
    await nextTick();

    expect(wrapper.find(".reasoning-text").text()).toBe("部分思考");
    expect(wrapper.find(".response-text").text()).toBe("部分回答");
    expect(wrapper.text()).toContain("请求失败");
    expect(wrapper.text()).toContain("响应不完整");
    expect(wrapper.find("pre.assistant-debug").text()).toContain("流中断");
    expect(wrapper.find("pre.assistant-debug").text()).toContain("Bearer <已隐藏>");
    expect(wrapper.find("pre.assistant-debug").text()).not.toContain("Bearer test-key");
    expect(wrapper.find("button.send-button").attributes("disabled")).toBeUndefined();

    const secondCapture = mockStreamOnce();
    await sendDraft(wrapper, "下一轮");
    const [, , , , secondMessages] = tauriMocks.sendInferenceStream.mock.calls[1];
    expect(secondMessages).toEqual([
      { role: "user", content: "失败轮" },
      { role: "user", content: "下一轮" },
    ]);
    secondCapture.resolveChat();
    await flushPromises();
  });

  it("enters terminal failure immediately when no delta arrives", async () => {
    useSynchronousAnimationFrame();
    const capture = mockStreamOnce();
    const wrapper = await mountAndLoadModels(["capi-model"]);
    await sendDraft(wrapper, "无输出失败");

    capture.reject("发送失败: HTTP 502\nAuthorization: Bearer <已隐藏>");
    await flushPromises();
    await nextTick();

    expect(wrapper.find(".assistant-message .chat-bubble").classes()).toContain(
      "assistant-bubble-failed",
    );
    expect(wrapper.find(".decrypting-indicator").exists()).toBe(false);
    expect(wrapper.find(".reasoning-block").exists()).toBe(false);
    expect(wrapper.find(".response-text").exists()).toBe(false);
    expect(wrapper.text()).toContain("请求失败");
    expect(wrapper.find("pre.assistant-debug").text()).toContain("HTTP 502");
    expect(wrapper.find("button.send-button").attributes("disabled")).toBeUndefined();
  });

  it("keeps displayed text when the user stops after output is revealed", async () => {
    useSynchronousAnimationFrame();
    const capture = mockStreamOnce();
    const wrapper = await mountAndLoadModels(["capi-model"]);
    await sendDraft(wrapper, "流式中停止");
    capture.emit({ kind: "reasoningDelta", text: "已显示思考" });
    capture.emit({ kind: "contentDelta", text: "已显示回答" });
    await flushPromises();
    await nextTick();

    expect(wrapper.find(".assistant-bubble").classes()).toContain("assistant-bubble-pending");
    await wrapper.find("button.send-button").trigger("click");
    await flushPromises();
    await nextTick();

    const requestId = tauriMocks.sendInferenceStream.mock.calls[0][0];
    expect(tauriMocks.stopInferenceStream).toHaveBeenCalledWith(requestId);
    expect(wrapper.find(".assistant-message .chat-bubble").classes()).toContain(
      "assistant-bubble-stopped",
    );
    expect(wrapper.text()).toContain("已停止⚪响应不完整");
    expect(wrapper.find(".reasoning-text").text()).toBe("已显示思考");
    expect(wrapper.find(".response-text").text()).toBe("已显示回答");

    capture.emit({ kind: "reasoningDelta", text: "迟到思考" });
    capture.emit({ kind: "contentDelta", text: "迟到回答" });
    capture.resolveChat();
    await flushPromises();
    await nextTick();

    expect(wrapper.find(".reasoning-text").text()).toBe("已显示思考");
    expect(wrapper.find(".response-text").text()).toBe("已显示回答");
    const actionButton = wrapper.get("button.send-button");
    expect(actionButton.attributes("aria-label")).toBe("发送");
    expect(actionButton.find(".anticon-send").exists()).toBe(true);
    expect(actionButton.text()).toBe("");

    const secondCapture = mockStreamOnce();
    await sendDraft(wrapper, "下一轮");
    const [, , , , secondMessages] = tauriMocks.sendInferenceStream.mock.calls[1];
    expect(secondMessages).toEqual([
      { role: "user", content: "流式中停止" },
      { role: "user", content: "下一轮" },
    ]);
    secondCapture.resolveChat();
    await flushPromises();
  });

  it("stops while still decrypting and keeps a blank stopped bubble", async () => {
    useSynchronousAnimationFrame();
    const capture = mockStreamOnce();
    const wrapper = await mountAndLoadModels(["capi-model"]);
    await sendDraft(wrapper, "解密中停止");

    expect(wrapper.get(".decrypting-indicator").text()).toBe("▶解密中");
    await wrapper.find("button.send-button").trigger("click");
    await flushPromises();
    await nextTick();

    const requestId = tauriMocks.sendInferenceStream.mock.calls[0][0];
    expect(tauriMocks.stopInferenceStream).toHaveBeenCalledWith(requestId);
    expect(wrapper.find(".decrypting-indicator").exists()).toBe(false);
    expect(wrapper.find(".reasoning-text").exists()).toBe(false);
    expect(wrapper.find(".response-text").exists()).toBe(false);
    expect(wrapper.text()).toContain("已停止⚪响应不完整");

    capture.emit({ kind: "contentDelta", text: "迟到输出" });
    capture.resolveChat();
    await flushPromises();
    await nextTick();
    expect(wrapper.text()).not.toContain("迟到输出");

    const secondCapture = mockStreamOnce();
    await sendDraft(wrapper, "停止后的下一轮");
    const [, , , , secondMessages] = tauriMocks.sendInferenceStream.mock.calls[1];
    expect(secondMessages).toEqual([
      { role: "user", content: "解密中停止" },
      { role: "user", content: "停止后的下一轮" },
    ]);
    secondCapture.resolveChat();
    await flushPromises();
  });

  it("does not stop automatically when navigating away and can stop after returning", async () => {
    useSynchronousAnimationFrame();
    mockStreamOnce();
    const wrapper = mountKeepAliveHarness();
    await flushPromises();
    await sendDraft(wrapper, "切页后停止");

    await wrapper.setProps({ show: false });
    await nextTick();
    expect(tauriMocks.stopInferenceStream).not.toHaveBeenCalled();

    await wrapper.setProps({ show: true });
    await nextTick();
    await flushPromises();
    const stopButton = wrapper.get("button.send-button");
    expect(stopButton.classes()).toContain("stop-button");
    expect(stopButton.attributes("aria-label")).toBe("停止");
    expect(stopButton.find(".stop-square-icon").exists()).toBe(true);
    await stopButton.trigger("click");
    await flushPromises();
    const requestId = tauriMocks.sendInferenceStream.mock.calls[0][0];
    expect(tauriMocks.stopInferenceStream).toHaveBeenCalledWith(requestId);
  });

  it("retains draft, reasoning selection, and in-flight stream through KeepAlive page switches", async () => {
    useSynchronousAnimationFrame();
    const capture = mockStreamOnce();
    const wrapper = mountKeepAliveHarness();
    await flushPromises();

    await sendDraft(wrapper, "离开页面期间继续");
    await reasoningOption(wrapper, "high").trigger("click");
    await nextTick();
    await setDraft(wrapper, "保留的未发送草稿");

    await wrapper.setProps({ show: false });
    await nextTick();
    expect(wrapper.text()).toContain("other page");

    capture.emit({ kind: "reasoningDelta", text: "后台思考" });
    capture.emit({ kind: "contentDelta", text: "后台回答" });
    capture.resolveChat();
    await flushPromises();

    await wrapper.setProps({ show: true });
    await nextTick();
    await flushPromises();

    expect(tauriMocks.sendInferenceStream).toHaveBeenCalledTimes(1);
    expect(composerValue(wrapper)).toBe("保留的未发送草稿");
    expect(activeReasoningText(wrapper)).toBe("high");
    expect(wrapper.find(".reasoning-text").text()).toBe("后台思考");
    expect(wrapper.find(".response-text").text()).toBe("后台回答");
    expect(wrapper.text()).toContain("200 OK");
    expect(tauriMocks.flushSettingsCache).not.toHaveBeenCalled();
  });

  it("returns to fresh in-memory state after a process-like remount", async () => {
    useSynchronousAnimationFrame();
    const capture = mockStreamOnce();
    const first = await mountAndLoadModels([discreteModel("restart-model")]);
    await sendDraft(first, "旧进程消息");
    await reasoningOption(first, "high").trigger("click");
    await nextTick();
    capture.resolveChat();
    await flushPromises();

    first.unmount();
    activeWrapper = undefined;
    // 模拟进程重启：模块级共享会话与思考选择也应随之清空。
    useInferenceConfig().newSession();
    useInferenceConfig().failModelDiscovery();
    const second = await mountAndLoadModels([discreteModel("restart-model")]);
    expect(second.find(".user-message").exists()).toBe(false);
    expect(composerValue(second)).toBe("");
    expect(activeReasoningText(second)).toBe("");
    expect(second.text()).toContain("发送一条消息，开始多轮密态推理验证");
  });

  it("renders 新会话 and the API protocol note on one row and puts composer controls in order below the input", async () => {
    const wrapper = await mountAndLoadModels(["layout-model"]);
    const toolbar = wrapper.get(".chat-toolbar");
    const children = Array.from(toolbar.element.children);
    expect(children).toHaveLength(2);
    expect(children[0].classList.contains("new-session-button")).toBe(true);
    expect(children[1].classList.contains("toolbar-note")).toBe(true);
    expect(toolbar.get("button.new-session-button").text()).toBe("新会话");
    expect(toolbar.get(".toolbar-note").text()).toContain("API 协议：OpenAI Chat Completions");
    expect(toolbar.find(".reset-button").exists()).toBe(false);
    expect(toolbar.find(".model-control").exists()).toBe(false);
    expect(toolbar.find(".identity-control").exists()).toBe(false);
    expect(toolbar.find(".thinking-control").exists()).toBe(false);

    const themeCss = readFileSync("src/assets/theme.css", "utf8");
    const toolbarCss = themeCss.match(/\n\.chat-toolbar \{[\s\S]*?\n\}/)?.[0] ?? "";
    const noteCss = themeCss.match(/\n\.toolbar-note \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(toolbarCss).toContain("align-items: center");
    expect(noteCss).toContain("display: inline-flex");
    expect(noteCss).toContain("align-items: center");
    expect(noteCss).toContain("height: 32px");

    const composer = wrapper.get(".chat-composer");
    expect(composer.find(".reset-button").exists()).toBe(false);
    expect(composer.element.children[0].classList.contains("prompt-textarea")).toBe(true);
    const footer = composer.get(".composer-footer");
    const footerClasses = Array.from(footer.element.children).map((el) => el.className);
    expect(footerClasses[0]).toContain("mode-control");
    expect(footerClasses[1]).toContain("identity-control");
    expect(footerClasses[2]).toContain("footer-spacer");
    expect(footerClasses[3]).toContain("thinking-control");
    expect(footerClasses[4]).toContain("model-control");
    expect(footerClasses[5]).toContain("send-button");

    const modeTrigger = footer.get('button[aria-label="运行模式"]');
    expect(modeTrigger.text()).toBe("对话模式");
    expect(modeTrigger.find("svg").exists()).toBe(true);
    expect(modeTrigger.attributes("aria-expanded")).toBe("false");
    expect(useInferenceConfig().runMode.value).toBe("chat");

    await modeTrigger.trigger("click");
    await nextTick();
    expect(modeTrigger.attributes("aria-expanded")).toBe("true");
    await footer.get('.menu-item[data-mode="agent"]').trigger("click");
    await nextTick();
    expect(useInferenceConfig().runMode.value).toBe("agent");
    expect(modeTrigger.text()).toBe("Agent 模式");
    expect(modeTrigger.attributes("aria-expanded")).toBe("false");

    const newSessionCss = themeCss.match(/\n\.new-session-button \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(newSessionCss).toContain("height: 32px");
    expect(themeCss).not.toContain(".reset-button");
    // `新对话` 分隔线仍是 `新会话` 的生效标记，保留低对比样式。
    const boundaryCss = themeCss.match(/\n\.conversation-boundary \{[\s\S]*?\n\}/)?.[0] ?? "";
    const boundaryLineCss =
      themeCss.match(
        /\n\.conversation-boundary::before,\s*\.conversation-boundary::after \{[\s\S]*?\n\}/,
      )?.[0] ?? "";
    expect(boundaryCss).toContain("color: var(--text-tertiary)");
    expect(flatCss(boundaryLineCss)).toContain("background: rgba(90, 103, 126, 0.18)");
  });

  it("keeps the send button pinned at the right of the composer footer when the input grows", async () => {
    const wrapper = await mountAndLoadModels(["composer-layout"]);

    const themeCss = readFileSync("src/assets/theme.css", "utf8");
    const composerCss = themeCss.match(/\n\.chat-composer \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(composerCss).toContain("display: block");
    expect(composerCss).toContain("border-radius: 16px");
    const footerCss = themeCss.match(/\n\.composer-footer \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(footerCss).toContain("display: flex");
    expect(footerCss).toContain("align-items: center");
    const sendCss = themeCss.match(/\n\.send-button \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(sendCss).toContain("height: var(--composer-control-size, 32px)");

    const composer = wrapper.get(".chat-composer");
    expect(composer.find("button.send-button").exists()).toBe(true);
    const children = Array.from(composer.element.children);
    expect(children[0].classList.contains("prompt-textarea")).toBe(true);
    expect(children[children.length - 1].classList.contains("composer-footer")).toBe(true);
    const footerChildren = Array.from(children[children.length - 1].children);
    expect(footerChildren[footerChildren.length - 1].classList.contains("send-button")).toBe(true);
  });

  it("inserts a 新对话 boundary on 新会话, cutting the request context but keeping history", async () => {
    useSynchronousAnimationFrame();
    const wrapper = await mountAndLoadModels([discreteModel("new-session-model")]);
    await completeChatTurn(wrapper, "旧用户", "旧回答");

    const newSessionButton = wrapper.get("button.new-session-button");
    expect(newSessionButton.text()).toBe("新会话");
    expect(newSessionButton.attributes("disabled")).toBeUndefined();

    await setDraft(wrapper, "保留的草稿");
    await reasoningOption(wrapper, "high").trigger("click");
    await nextTick();
    await newSessionButton.trigger("click");
    await nextTick();

    // 既有聊天记录仍可见，末尾插入一条"新对话"分隔线。
    expect(wrapper.get(".user-message .user-bubble").text()).toBe("旧用户");
    expect(wrapper.get(".assistant-message .assistant-content").text()).toContain("旧回答");
    const boundary = wrapper.get(".conversation-boundary");
    expect(boundary.attributes("aria-label")).toBe("新对话分隔");
    expect(boundary.get(".new-conversation-label").text()).toBe("新对话");
    expect(wrapper.findAll(".conversation-boundary")).toHaveLength(1);

    // 只切请求上下文：共享会话被清空，聊天显示不受影响。
    expect(useInferenceConfig().toRequestMessages()).toEqual([]);

    // 调试参数与草稿保留。
    expect(wrapper.get("button.model-trigger").text()).toContain("new-session-model");
    expect(activeReasoningText(wrapper)).toBe("high");
    expect(composerValue(wrapper)).toBe("保留的草稿");

    mockStreamOnce();
    await sendDraft(wrapper, "新用户");
    const [, , , , requestMessages, , reasoning] = tauriMocks.sendInferenceStream.mock.calls[1];
    expect(requestMessages).toEqual([{ role: "user", content: "新用户" }]);
    expect(reasoning).toEqual({ kind: "discrete", value: "high" });
    expect(wrapper.findAll(".conversation-boundary")).toHaveLength(1);
    expect(wrapper.text()).toContain("旧用户");
    expect(wrapper.text()).toContain("旧回答");
  });

  it("only inserts another boundary after a new conversation completes", async () => {
    useSynchronousAnimationFrame();
    const wrapper = await mountAndLoadModels(["multiple-boundary-model"]);
    await completeChatTurn(wrapper, "第一段", "第一段回答");

    await wrapper.get("button.new-session-button").trigger("click");
    await nextTick();
    expect(wrapper.findAll(".conversation-boundary")).toHaveLength(1);
    expect(wrapper.get("button.new-session-button").attributes("disabled")).toBeDefined();

    await wrapper.get("button.new-session-button").trigger("click");
    await nextTick();
    expect(wrapper.findAll(".conversation-boundary")).toHaveLength(1);

    await completeChatTurn(wrapper, "第二段", "第二段回答");
    expect(wrapper.get("button.new-session-button").attributes("disabled")).toBeUndefined();
    await wrapper.get("button.new-session-button").trigger("click");
    await nextTick();

    expect(wrapper.findAll(".conversation-boundary")).toHaveLength(2);
    expect(wrapper.findAll(".user-message")).toHaveLength(2);
    expect(wrapper.findAll(".assistant-message")).toHaveLength(2);
  });
  it("disables 新会话 while a request is in flight", async () => {
    useSynchronousAnimationFrame();
    const capture = mockStreamOnce();
    const wrapper = await mountAndLoadModels(["inflight-model"]);
    await sendDraft(wrapper, "进行中");

    const newSessionButton = wrapper.get("button.new-session-button");
    expect(newSessionButton.attributes("disabled")).toBeDefined();
    await newSessionButton.trigger("click");
    await nextTick();
    expect(useInferenceConfig().toRequestMessages()).toEqual([{ role: "user", content: "进行中" }]);

    capture.resolveChat();
    await flushPromises();
    await nextTick();
    expect(wrapper.get("button.new-session-button").attributes("disabled")).toBeUndefined();
  });

  it("switches run mode per request and keeps the shared context", async () => {
    useSynchronousAnimationFrame();
    const wrapper = await mountAndLoadModels(["mode-model"]);
    await completeChatTurn(wrapper, "第一轮", "第一轮回答");

    expect(useInferenceConfig().runMode.value).toBe("chat");
    const modeTrigger = wrapper.get('button[aria-label="运行模式"]');
    expect(modeTrigger.text()).toBe("对话模式");
    await modeTrigger.trigger("click");
    await nextTick();
    expect(modeTrigger.attributes("aria-expanded")).toBe("true");
    await wrapper.get('.menu-item[data-mode="agent"]').trigger("click");
    await nextTick();
    expect(modeTrigger.text()).toBe("Agent 模式");
    expect(modeTrigger.attributes("aria-expanded")).toBe("false");
    expect(useInferenceConfig().runMode.value).toBe("agent");
    // 切换模式不清空上下文。
    expect(useInferenceConfig().toRequestMessages()).toEqual([
      { role: "user", content: "第一轮" },
      { role: "assistant", content: "第一轮回答" },
    ]);
    expect(wrapper.find(".user-message").exists()).toBe(true);

    const capture = mockAgentRunOnce();
    await sendDraft(wrapper, "Agent 轮");
    expect(tauriMocks.sendInferenceStream).toHaveBeenCalledTimes(1);
    expect(tauriMocks.runAgentMessage).toHaveBeenCalledTimes(1);
    const [, port, modelId, apiKey, messages, systemPrompt, effort] =
      tauriMocks.runAgentMessage.mock.calls[0];
    expect(port).toBe(18080);
    expect(modelId).toBe("mode-model");
    expect(apiKey).toBe("test-key");
    expect(messages).toEqual([
      { role: "user", content: "第一轮" },
      { role: "assistant", content: "第一轮回答" },
      { role: "user", content: "Agent 轮" },
    ]);
    expect(systemPrompt).toBe(expectedIdentityPrompt);
    expect(effort).toBeNull();

    capture.resolveAgent({
      stopped: false,
      messages: [{ role: "assistant", content: "Agent 回答" }],
    });
    await flushPromises();
    await nextTick();
    await wrapper.get('button[aria-label="运行模式"]').trigger("click");
    await nextTick();
    await wrapper.get('.menu-item[data-mode="chat"]').trigger("click");
    await nextTick();
    expect(wrapper.get('button[aria-label="运行模式"]').text()).toBe("对话模式");
    expect(useInferenceConfig().runMode.value).toBe("chat");
    expect(useInferenceConfig().toRequestMessages()).toEqual([
      { role: "user", content: "第一轮" },
      { role: "assistant", content: "第一轮回答" },
      { role: "user", content: "Agent 轮" },
      { role: "assistant", content: "Agent 回答" },
    ]);
  });

  it("renders an agent run as one assistant bubble with an inline tool timeline", async () => {
    useSynchronousAnimationFrame();
    const capture = mockAgentRunOnce();
    const wrapper = await mountAndLoadModels(["agent-model"]);
    await switchToAgentMode();
    await sendDraft(wrapper, "读文件");

    expect(wrapper.findAll(".assistant-message")).toHaveLength(1);
    capture.emit({ kind: "turnStart", turn: 1 });
    capture.emit({ kind: "reasoningDelta", text: "先看看文件" });
    capture.emit({ kind: "toolStart", id: "c1", name: "read", arguments: '{"path":"/tmp/a"}' });
    await flushPromises();
    await nextTick();

    let step = wrapper.get(".tool-step");
    expect(step.get(".tool-step-name").text()).toBe("read");
    expect(step.get(".tool-step-args").text()).toContain('"path":"/tmp/a"');
    expect(step.text()).toContain("进行中");
    expect(step.classes()).toContain("tool-step-running");
    expect(wrapper.get(".reasoning-text").text()).toBe("先看看文件");

    capture.emit({ kind: "toolEnd", id: "c1", status: "ok", summary: "文件内容" });
    await flushPromises();
    await nextTick();
    step = wrapper.get(".tool-step");
    expect(step.text()).toContain("成功");
    expect(step.get(".tool-step-summary").text()).toBe("文件内容");
    expect(step.classes()).toContain("tool-step-ok");

    capture.emit({ kind: "toolStart", id: "c2", name: "grep", arguments: '{"pattern":"x"}' });
    capture.emit({ kind: "toolEnd", id: "c2", status: "error", summary: "无权限" });
    capture.emit({ kind: "contentDelta", text: "最终回答" });
    await flushPromises();
    await nextTick();

    expect(wrapper.findAll(".tool-step")).toHaveLength(2);
    expect(wrapper.get(".tool-step-error").text()).toContain("失败");
    expect(wrapper.get(".response-text").text()).toBe("最终回答");
    // 整轮交互只在一个 assistant 气泡内。
    expect(wrapper.findAll(".assistant-message")).toHaveLength(1);

    capture.resolveAgent({
      stopped: false,
      messages: [
        {
          role: "assistant",
          content: "",
          tool_calls: [
            {
              id: "c1",
              type: "function",
              function: { name: "read", arguments: '{"path":"/tmp/a"}' },
            },
          ],
        },
        { role: "tool", content: "文件内容", tool_call_id: "c1" },
        { role: "assistant", content: "最终回答" },
      ],
    });
    await flushPromises();
    await nextTick();
    expect(wrapper.text()).toContain("200 OK");
    expect(useInferenceConfig().toRequestMessages()).toEqual([
      { role: "user", content: "读文件" },
      {
        role: "assistant",
        content: "",
        tool_calls: [
          {
            id: "c1",
            type: "function",
            function: { name: "read", arguments: '{"path":"/tmp/a"}' },
          },
        ],
      },
      { role: "tool", content: "文件内容", tool_call_id: "c1" },
      { role: "assistant", content: "最终回答" },
    ]);
  });

  it("renders a round-limit notice inside the agent bubble", async () => {
    useSynchronousAnimationFrame();
    const capture = mockAgentRunOnce();
    const wrapper = await mountAndLoadModels(["agent-budget"]);
    await switchToAgentMode();
    await sendDraft(wrapper, "跑满轮数");

    capture.emit({ kind: "contentDelta", text: "部分输出" });
    capture.emit({ kind: "notice", message: "已达轮数上限（30）" });
    await flushPromises();
    await nextTick();

    expect(wrapper.get(".tool-notice").text()).toContain("已达轮数上限");
    expect(wrapper.get(".response-text").text()).toBe("部分输出");
    expect(wrapper.findAll(".assistant-message")).toHaveLength(1);

    capture.resolveAgent({ stopped: false, messages: [] });
    await flushPromises();
  });

  it("marks a stopped agent run as cancelled and keeps the partial timeline", async () => {
    useSynchronousAnimationFrame();
    const capture = mockAgentRunOnce();
    const wrapper = await mountAndLoadModels(["agent-stop"]);
    await switchToAgentMode();
    await sendDraft(wrapper, "停止轮");

    capture.emit({ kind: "toolStart", id: "c1", name: "read", arguments: "{}" });
    await flushPromises();
    await nextTick();
    expect(wrapper.get(".tool-step").text()).toContain("进行中");

    await wrapper.find("button.send-button").trigger("click");
    await flushPromises();
    await nextTick();
    const requestId = tauriMocks.runAgentMessage.mock.calls[0][0];
    expect(tauriMocks.stopInferenceStream).toHaveBeenCalledWith(requestId);

    // 停止后后端迟到的 toolEnd(cancelled) 被终态过滤，步骤仍显示已取消。
    capture.emit({ kind: "toolEnd", id: "c1", status: "cancelled", summary: "" });
    capture.resolveAgent({ stopped: true, messages: [] });
    await flushPromises();
    await nextTick();

    expect(wrapper.find(".assistant-message .chat-bubble").classes()).toContain(
      "assistant-bubble-stopped",
    );
    expect(wrapper.text()).toContain("已停止⚪响应不完整");
    expect(wrapper.get(".tool-step").text()).toContain("已取消");
    // 被停止的运行不进入后续上下文，只有用户消息保留。
    expect(useInferenceConfig().toRequestMessages()).toEqual([{ role: "user", content: "停止轮" }]);
  });

  it("renders compact request controls and an icon-only circular composer action", async () => {
    const wrapper = await mountAndLoadModels(["compact-style"]);
    expect(wrapper.get(".model-control").find(".control-label").exists()).toBe(false);
    expect(wrapper.get(".model-control").attributes("aria-label")).toBeUndefined();

    const sendButton = wrapper.get("button.send-button");
    expect(sendButton.attributes("aria-label")).toBe("发送");
    expect(sendButton.find(".anticon-send").exists()).toBe(true);
    expect(sendButton.text()).toBe("");

    const themeCss = readFileSync("src/assets/theme.css", "utf8");
    const anchorCss = themeCss.match(/\n\.control-anchor \{[\s\S]*?\n\}/)?.[0] ?? "";
    const triggerCss = themeCss.match(/\n\.control-trigger \{[\s\S]*?\n\}/)?.[0] ?? "";
    const drawerCss = themeCss.match(/\n\.drawer \{[\s\S]*?\n\}/)?.[0] ?? "";
    const composerCss = themeCss.match(/\n\.chat-composer \{[\s\S]*?\n\}/)?.[0] ?? "";
    const buttonCss = themeCss.match(/\n\.send-button \{[\s\S]*?\n\}/);

    expect(anchorCss).toContain("flex: 0 0 auto");
    expect(triggerCss).toContain("height: var(--composer-control-size, 32px)");
    expect(drawerCss).toContain("position: absolute");
    expect(drawerCss).toContain("bottom: calc(100% + 10px)");
    const reasoningOptionsCss = themeCss.match(/\n\.reasoning-options \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(reasoningOptionsCss).toContain("flex-direction: column");
    expect(flatCss(themeCss)).not.toContain(
      ".chat-toolbar { flex-direction: column; align-items: stretch; }",
    );
    const identityDrawerCss = themeCss.match(/\n\.identity-drawer \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(identityDrawerCss).toContain("width: 480px");
    expect(identityDrawerCss).toContain("max-width: calc(100vw - 48px)");
    const modelDrawerCss = themeCss.match(/\n\.model-drawer \{[\s\S]*?\n\}/)?.[0] ?? "";
    expect(modelDrawerCss).toContain("width: 340px");
    expect(modelDrawerCss).toContain("max-width: calc(100vw - 48px)");

    expect(composerCss).toContain("--composer-control-size: 32px;");
    expect(buttonCss?.[0]).toContain("width: var(--composer-control-size, 32px)");
    expect(buttonCss?.[0]).toContain("height: var(--composer-control-size, 32px)");
    expect(buttonCss?.[0]).toContain("border-radius: 50%");

    expect(themeCss).toContain(".overview-shell,\n.inference-shell {");
    expect(themeCss).toContain("height: calc(100vh - 32px)");
    expect(themeCss).toContain(".inference-shell .debug-workbench {\n  flex: 1;");
    expect(themeCss).toContain(".chat-shell {\n  height: 100%;\n  min-height: 500px;");
    expect(themeCss).not.toContain("clamp(500px, calc(100vh - 360px), 720px)");
  });

  it("renders the Hermes Agent integration guide with a dynamic local endpoint", async () => {
    const wrapper = await mountAndLoadModels(["model-curl"]);
    wrapper.findComponent(Tabs).vm.$emit("update:activeKey", "integration");
    await nextTick();

    const renderedText = wrapper.text();
    expect(renderedText).toContain("Hermes Agent");
    expect(renderedText).toContain("Nous Research 开源自主 AI Agent");
    expect(renderedText).not.toContain("运行模型配置命令");
    expect(wrapper.find("a-steps").exists()).toBe(false);
    expect(renderedText).toContain("不要填写云端服务地址");

    const homeLink = wrapper.get('a[href="https://hermes-agent.nousresearch.com/"]');
    expect(homeLink.attributes("target")).toBe("_blank");
    expect(homeLink.attributes("rel")).toBe("noopener noreferrer");

    const configExample = wrapper.get("pre.client-config").text();
    expect(configExample).toContain("default: model-curl");
    expect(configExample).toContain("provider: custom");
    expect(configExample).toContain("base_url: http://127.0.0.1:18080/v1");
    expect(configExample).toContain("api_key: sk-************************************");

    expect(wrapper.text()).not.toContain("请先恢复网关运行状态、API Key 与模型清单。");
    expect(wrapper.find(".integration-panel .chat-gate").exists()).toBe(false);

    const themeCss = readFileSync("src/assets/theme.css", "utf8");
    const screenshot = wrapper.get("img.client-screenshot");
    const screenshotWrapCss = themeCss.match(/\n\.client-screenshot-wrap \{[\s\S]*?\}/);
    expect(screenshotWrapCss?.[0]).toContain("max-width: 100%");
    expect(screenshotWrapCss?.[0]).toContain("overflow: hidden");
    expect(screenshot.attributes("src")).toBeTruthy();
    expect(screenshot.attributes("alt")).toContain("Hermes Agent custom endpoint 配置示例");

    expect(wrapper.find(".hermes-mark").text()).toBe("H");
    expect(renderedText).not.toContain(["DeepSeek", "Client"].join(" "));
    expect(renderedText).toContain('"stream": true');
    expect(renderedText).toContain("curl -N");
  });

  it("shows three compatible APIs and a local cURL example for each call mode", async () => {
    const model = "team/o'reilly";
    const wrapper = await mountAndLoadModels([model]);
    wrapper.findComponent(Tabs).vm.$emit("update:activeKey", "integration");
    await nextTick();

    const integration = wrapper.get(".integration-panel");
    const compatibility = integration
      .findAll(".ant-descriptions-row")
      .find((row) => row.findAll("th").some((label) => label.text() === "兼容协议"));
    expect(compatibility?.text()).toContain("OpenAI Chat Completions");
    expect(compatibility?.text()).toContain("OpenAI Responses");
    expect(compatibility?.text()).toContain("Anthropic Messages");
    expect(compatibility?.text()).toContain("均支持文本流式与非流式调用");

    const [protocolSelect, modeSelect] = integration
      .get(".curl-example-controls")
      .findAllComponents(Select);
    for (const [protocol, path] of [
      ["chat_completions", "/chat/completions"],
      ["responses", "/responses"],
      ["messages", "/messages"],
    ]) {
      protocolSelect.vm.$emit("update:value", protocol);
      for (const stream of [true, false]) {
        modeSelect.vm.$emit("update:value", stream ? "stream" : "sync");
        await nextTick();
        const command = integration.get("pre.curl-example-command").text();
        expect(command.startsWith(stream ? "curl -N " : 'curl "')).toBe(true);
        expect(command).toContain("http://127.0.0.1:18080/v1" + path);
        expect(command).toContain("API_KEY");
        expect(command).not.toContain("test-key");
        const payload = JSON.parse(
          command.split("  -d '")[1].slice(0, -1).replaceAll("'\\''", "'"),
        );
        expect(payload).toMatchObject({ model, stream });
        if (protocol === "responses") {
          expect(payload.input).toBe("你好");
        } else {
          expect(payload.messages).toEqual([{ role: "user", content: "你好" }]);
        }
        if (protocol === "messages") {
          expect(command).toContain("x-api-key:");
          expect(command).toContain("anthropic-version: 2023-06-01");
          expect(payload.max_tokens).toBe(128);
        } else {
          expect(command).toContain("Authorization: Bearer");
        }
      }
    }
  });

  it("shows the integration readiness gate before TNG is running", async () => {
    tngRunningState.value = false;
    const wrapper = mountView();
    await flushPromises();
    wrapper.findComponent(Tabs).vm.$emit("update:activeKey", "integration");
    await nextTick();

    const gate = wrapper.get(".integration-panel .chat-gate");
    expect(gate.text()).toContain("当前无法发送推理请求");
    expect(gate.text()).toContain("请先恢复网关运行状态、API Key 与模型清单。");
  });

  it("shows an unavailable endpoint as unconfigured in the Hermes example", async () => {
    // 反代端点与模型发现是两条独立路径：这里两者都不可用。
    tauriMocks.proxyEndpoint.mockReset().mockResolvedValue([]);
    tauriMocks.discoverModels.mockReset().mockResolvedValue(null);
    const wrapper = mountView();
    await flushPromises();
    wrapper.findComponent(Tabs).vm.$emit("update:activeKey", "integration");
    await nextTick();

    const configExample = wrapper.get("pre.client-config").text();
    expect(configExample).toContain("default: 模型列表加载失败");
    expect(configExample).toContain("base_url: 未配置");
    expect(configExample).not.toContain("http://127.0.0.1:");
    expect(configExample).not.toContain("model-curl");
    const curlExample = wrapper.get("pre.curl-example-command").text();
    expect(curlExample).toContain("API_BASE_URL}");
    expect(curlExample).toContain("<MODEL_NAME>");
    expect(curlExample).not.toContain("127.0.0.1:8080");
  });

  it("keeps Hermes model discovery failures visible without inventing a model ID", async () => {
    tauriMocks.discoverModels.mockRejectedValueOnce(new Error("model discovery unavailable"));
    const wrapper = mountView();
    await flushPromises();
    wrapper.findComponent(Tabs).vm.$emit("update:activeKey", "integration");
    await nextTick();

    const configExample = wrapper.get("pre.client-config").text();
    expect(configExample).toContain("default: 模型列表加载失败");
    expect(configExample).toContain("base_url: http://127.0.0.1:18080/v1");
    expect(configExample).not.toContain("model-a");
    expect(configExample).not.toContain("model-curl");
    const curlExample = wrapper.get("pre.curl-example-command").text();
    expect(curlExample).toContain("http://127.0.0.1:18080/v1/chat/completions");
    expect(curlExample).toContain("<MODEL_NAME>");
    expect(curlExample).not.toContain("模型列表加载失败");
  });

  it("retries model discovery while the gateway keeps returning an empty list", async () => {
    vi.useFakeTimers({ now: 0 });
    tauriMocks.discoverModels.mockReset();
    tauriMocks.discoverModels.mockResolvedValueOnce([]);
    tauriMocks.discoverModels.mockResolvedValue(["model-a"]);

    mountView();
    await flushPromises();
    const inference = useInferenceConfig();
    expect(inference.modelDiscoveryState.value).toBe("loaded-empty");
    expect(inference.model.value).toBe("");

    // 远端模型可能晚于网关就绪：空清单不是终态。
    await vi.advanceTimersByTimeAsync(10_000);
    await flushPromises();

    expect(inference.modelDiscoveryState.value).toBe("loaded-nonempty");
    expect(inference.model.value).toBe("model-a");
    expect(tauriMocks.discoverModels.mock.calls.length).toBeGreaterThanOrEqual(2);
  });

  it("stops re-discovering once a model list is loaded", async () => {
    vi.useFakeTimers({ now: 0 });
    mountView();
    await flushPromises();

    await vi.advanceTimersByTimeAsync(30_000);
    await flushPromises();

    expect(tauriMocks.discoverModels).toHaveBeenCalledTimes(1);
  });

  it("does not repeat the discovery error toast on background retries", async () => {
    vi.useFakeTimers({ now: 0 });
    tauriMocks.discoverModels.mockReset();
    tauriMocks.discoverModels.mockRejectedValue(new Error("gateway down"));

    const wrapper = mountView();
    await flushPromises();
    expect(messageMocks.error).not.toHaveBeenCalled();
    expect(wrapper.find('[data-test="model-discovery-hint"]').text()).toContain("模型清单加载失败");

    await vi.advanceTimersByTimeAsync(20_000);
    await flushPromises();

    expect(messageMocks.error).not.toHaveBeenCalled();
  });
});
