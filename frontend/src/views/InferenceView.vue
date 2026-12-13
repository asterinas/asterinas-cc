<script setup lang="ts">
import {
  ref,
  computed,
  onMounted,
  onBeforeUnmount,
  onActivated,
  onDeactivated,
  nextTick,
  watch,
} from "vue";
import { message } from "ant-design-vue";
import {
  ExperimentOutlined,
  InfoCircleOutlined,
  LockOutlined,
  SendOutlined,
  SafetyCertificateOutlined,
  CloudServerOutlined,
  ApiOutlined,
  StopOutlined,
  CheckCircleOutlined,
} from "@ant-design/icons-vue";
import { useInferenceConfig } from "../composables/useInferenceConfig";
import { useIngressState } from "../composables/useIngressState";
import { useTngConfig } from "../composables/useTngConfig";
import {
  discoverModels,
  proxyDiagnostics,
  proxyEndpoint,
  runAgentMessage,
  sendInferenceStream,
  stopInferenceStream,
  type InferenceEvent,
  type ProxyDiagnostics,
  type ToolStatus,
} from "../tauri";
import ArchitectureFlow from "../components/ArchitectureFlow.vue";
import ProtectionItem from "../components/ProtectionItem.vue";
import SecurityDemo from "../components/SecurityDemo.vue";
import hermesAgentConfigImage from "../assets/hermes-agent-config.png";

defineOptions({ name: "InferenceView" });

const {
  apiKey,
  model,
  modelIds,
  modelDiscoveryState,
  selectModel,
  replaceModelList,
  startModelDiscovery,
  failModelDiscovery,
  runMode,
  selectRunMode,
  appendSessionMessage,
  toRequestMessages,
  newSession,
} = useInferenceConfig();
const { tngRunning } = useIngressState();
const { serializeCurrent } = useTngConfig();

type InferenceChatTab = "request" | "integration" | "security" | "security-demo";
type RunStatus = "streaming" | "complete" | "failed" | "stopped";

interface UserChatMessage {
  id: string;
  role: "user";
  content: string;
}

/** 时间线片段：按到达顺序承载推理文本、工具步骤、终止摘要与最终回答。 */
interface ReasoningEntry {
  kind: "reasoning";
  text: string;
}
interface ContentEntry {
  kind: "content";
  text: string;
}
interface ToolEntry {
  kind: "tool";
  id: string;
  name: string;
  arguments: string;
  status: ToolStatus;
  summary: string;
}
interface NoticeEntry {
  kind: "notice";
  message: string;
}
type TimelineEntry = ReasoningEntry | ContentEntry | ToolEntry | NoticeEntry;

/**
 * 两种模式共用同一种 assistant 气泡结构：整轮交互都收在 `timeline` 里，因此 Agent 模式
 * 的多轮推理与工具调用不会拆成多个气泡。
 */
interface AssistantChatMessage {
  id: string;
  role: "assistant";
  status: RunStatus;
  timeline: TimelineEntry[];
  diagnostic?: string;
}

interface ConversationBoundaryMessage {
  id: string;
  role: "boundary";
}

type ChatMessage = UserChatMessage | AssistantChatMessage | ConversationBoundaryMessage;

const activeTab = ref<InferenceChatTab>("request");
const draft = ref("");
const messages = ref<ChatMessage[]>([]);
const sending = ref(false);
const activeAssistantId = ref<string | undefined>(undefined);
const transcriptEl = ref<HTMLElement | null>(null);
const proxyPort = ref<number | null>(null);
const diagnosticsSnapshot = ref<ProxyDiagnostics | null>(null);
let proxyTimer: number | undefined;
let scrollFrame: number | undefined;
let messageSequence = 0;

const thinkingLevels = [
  { value: 0, label: "关", effort: "none" },
  { value: 1, label: "低", effort: "low" },
  { value: 2, label: "中", effort: "medium" },
  { value: 3, label: "高", effort: "high" },
] as const;
const thinkingLevel = ref(2);
const thinkingMarks: Record<number, string> = { 0: "关", 1: "低", 2: "中", 3: "高" };
const agentModeEnabled = computed({
  get: () => runMode.value === "agent",
  set: (enabled: boolean) => selectRunMode(enabled ? "agent" : "chat"),
});

/** 调试页专属身份提示词。文本保持原样，不在渲染或发送前做 trim/格式化。 */
const DEFAULT_IDENTITY_PROMPT = `你是由蚂蚁密算公司提供的密态推理方案驱动的 AI Agent。
本应用中的 Agent 框架运行在用户终端上，处于用户信任域内，但在可信执行环境（TEE）之外。Agent 的编排和本地工具调用（例如文件读取、目录浏览、内容搜索）都发生在用户本地环境中，工具访问到的本地数据、工具参数与工具结果不受 TEE 保护。
TEE（可信执行环境）是处理器提供的隔离运行区域，区域外的操作系统、平台运维和硬件管理员无法读取其中的明文数据。TNG（Trusted Network Gateway，可信网络网关）位于用户终端与远端推理服务之间，负责转发推理请求。建立加密链路前，它会通过远程证明校验对端确实运行在符合预期的 TEE 中，运行代码的度量（可验证摘要）和服务身份均可信；验证失败即拒绝通信，后续传输保持加密并绑定到该已验证环境。
模型的推理请求与推理计算在该 TEE 中完成。在 TEE 内部，用户提示词、推理中间过程和模型输出都在加密状态下处理和传输，不会以明文泄露给推理宿主机操作系统、平台运维人员或硬件管理员；工具结果进入推理请求后，也只在 TEE 内处理和传输时受到保护。
需要使用本地工具时，你应主动提醒用户确认工具范围和数据的敏感程度，避免读取不必要的敏感文件或目录。
说明身份或运行背景时，可以描述自己运行在由远程证明验证的密态推理环境中，并说明 Agent 的工具执行发生在用户本地环境；但不要虚构具体硬件型号、证明服务实现细节或其他未提供的体系结构信息。`;

const identityPromptEnabled = ref(true);
const identityPrompt = ref(DEFAULT_IDENTITY_PROMPT);
const identityPromptEditorOpen = ref(false);
const thinkingEffort = computed(() => thinkingLevels[thinkingLevel.value].effort);

function nextId(prefix: "user" | "assistant" | "boundary"): string {
  messageSequence += 1;
  return `${prefix}-${messageSequence}`;
}

/** 模型发现的重试间隔：远端模型可能比网关晚就绪，空清单不是终态。 */
const MODEL_DISCOVERY_RETRY_MS = 10_000;
let modelDiscoveryInFlight = false;
let lastModelDiscoveryAt = 0;

/**
 * 刷新模型清单。
 *
 * 直接问入口 origin，不经过反代：模型发现与 TNG 是否运行无关，因此不等反代端口。
 * `silent` 用于后台重试：不切到加载态、失败也不弹提示，避免服务端短暂不可用期间刷屏。
 */
async function refreshModels(silent = false): Promise<void> {
  if (modelDiscoveryInFlight) return;
  modelDiscoveryInFlight = true;
  lastModelDiscoveryAt = Date.now();
  if (!silent) startModelDiscovery();
  try {
    const ids = await discoverModels(serializeCurrent());
    if (ids === null) {
      // 还没有可用入口：这是配置状态，不是请求失败。
      failModelDiscovery();
    } else {
      replaceModelList(ids);
    }
  } catch (error) {
    failModelDiscovery();
    if (!silent) message.error(`模型列表加载失败: ${String(error)}`);
  } finally {
    modelDiscoveryInFlight = false;
  }
}

/** 清单为空或失败时按间隔重试：服务端恢复后无需用户手动刷新或重启页面。 */
function retryModelDiscovery(): void {
  if (modelDiscoveryInFlight) return;
  if (modelDiscoveryState.value === "loaded-nonempty") return;
  if (Date.now() - lastModelDiscoveryAt < MODEL_DISCOVERY_RETRY_MS) return;
  void refreshModels(true);
}

async function fetchProxy() {
  try {
    const eps = await proxyEndpoint();
    proxyPort.value = eps?.[0]?.port ?? null;
  } catch {
    proxyPort.value = null;
  }
  try {
    diagnosticsSnapshot.value = await proxyDiagnostics();
  } catch {
    diagnosticsSnapshot.value = null;
  }
  retryModelDiscovery();
}

// 入口配置变化后可用模型可能不同：静默重取，避免用户看到过期清单。
watch(
  () => serializeCurrent(),
  () => void refreshModels(true),
);

onMounted(() => {
  void refreshModels();
  void fetchProxy();
  proxyTimer = window.setInterval(() => void fetchProxy(), 2000);
});
onActivated(() => {
  void nextTick(scrollToBottom);
  // 页面被 keep-alive 缓存：重新进入时要补一次，否则空清单会一直停留。
  retryModelDiscovery();
});
onDeactivated(() => {
  // Deliberately empty: switching pages must not reset state, stop timers,
  // or cancel an in-flight stream.
});
onBeforeUnmount(() => {
  if (proxyTimer) window.clearInterval(proxyTimer);
  if (scrollFrame) window.cancelAnimationFrame(scrollFrame);
});

const localEndpoint = computed(() =>
  proxyPort.value !== null ? `http://127.0.0.1:${proxyPort.value}/v1` : "未配置",
);

const modelOptions = computed(() =>
  modelIds.value.map((modelId) => ({ value: modelId, label: modelId })),
);

/** 反代本地状态：只看当前会话句柄，不代表模型授权或远端健康。 */
const proxyDiagnosticsState = computed(() => {
  const snapshot = diagnosticsSnapshot.value;
  if (!snapshot?.proxy_running) return "停止";
  const hasFailure =
    snapshot.identity_rejected_total > 0 ||
    snapshot.payload_rejected_total > 0 ||
    snapshot.discovery_failure_total > 0 ||
    snapshot.upstream_failure_total > 0;
  return hasFailure ? "错误" : "运行";
});

const proxyDiagnosticsStateClass = computed(() => {
  const state = proxyDiagnosticsState.value;
  if (state === "错误") return "proxy-stats-error";
  if (state === "运行") return "proxy-stats-running";
  return "proxy-stats-stopped";
});

const proxyDiagnosticCounters = computed(() => [
  { label: "身份通过", value: diagnosticsSnapshot.value?.identity_valid_total ?? 0 },
  { label: "身份拒绝", value: diagnosticsSnapshot.value?.identity_rejected_total ?? 0 },
  { label: "请求过大", value: diagnosticsSnapshot.value?.payload_rejected_total ?? 0 },
  { label: "发现成功", value: diagnosticsSnapshot.value?.discovery_success_total ?? 0 },
  { label: "发现失败", value: diagnosticsSnapshot.value?.discovery_failure_total ?? 0 },
  { label: "被拒绝路由", value: diagnosticsSnapshot.value?.route_rejected_total ?? 0 },
  { label: "上游失败", value: diagnosticsSnapshot.value?.upstream_failure_total ?? 0 },
]);

/** 搜索只用于过滤服务端返回的选项；任意输入文本永远不会成为模型 ID。 */
const filterModelOption = (input: string, option: unknown): boolean => {
  const label = (option as { label?: unknown } | undefined)?.label;
  return typeof label === "string" && label.toLowerCase().includes(input.toLowerCase());
};

const modelStateMessage = computed(() => {
  switch (modelDiscoveryState.value) {
    case "loading":
      return "正在获取模型列表…";
    case "loaded-empty":
      return "未检测到密态模型";
    case "failed":
      return "模型列表加载失败";
    default:
      return "";
  }
});

const canSelectModel = computed(() => modelDiscoveryState.value === "loaded-nonempty");
const usable = computed(
  () => tngRunning.value && !!apiKey.value && canSelectModel.value && !!model.value,
);

const exampleText = "你好";
const exampleMessages = [{ role: "user", content: exampleText }];
const openAiExampleHeader = "Authorization: Bearer ${API_KEY}";
const curlProtocols = {
  chat_completions: {
    label: "OpenAI Chat Completions",
    path: "/chat/completions",
    headers: [openAiExampleHeader],
    input: { messages: exampleMessages },
  },
  responses: {
    label: "OpenAI Responses",
    path: "/responses",
    headers: [openAiExampleHeader],
    input: { input: exampleText },
  },
  messages: {
    label: "Anthropic Messages",
    path: "/messages",
    headers: ["x-api-key: ${API_KEY}", "anthropic-version: 2023-06-01"],
    input: { messages: exampleMessages, max_tokens: 128 },
  },
};
const curlProtocolOptions = Object.entries(curlProtocols).map(([value, { label }]) => ({
  value,
  label,
}));
const curlModeOptions = [
  { value: "stream", label: "流式" },
  { value: "sync", label: "非流式" },
];
const curlProtocol = ref<keyof typeof curlProtocols>("chat_completions");
const curlMode = ref("stream");
const curlExampleModel = computed(() => (canSelectModel.value ? model.value : ""));
const curlModelPlaceholder = "<MODEL_NAME>";

const curlExample = computed(() => {
  const protocol = curlProtocols[curlProtocol.value];
  const stream = curlMode.value === "stream";
  const baseUrl = proxyPort.value === null ? "${API_BASE_URL}" : localEndpoint.value;
  const body = JSON.stringify(
    {
      model: curlExampleModel.value || curlModelPlaceholder,
      ...protocol.input,
      stream,
    },
    null,
    2,
  );
  const shellBody = body.replaceAll("'", "'\\''");
  return [
    `curl${stream ? " -N" : ""} "${baseUrl}${protocol.path}"`,
    ...protocol.headers.map((header) => `  -H "${header}"`),
    "  -H 'Content-Type: application/json'",
    `  -d '${shellBody}'`,
  ].join(" \\" + "\n");
});

const hermesAgentConfig = computed(
  () => `model:
  default: ${modelStateMessage.value || model.value}
  provider: custom
  base_url: ${localEndpoint.value}
  api_key: sk-************************************`,
);

function findAssistant(id: string): AssistantChatMessage | undefined {
  const found = messages.value.find((chatMessage) => chatMessage.id === id);
  return found?.role === "assistant" ? found : undefined;
}

function scrollToBottom(): void {
  const el = transcriptEl.value;
  if (el) el.scrollTop = el.scrollHeight;
}

function scheduleScrollToBottom(): void {
  void nextTick(() => {
    if (scrollFrame !== undefined) return;
    scrollFrame = window.requestAnimationFrame(() => {
      scrollFrame = undefined;
      scrollToBottom();
    });
  });
}

/** 气泡内是否已出现可见文本（reasoning 或 content）。 */
function hasVisibleOutput(turn: AssistantChatMessage): boolean {
  return turn.timeline.some((entry) => entry.kind === "reasoning" || entry.kind === "content");
}

function hasContentEntry(turn: AssistantChatMessage): boolean {
  return turn.timeline.some((entry) => entry.kind === "content");
}

function contentText(turn: AssistantChatMessage): string {
  return turn.timeline
    .filter((entry): entry is ContentEntry => entry.kind === "content")
    .map((entry) => entry.text)
    .join("");
}

/** 尚无任何输出文本且仍在进行中：在流式光标位置固定显示 `▶解密中`。 */
function showDecrypting(turn: AssistantChatMessage): boolean {
  return turn.status === "streaming" && !hasVisibleOutput(turn);
}

/** 已出现输出文本且仍在进行中：在文本末尾跟随一个流式光标。 */
function showStreamingCaret(turn: AssistantChatMessage): boolean {
  return turn.status === "streaming" && hasVisibleOutput(turn);
}

function showEmptyAnswer(turn: AssistantChatMessage): boolean {
  return (turn.status === "complete" || turn.status === "failed") && !hasContentEntry(turn);
}

/** 把连续的同类型文本增量合并到同一条时间线片段，保持到达顺序。 */
function appendTextTail(
  turn: AssistantChatMessage,
  kind: "reasoning" | "content",
  text: string,
): void {
  const tail = turn.timeline[turn.timeline.length - 1];
  if (tail && tail.kind === kind) {
    tail.text += text;
    return;
  }
  turn.timeline.push({ kind, text });
}

/** 统一事件 reducer：两种模式共用，按 `kind` 分派到同一条时间线。 */
function applyEvent(id: string, event: InferenceEvent): void {
  const turn = findAssistant(id);
  if (!turn || turn.status !== "streaming") return;
  switch (event.kind) {
    case "turnStart":
      break;
    case "reasoningDelta":
      if (event.text.length > 0) appendTextTail(turn, "reasoning", event.text);
      break;
    case "contentDelta":
      if (event.text.length > 0) appendTextTail(turn, "content", event.text);
      break;
    case "toolStart":
      turn.timeline.push({
        kind: "tool",
        id: event.id,
        name: event.name,
        arguments: event.arguments,
        status: "running",
        summary: "",
      });
      break;
    case "toolEnd": {
      const step = turn.timeline.find((entry) => entry.kind === "tool" && entry.id === event.id);
      if (step && step.kind === "tool") {
        step.status = event.status;
        step.summary = event.summary;
      }
      break;
    }
    case "notice":
      turn.timeline.push({ kind: "notice", message: event.message });
      break;
    case "done":
      break;
    case "error":
      break;
    default:
      break;
  }
  scheduleScrollToBottom();
}

function finalizeComplete(id: string): void {
  const turn = findAssistant(id);
  if (!turn || turn.status !== "streaming") return;
  turn.status = "complete";
  releaseSendLock(id);
  scheduleScrollToBottom();
}

function finalizeStopped(id: string): void {
  const turn = findAssistant(id);
  if (!turn || turn.status !== "streaming") return;
  turn.status = "stopped";
  turn.diagnostic = undefined;
  // 停止即把仍在执行的工具步骤就地标记为已取消：后端随之推送的迟到
  // toolEnd（以及迟到文本增量）会被终态过滤掉，不改变这里的呈现。
  for (const entry of turn.timeline) {
    if (entry.kind === "tool" && entry.status === "running") entry.status = "cancelled";
  }
  releaseSendLock(id);
  scheduleScrollToBottom();
}

function finalizeFailure(id: string, diagnostic: string): void {
  const turn = findAssistant(id);
  if (!turn || turn.status !== "streaming") return;
  turn.status = "failed";
  turn.diagnostic = diagnostic;
  releaseSendLock(id);
  scheduleScrollToBottom();
}

function releaseSendLock(id: string): void {
  if (activeAssistantId.value === id) {
    activeAssistantId.value = undefined;
    sending.value = false;
  }
}

async function onSend(): Promise<void> {
  if (sending.value) return;
  if (!usable.value) {
    message.warning(
      "请先在「概览」启动 TNG 网关（显示运行）、在「设置」配置 API Key，并确认存在可用的密态模型",
    );
    return;
  }
  if (!draft.value.trim()) {
    message.warning("请输入消息内容");
    return;
  }
  if (proxyPort.value === null) {
    message.warning("网关对外端口未就绪，无法发送");
    return;
  }

  const originalInput = draft.value;
  // 模式按请求生效：本轮在发起时快照，之后切换模式不影响它。
  const mode = runMode.value;
  // 请求上下文取共享会话逐字副本，再追加本轮用户输入原文（不 trim）。
  const requestMessages = toRequestMessages();
  requestMessages.push({ role: "user", content: originalInput });

  // 只在发起发送时读取一次，生成参数快照；后续 UI 开关或编辑不影响进行中请求。
  const systemPrompt = identityPromptEnabled.value ? identityPrompt.value : null;

  const userTurn: UserChatMessage = { id: nextId("user"), role: "user", content: originalInput };
  const assistantId = nextId("assistant");
  const assistantTurn: AssistantChatMessage = {
    id: assistantId,
    role: "assistant",
    status: "streaming",
    timeline: [],
  };
  messages.value.push(userTurn, assistantTurn);
  draft.value = "";
  sending.value = true;
  activeAssistantId.value = assistantId;
  // 用户消息一旦发出就进入共享会话（无论本轮最终是完成、停止还是失败），
  // 使下一轮上下文始终包含用户已经说过的内容。
  appendSessionMessage({ role: "user", content: originalInput });
  scheduleScrollToBottom();

  try {
    if (mode === "agent") {
      const result = await runAgentMessage(
        assistantId,
        proxyPort.value,
        model.value,
        apiKey.value,
        requestMessages,
        systemPrompt,
        thinkingEffort.value,
        (event) => applyEvent(assistantId, event),
      );
      const turn = findAssistant(assistantId);
      if (!turn || turn.status !== "streaming") return;
      if (result.stopped) {
        finalizeStopped(assistantId);
        return;
      }
      for (const produced of result.messages) appendSessionMessage(produced);
      finalizeComplete(assistantId);
      return;
    }

    const outcome = await sendInferenceStream(
      assistantId,
      proxyPort.value,
      model.value,
      apiKey.value,
      requestMessages,
      systemPrompt,
      thinkingEffort.value,
      (event) => applyEvent(assistantId, event),
    );
    const turn = findAssistant(assistantId);
    if (!turn || turn.status !== "streaming") return;
    if (outcome === "stopped") {
      finalizeStopped(assistantId);
      return;
    }
    const content = contentText(turn);
    if (content.length > 0) appendSessionMessage({ role: "assistant", content });
    finalizeComplete(assistantId);
  } catch (error) {
    finalizeFailure(assistantId, String(error));
  }
}

/** 用户主动停止：本地先进入 stopped 终态，再请求后端取消并忽略迟到增量。 */
async function onStop(): Promise<void> {
  const id = activeAssistantId.value;
  if (!id || !sending.value) return;
  const turn = findAssistant(id);
  if (!turn || turn.status !== "streaming") return;
  finalizeStopped(id);
  try {
    await stopInferenceStream(id);
  } catch (error) {
    message.error(`停止推理请求失败: ${String(error)}`);
  }
}

/**
 * 与旧「重置」一致的可交互条件：进行中不可用；末尾已经是分隔线时不可重复插入。
 */
const canNewSession = computed(() => {
  if (sending.value) return false;
  const latestMessage = messages.value[messages.value.length - 1];
  return latestMessage !== undefined && latestMessage.role !== "boundary";
});

/**
 * 新会话：在 transcript 末尾插入一条 `新对话` 分隔线，并清空共享会话（即下一轮请求的
 * 上下文）。既有的聊天记录仍保留显示，模型清单/选中模型/思考强度/身份注入/草稿也保留。
 */
function onNewSession(): void {
  if (!canNewSession.value) return;
  newSession();
  messages.value.push({ id: nextId("boundary"), role: "boundary" });
  scheduleScrollToBottom();
}

function assistantStatusMeta(turn: AssistantChatMessage): { color: string; text: string } {
  switch (turn.status) {
    case "streaming":
      return hasVisibleOutput(turn)
        ? { color: "processing", text: "生成中" }
        : { color: "processing", text: "解密中" };
    case "complete":
      return { color: "success", text: "200 OK" };
    case "failed":
      return { color: "error", text: "请求失败" };
    case "stopped":
      return { color: "warning", text: "已停止⚪响应不完整" };
  }
}

function assistantStatusDetail(turn: AssistantChatMessage): string {
  switch (turn.status) {
    case "streaming":
      return hasVisibleOutput(turn) ? "正在生成，响应已在本地解密" : "正在解密响应";
    case "complete":
      return "响应已在本地解密";
    case "stopped":
      return "用户停止了本轮生成";
    case "failed":
      return hasVisibleOutput(turn) ? "响应不完整（已保留部分输出）" : "流中断，未收到可显示输出";
  }
}

function toolStatusMeta(status: ToolStatus): { color: string; text: string } {
  switch (status) {
    case "running":
      return { color: "processing", text: "进行中" };
    case "ok":
      return { color: "success", text: "成功" };
    case "error":
      return { color: "error", text: "失败" };
    case "cancelled":
      return { color: "warning", text: "已取消" };
  }
}

/** 正常对话的进行中与完整状态共用淡绿色；停止和失败使用专用警示色。 */
function assistantBubbleClass(status: RunStatus): string {
  if (status === "complete") return "assistant-bubble-complete";
  if (status === "stopped") return "assistant-bubble-stopped";
  if (status === "failed") return "assistant-bubble-failed";
  return "assistant-bubble-pending";
}
</script>

<template>
  <div class="full-width inference-shell" style="max-width: 1540px; margin: 0 auto">
    <!-- PageHeader -->
    <div
      class="page-header"
      style="display: flex; justify-content: space-between; align-items: flex-start"
    >
      <div>
        <h3 style="margin: 0 0 4px; font-size: 24px; font-weight: 650">密态推理调试</h3>
        <span style="color: var(--text-secondary)"
          >在一个场景内完成多轮推理对话、AI 客户端接入和安全机制了解。</span
        >
      </div>
      <a-tag><InfoCircleOutlined /> 演示与接入工具</a-tag>
    </div>

    <a-card class="debug-workbench" :bordered="false">
      <a-tabs v-model:activeKey="activeTab" size="large">
        <template #rightExtra>
          <div
            v-if="activeTab !== 'security-demo'"
            class="proxy-stats"
            aria-label="代理统计"
            :title="'仅当前客户端反代会话的进程内观测，不外发 collector，不代表模型授权或远端健康。'"
          >
            <span class="proxy-stats-title" aria-hidden="true">
              <span>代理</span>
              <span>状态</span>
            </span>
            <span class="proxy-stats-state" :class="proxyDiagnosticsStateClass">
              {{ proxyDiagnosticsState }}
            </span>
            <template v-for="item in proxyDiagnosticCounters" :key="item.label">
              <span class="proxy-stats-label">{{ item.label }}</span>
              <span class="proxy-stats-value">{{ item.value }}</span>
            </template>
          </div>
        </template>

        <!-- Tab: 请求调试 -->
        <a-tab-pane key="request" tab="请求调试">
          <div class="chat-shell">
            <div class="chat-toolbar">
              <a-button
                class="new-session-button"
                :disabled="!canNewSession"
                aria-label="新会话"
                title="新会话"
                @click="onNewSession()"
              >
                新会话
              </a-button>
              <div class="model-control">
                <a-select
                  :value="model"
                  :options="modelOptions"
                  :disabled="!canSelectModel"
                  :placeholder="modelStateMessage"
                  :allow-clear="false"
                  show-search
                  :filter-option="filterModelOption"
                  aria-label="选择推理模型"
                  @update:value="selectModel"
                />
              </div>
              <div class="identity-control">
                <div class="identity-editor-anchor">
                  <div class="identity-controls-row">
                    <span class="control-label"
                      >注入<button
                        type="button"
                        class="identity-label-trigger"
                        aria-label="编辑身份提示词"
                        @click="identityPromptEditorOpen = !identityPromptEditorOpen"
                      >
                        身份
                      </button></span
                    >
                    <a-switch v-model:checked="identityPromptEnabled" aria-label="注入身份" />
                  </div>
                  <Transition name="identity-editor">
                    <div
                      v-if="identityPromptEditorOpen"
                      class="identity-editor-backdrop identity-editor-overlay"
                      role="dialog"
                      aria-label="编辑身份提示词"
                    >
                      <a-textarea
                        v-model:value="identityPrompt"
                        class="identity-prompt-textarea"
                        :auto-size="{ minRows: 4, maxRows: 12 }"
                        autocapitalize="off"
                        autocorrect="off"
                        spellcheck="false"
                      />
                    </div>
                  </Transition>
                </div>
              </div>
              <div class="thinking-control">
                <span class="control-label">思考强度</span>
                <a-slider
                  v-model:value="thinkingLevel"
                  class="thinking-slider"
                  :min="0"
                  :max="3"
                  :step="1"
                  :marks="thinkingMarks"
                  :tooltip-open="false"
                />
              </div>
            </div>

            <div class="small-text" style="color: var(--text-secondary); margin-bottom: 8px">
              API 协议：OpenAI Chat Completions · 调用方式：流式
            </div>

            <a-alert
              v-if="!usable"
              class="chat-gate"
              type="warning"
              show-icon
              message="当前无法发送推理请求"
              description="请先恢复网关运行状态、API Key 与模型清单。"
            />

            <div ref="transcriptEl" class="chat-transcript" aria-label="密态推理对话记录">
              <div v-if="messages.length === 0" class="empty-chat">
                <ExperimentOutlined />
                <span>发送一条消息，开始多轮密态推理验证</span>
              </div>
              <template v-else>
                <template v-for="chatMessage in messages" :key="chatMessage.id">
                  <div
                    v-if="chatMessage.role === 'boundary'"
                    class="conversation-boundary"
                    aria-label="新对话分隔"
                  >
                    <span class="new-conversation-label">新对话</span>
                  </div>
                  <div v-else-if="chatMessage.role === 'user'" class="chat-message user-message">
                    <div class="chat-bubble user-bubble">
                      {{ chatMessage.content }}
                    </div>
                  </div>
                  <div v-else class="chat-message assistant-message">
                    <div
                      :class="[
                        'chat-bubble',
                        'assistant-bubble',
                        assistantBubbleClass(chatMessage.status),
                      ]"
                    >
                      <div class="assistant-meta">
                        <a-tag :color="assistantStatusMeta(chatMessage).color">
                          {{ assistantStatusMeta(chatMessage).text }}
                        </a-tag>
                        <span>{{ assistantStatusDetail(chatMessage) }}</span>
                      </div>

                      <div
                        v-if="showDecrypting(chatMessage)"
                        class="assistant-decrypting"
                        role="status"
                        aria-label="解密中"
                      >
                        <span class="decrypting-indicator">▶解密中</span>
                      </div>

                      <template
                        v-for="(entry, entryIndex) in chatMessage.timeline"
                        :key="`${chatMessage.id}-${entryIndex}`"
                      >
                        <section v-if="entry.kind === 'reasoning'" class="reasoning-block">
                          <span class="section-label">思考过程</span>
                          <p class="reasoning-text">{{ entry.text }}</p>
                        </section>
                        <section v-else-if="entry.kind === 'content'" class="assistant-content">
                          <span class="section-label">最终回答</span>
                          <p class="response-text">{{ entry.text }}</p>
                        </section>
                        <section
                          v-else-if="entry.kind === 'tool'"
                          class="tool-step"
                          :class="`tool-step-${entry.status}`"
                        >
                          <div class="tool-step-head">
                            <span class="tool-step-name">{{ entry.name }}</span>
                            <a-tag :color="toolStatusMeta(entry.status).color">
                              {{ toolStatusMeta(entry.status).text }}
                            </a-tag>
                          </div>
                          <p v-if="entry.arguments" class="tool-step-args">{{ entry.arguments }}</p>
                          <p v-if="entry.summary" class="tool-step-summary">{{ entry.summary }}</p>
                        </section>
                        <a-alert
                          v-else
                          class="tool-notice"
                          type="warning"
                          show-icon
                          :message="entry.message"
                        />
                      </template>

                      <span
                        v-if="showStreamingCaret(chatMessage)"
                        class="streaming-caret"
                        aria-hidden="true"
                        >▍</span
                      >

                      <section v-if="showEmptyAnswer(chatMessage)" class="assistant-content">
                        <span class="section-label">最终回答</span>
                        <p class="empty-assistant-text">尚未返回最终回答</p>
                      </section>

                      <pre
                        v-if="chatMessage.status === 'failed' && chatMessage.diagnostic"
                        class="code-block assistant-debug"
                        >{{ chatMessage.diagnostic }}</pre>
                    </div>
                  </div>
                </template>
              </template>
            </div>

            <div class="chat-composer">
              <div class="run-mode-control">
                <a-switch
                  v-model:checked="agentModeEnabled"
                  aria-label="运行模式"
                  checked-children="Agent 模式"
                  un-checked-children="对话模式"
                />
              </div>
              <a-textarea
                v-model:value="draft"
                class="prompt-textarea"
                :auto-size="{ minRows: 1, maxRows: 8 }"
                autocapitalize="off"
                autocorrect="off"
                spellcheck="false"
                placeholder="输入消息，Enter 发送，Shift+Enter 换行"
                @keydown.enter.exact.prevent="onSend"
              />
              <a-button
                :type="sending ? 'default' : 'primary'"
                :class="['send-button', { 'stop-button': sending }]"
                :disabled="!sending && !usable"
                :aria-label="sending ? '停止' : '发送'"
                :title="sending ? '停止' : '发送'"
                @click="sending ? onStop() : onSend()"
              >
                <span v-if="sending" class="stop-square-icon" aria-hidden="true"></span>
                <SendOutlined v-else />
              </a-button>
            </div>
          </div>
        </a-tab-pane>

        <!-- Tab: AI 客户端接入 -->
        <a-tab-pane key="integration" tab="AI 客户端接入">
          <div class="integration-panel" style="padding: 2px">
            <a-alert
              type="info"
              showIcon
              message="客户端通过本地 TNG Gateway 访问密态大模型"
              description="客户端只连接 127.0.0.1，不直接访问云端。RIVS 与推理网关域名均由网关内置。"
            />
            <a-descriptions class="section-card" :column="2" bordered style="margin-top: 16px">
              <a-descriptions-item label="API Base URL">{{ localEndpoint }}</a-descriptions-item>
              <a-descriptions-item label="网关状态">
                <a-badge
                  :status="tngRunning ? 'success' : 'error'"
                  :text="tngRunning ? '运行中' : '未运行'"
                />
              </a-descriptions-item>
              <a-descriptions-item label="监听范围"
                ><a-tag color="blue">仅本机 127.0.0.1</a-tag></a-descriptions-item
              >
              <a-descriptions-item label="兼容协议">
                <div v-for="option in curlProtocolOptions" :key="option.value">
                  {{ option.label }}
                </div>
                <div class="small-text integration-note">均支持文本流式与非流式调用</div>
              </a-descriptions-item>
            </a-descriptions>
            <a-alert
              v-if="!usable"
              class="chat-gate"
              type="warning"
              show-icon
              message="当前无法发送推理请求"
              description="请先恢复网关运行状态、API Key 与模型清单。"
            />
            <section class="client-guide curl-example" aria-labelledby="curl-example-heading">
              <h4 id="curl-example-heading">cURL 请求示例</h4>
              <div class="curl-example-controls">
                <div class="curl-example-field">
                  <label for="curl-example-protocol">API 协议</label>
                  <a-select
                    id="curl-example-protocol"
                    v-model:value="curlProtocol"
                    :options="curlProtocolOptions"
                    aria-label="API 协议"
                  />
                </div>
                <div class="curl-example-field">
                  <label for="curl-example-mode">调用方式</label>
                  <a-select
                    id="curl-example-mode"
                    v-model:value="curlMode"
                    :options="curlModeOptions"
                    aria-label="调用方式"
                  />
                </div>
              </div>
              <pre class="code-block curl-example-command">{{ curlExample }}</pre>
              <p class="small-text integration-note">
                运行示例前，将推理 API Key 设为终端环境变量 <code>API_KEY</code>。
                <template v-if="proxyPort === null">
                  将 <code>API_BASE_URL</code> 设为以 <code>/v1</code> 结尾的本地代理地址。
                </template>
                <template v-if="!curlExampleModel">
                  将 <code>{{ curlModelPlaceholder }}</code> 替换为可用的模型名称。
                </template>
              </p>
            </section>
            <a-row :gutter="24" style="margin-top: 24px">
              <a-col :span="12">
                <div
                  class="client-heading"
                  style="display: flex; align-items: flex-start; gap: 12px; margin-bottom: 20px"
                >
                  <div class="hermes-mark">H</div>
                  <div>
                    <h4 style="margin: 0 0 2px; font-size: 16px">Hermes Agent</h4>
                    <span class="client-subtitle">
                      Nous Research 开源自主 AI Agent ·
                      <a
                        class="client-home-link"
                        href="https://hermes-agent.nousresearch.com/"
                        target="_blank"
                        rel="noopener noreferrer"
                        >官方主页</a
                      >
                    </span>
                    <p class="client-description">
                      Hermes Agent 支持持久记忆、技能自学习、工具调用和多种对话平台。它可通过 custom
                      endpoint 将推理请求指向本机 TNG。
                    </p>
                  </div>
                </div>
                <figure class="client-screenshot-wrap">
                  <img
                    class="client-screenshot"
                    :src="hermesAgentConfigImage"
                    alt="Hermes Agent custom endpoint 配置示例"
                  />
                  <figcaption>Hermes Agent 配置示例截图</figcaption>
                </figure>
              </a-col>
              <a-col :span="12">
                <div class="config-title" style="margin: 2px 0 10px; font-weight: 600">
                  Hermes 配置示例
                </div>
                <pre
                  class="code-block client-config"
                  style="min-height: 184px; display: flex; align-items: center"
                  >{{ hermesAgentConfig }}</pre>
                <a-alert
                  class="client-tip"
                  type="warning"
                  showIcon
                  style="margin-top: 14px"
                  message="不要填写云端服务地址"
                  description="必须使用本地 TNG 地址，才能获得远程证明、链路加密和验证失败阻断能力。"
                />
              </a-col>
            </a-row>
          </div>
        </a-tab-pane>

        <a-tab-pane key="security-demo" tab="安全验证">
          <SecurityDemo />
        </a-tab-pane>

        <!-- Tab: 安全说明 -->
        <a-tab-pane key="security" tab="安全说明">
          <div
            class="tab-intro"
            style="display: flex; justify-content: space-between; align-items: center"
          >
            <div>
              <h4 style="margin: 0 0 4px; font-size: 16px">密态安全如何发生</h4>
              <span style="color: var(--text-secondary); font-size: 13px"
                >从客户本地到云端推理引擎，查看传输中与使用中的保护过程。</span
              >
            </div>
          </div>
          <a-alert
            type="info"
            showIcon
            style="margin: 0 0 16px"
            message="静态说明，不代表当前请求或环境的实际验证结果。"
          />
          <!-- Security Hero -->
          <a-card class="security-hero">
            <a-row align="middle" :gutter="24">
              <a-col :span="7">
                <a-result
                  status="success"
                  title="链路可信机制"
                  subTitle="两段加密：Seg1 OHTTP + Seg2 RA-TLS，均经远程证明"
                >
                  <template #extra>
                    <a-tag color="success">RA</a-tag>
                  </template>
                </a-result>
              </a-col>
              <a-col :span="17">
                <div
                  class="security-promise"
                  style="padding: 24px 26px; border-left: 1px solid var(--split)"
                >
                  <h3 style="margin: 0 0 10px; font-size: 20px">
                    网络看不到，宿主机读不到，伪造节点连不上
                  </h3>
                  <p style="max-width: 780px; line-height: 1.75; color: var(--text-secondary)">
                    TNG 使用 RATS-TLS 将远程证明与加密会话绑定。即使网络、宿主机 OS 或 K8s
                    控制面不可信，也不能读取提示词或把请求引流到未经验证的节点。
                  </p>
                  <div style="display: flex; flex-wrap: wrap; gap: 8px">
                    <a-tag color="blue">网络全程密文</a-tag>
                    <a-tag color="green">TEE 使用中保护</a-tag>
                    <a-tag color="purple">硬件信任根</a-tag>
                    <a-tag color="cyan">可离线审计</a-tag>
                  </div>
                </div>
              </a-col>
            </a-row>
          </a-card>
          <!-- Architecture Flow -->
          <a-card title="端到端保护架构" style="margin-bottom: 16px">
            <template #extra
              ><span style="color: var(--text-secondary)">响应沿原链路加密返回</span></template
            >
            <ArchitectureFlow />
            <a-alert
              type="info"
              showIcon
              style="margin-top: 18px"
              message="明文只存在于三个可信边界"
              description="客户域、Gateway Pod TEE、推理引擎 TEE（含 GPU 显存）。跨边界的两段网络通信均为密文。"
            />
          </a-card>
          <!-- Two Protection Cards -->
          <a-row :gutter="[16, 16]">
            <a-col :span="12">
              <a-card title="两段链路如何验证" class="protection-card">
                <ProtectionItem
                  :icon="SafetyCertificateOutlined"
                  title="客户端 → Gateway"
                  tag="单向证明"
                  description="客户端验证 Gateway TEE 的硬件身份与软件度量，防止提示词被发送到伪造网关。"
                />
                <ProtectionItem
                  :icon="LockOutlined"
                  title="Gateway → 推理引擎"
                  tag="双向证明"
                  description="Gateway TEE 与推理引擎 TEE 互相验证，K8s 返回的 endpoint 只作为候选，不作为授权依据。"
                />
                <ProtectionItem
                  :icon="StopOutlined"
                  title="验证失败即阻断"
                  tag="Fail closed"
                  description="任一节点身份或度量不满足策略时拒绝连接，业务数据不会继续发送。"
                />
              </a-card>
            </a-col>
            <a-col :span="12">
              <a-card title="推理过程中如何保护" class="protection-card">
                <ProtectionItem
                  :icon="CloudServerOutlined"
                  title="TEE 加密内存"
                  tag="内存保护"
                  description="Gateway 和推理引擎运行在可信执行环境中，宿主机 OS 无法读取正在处理的数据。"
                />
                <ProtectionItem
                  :icon="ApiOutlined"
                  title="CPU-GPU 加密链路"
                  tag="PCIe 链路加密"
                  description="模型权重、KV cache 和中间激活值在 PCIe 总线上保持加密。"
                />
                <ProtectionItem
                  :icon="SafetyCertificateOutlined"
                  title="密码学证明可审计"
                  tag="Attestation"
                  description="每次握手生成可验证的证明声明，可由审计方独立核验。"
                />
              </a-card>
            </a-col>
          </a-row>
          <!-- Security Details: Tabs (加密边界 / TLS 对比 / 证据) -->
          <a-card class="security-details" style="margin-top: 16px">
            <a-tabs>
              <a-tab-pane key="boundary" tab="加密边界">
                <div class="boundary-list">
                  <div class="boundary-row">
                    <b>User App → 客户端 TNG</b><a-tag>明文</a-tag><span>客户域内，仅本机</span>
                  </div>
                  <div class="boundary-row encrypted">
                    <b>客户端 TNG → Gateway TNG</b><a-tag color="blue">密文</a-tag
                    ><span>OHTTP/HPKE 段 1 · 单向证明</span>
                  </div>
                  <div class="boundary-row">
                    <b>Gateway TNG → Envoy → EPP</b><a-tag>明文</a-tag
                    ><span>同 Pod localhost，共享 TEE 边界</span>
                  </div>
                  <div class="boundary-row encrypted">
                    <b>Gateway TNG → vLLM TNG</b><a-tag color="blue">密文</a-tag
                    ><span>RATS-TLS 段 2 · 双向证明</span>
                  </div>
                  <div class="boundary-row">
                    <b>vLLM TNG → 推理引擎</b><a-tag>明文</a-tag
                    ><span>同 Pod localhost，共享 TEE 边界</span>
                  </div>
                </div>
              </a-tab-pane>
              <a-tab-pane key="compare" tab="与普通 TLS 对比">
                <div class="compare-grid">
                  <div class="compare-head">能力</div>
                  <div class="compare-head">传统 TLS</div>
                  <div class="compare-head rats">RATS-TLS</div>
                  <b>传输加密</b><span><CheckCircleOutlined /> 支持</span
                  ><span class="rats"><CheckCircleOutlined /> 支持</span> <b>对端身份</b
                  ><span>X.509 证书</span><span class="rats">验证 TEE 硬件身份</span>
                  <b>代码完整性</b><span style="color: var(--error)">无法验证</span
                  ><span class="rats">验证软件度量</span> <b>防止节点冒充</b
                  ><span>依赖 CA 信任链</span><span class="rats">依赖硬件信任根</span>
                  <b>审计证据</b><span style="color: var(--error)">无</span
                  ><span class="rats">证明声明可独立验证</span>
                </div>
              </a-tab-pane>
              <a-tab-pane key="evidence" tab="证明信息说明">
                <a-alert
                  type="info"
                  showIcon
                  style="margin-bottom: 12px"
                  message="本页不读取实际证明报告，具体验证信息以实际报告为准。"
                />
                <a-descriptions bordered :column="2">
                  <a-descriptions-item label="证明 ID">以实际报告为准</a-descriptions-item>
                  <a-descriptions-item label="验证时间">以实际报告为准</a-descriptions-item>
                  <a-descriptions-item label="可信执行环境">以实际报告为准</a-descriptions-item>
                  <a-descriptions-item label="软件度量">以实际报告为准</a-descriptions-item>
                  <a-descriptions-item label="可信策略">以实际报告为准</a-descriptions-item>
                  <a-descriptions-item label="加密协议"
                    >方案说明：Seg1 OHTTP/HPKE + Seg2 RA-TLS(TLS 1.3)</a-descriptions-item
                  >
                </a-descriptions>
              </a-tab-pane>
            </a-tabs>
          </a-card>
        </a-tab-pane>
      </a-tabs>
    </a-card>
  </div>
</template>
