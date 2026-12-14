// 与 Tauri 后端的 invoke 封装 + 原生对话框（导入/导出取路径）。
import { Channel, invoke } from "@tauri-apps/api/core";
import type { AttestationScheduleSettings } from "./attestationSchedule";
import type { CacheSaltSettings } from "./cacheSaltConfig";
import type { TraceRecheckSettings } from "./traceRecheckConfig";
import { resumeSettingsCommit, suspendSettingsCommit } from "./dialogGuard";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";

export interface StatusReport {
  reachable: boolean;
  livez_ok: boolean;
  ready: boolean;
  status_json: unknown;
  ingress_ids?: unknown;
  ingress_keys?: unknown;
  ingress_keys_error?: string | null;
  process_error?: string | null;
  error?: string | null;
}

export async function getStatus(): Promise<StatusReport> {
  return invoke<StatusReport>("get_status");
}

export async function getOutput(): Promise<string[]> {
  return invoke<string[]>("get_output");
}

/** 反代对外端点（按 add_ingress 顺序；未启动返回空）。 */
export interface ProxyEndpoint {
  host: string;
  port: number;
}
export async function proxyEndpoint(): Promise<ProxyEndpoint[]> {
  return invoke<ProxyEndpoint[]>("proxy_endpoint");
}

/** 当前 客户端 反代会话的本地诊断快照；固定类别，不含动态诊断 label。 */
export interface ProxyDiagnostics {
  proxy_running: boolean;
  identity_valid_total: number;
  identity_rejected_total: number;
  payload_rejected_total: number;
  discovery_success_total: number;
  discovery_failure_total: number;
  route_rejected_total: number;
  upstream_failure_total: number;
}
export async function proxyDiagnostics(): Promise<ProxyDiagnostics> {
  return invoke<ProxyDiagnostics>("proxy_diagnostics");
}

/** OpenAI compatible chat message 角色。命令边界允许 user / assistant / tool。 */
export type InferenceRole = "user" | "assistant" | "tool";

/** `tool_calls[].function`：工具名与 JSON 参数串（原样透传）。 */
export interface ToolCallFunction {
  name: string;
  arguments: string;
}

/** OpenAI compatible 工具调用（只出现在 assistant 消息的 tool_calls 中）。 */
export interface ToolCall {
  id: string;
  type: "function";
  function: ToolCallFunction;
}

/**
 * OpenAI compatible chat message。
 *
 * `tool_calls`（assistant 请求的工具调用）与 `tool_call_id`（`role: "tool"` 结果消息
 * 对应的调用 id）是可选字段；纯文本消息不会带上它们。
 */
export interface InferenceMessage {
  role: InferenceRole;
  content: string;
  tool_calls?: ToolCall[];
  tool_call_id?: string;
}

/** vLLM 0.26 thinking 强度。 */
export type InferenceEffort = "none" | "low" | "medium" | "high";

/** SSE 增量类型。 */
export type InferenceDeltaKind = "reasoning" | "content";
export interface InferenceDelta {
  kind: InferenceDeltaKind;
  text: string;
}

/** 工具调用在前端的执行状态。 */
export type ToolStatus = "running" | "ok" | "error" | "cancelled";

/**
 * 密态推理视图的统一流式事件（两种运行模式共用同一个事件流，按 `kind` 分派）。
 * 对话模式只会发出 reasoningDelta / contentDelta / done / error。
 */
export type InferenceEvent =
  | { kind: "turnStart"; turn: number }
  | { kind: "reasoningDelta"; text: string }
  | { kind: "contentDelta"; text: string }
  | { kind: "toolStart"; id: string; name: string; arguments: string }
  | { kind: "toolEnd"; id: string; status: ToolStatus; summary: string }
  | { kind: "notice"; message: string }
  | { kind: "done" }
  | { kind: "error"; message: string };

/** 流式命令结果：completed 为正常完成；stopped 为用户主动取消，不是错误。 */
export type InferenceStreamOutcome = "completed" | "stopped";

/**
 * Agent 模式命令结果：`stopped` 为 true 时 `messages` 必为空（被停止的运行不进入
 * 后续上下文）；否则 `messages` 是本轮运行新产生的消息（assistant `tool_calls`、
 * `role:"tool"` 结果与最终 assistant `content`），供前端原样并入共享会话。
 */
export interface AgentRunResult {
  stopped: boolean;
  messages: InferenceMessage[];
}

/**
 * 对话模式：通过 客户端 反代对外端点发送流式多轮推理请求（body 恒含 `"stream": true`，
 * 由后端组装）。一次调用恰好发一次请求；每节非空 reasoning / content 增量与终态经
 * 统一 [`InferenceEvent`] 通道推给 `onEvent`。`systemPrompt` 是调试页身份提示词快照；
 * `null` 表示不注入 system role。任何失败（连接失败、非 2xx、非 SSE、断流等）Promise
 * reject，错误为脱敏诊断字符串（不含明文凭据）。`requestId` 是 GUI 进程内本轮请求的
 * 唯一取消标识。
 */
export async function sendInferenceStream(
  requestId: string,
  port: number,
  model: string,
  apiKey: string,
  messages: InferenceMessage[],
  systemPrompt: string | null,
  reasoningEffort: InferenceEffort,
  onEvent: (event: InferenceEvent) => void,
): Promise<InferenceStreamOutcome> {
  const channel = new Channel<InferenceEvent>();
  channel.onmessage = onEvent;
  return invoke<InferenceStreamOutcome>("send_inference_stream", {
    requestId,
    port,
    model,
    apiKey,
    messages,
    systemPrompt,
    reasoningEffort,
    onEvent: channel,
  });
}

/**
 * Agent 模式：一次调用内驱动"模型 ↔ 工具"多轮循环，事件经统一 [`InferenceEvent`] 通道
 * 推送（含 `toolStart` / `toolEnd` / `notice`）。`messages` 是共享会话上下文加上本轮
 * 用户输入原文（最后一条必须是 user）；返回本轮新产生的消息用于并入共享会话。取消复用
 * 同一个 `requestId`。失败 reject 为脱敏诊断字符串。
 */
export async function runAgentMessage(
  requestId: string,
  port: number,
  model: string,
  apiKey: string,
  messages: InferenceMessage[],
  systemPrompt: string | null,
  reasoningEffort: InferenceEffort,
  onEvent: (event: InferenceEvent) => void,
): Promise<AgentRunResult> {
  const channel = new Channel<InferenceEvent>();
  channel.onmessage = onEvent;
  return invoke<AgentRunResult>("run_agent_message", {
    requestId,
    port,
    model,
    apiKey,
    messages,
    systemPrompt,
    reasoningEffort,
    onEvent: channel,
  });
}

/** 按 request_id 请求停止进行中的推理流；无活跃请求时后端返回 false。 */
export function stopInferenceStream(requestId: string): Promise<boolean> {
  return invoke<boolean>("stop_inference_stream", { requestId });
}

/**
 * 直接从入口 origin 获取模型清单：不经过反代，也不要求 tng 在运行。
 *
 * 返回 `null` 表示当前配置还没有可用的入口地址（未配置，不是失败）。
 */
export async function discoverModels(configJson: string): Promise<string[] | null> {
  return invoke<string[] | null>("discover_models", { configJson });
}

/**
 * A native file dialog blurs the window on macOS, and that blur does not mean the user
 * left settings. Suspend settings commits while it is open, so clicking import cannot
 * blur and restart tng once with the old config.
 */
async function withDialogGuard<T>(run: () => Promise<T>): Promise<T> {
  suspendSettingsCommit();
  try {
    return await run();
  } finally {
    resumeSettingsCommit();
  }
}

/** 选择并保存 HTTPS 入口使用的公开 CA 文件。 */
export async function pickAndImportEntryCa(): Promise<{ id: string; name: string } | null> {
  const path = await withDialogGuard(() =>
    openDialog({
      multiple: false,
      filters: [{ name: "CA 证书", extensions: ["pem", "crt", "cer", "der"] }],
    }),
  );
  if (typeof path !== "string") return null;
  return invoke("import_entry_ca", { path });
}

/** Launch tng with the config plus the RVS URL and Key; the config is never persisted
 * and the backend passes it through --config-content. */
export async function launchTng(
  configJson: string,
  rvsUrl: string,
  rvsApiKey: string,
): Promise<number> {
  return invoke<number>("launch_tng", { configJson, rvsUrl, rvsApiKey });
}

/** 客户端信息：版本（编译期 CARGO_PKG_VERSION）与操作系统（编译期平台常量）。 */
export interface AppInfo {
  version: string;
  os: string;
}
export async function appInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("app_info");
}

export function openDataDirectory(): Promise<void> {
  return invoke<void>("open_data_directory");
}

/** TNG 构建身份：期望记录取自仓库 `TNG_BUILD.json`，实际值取自 `tng --version`。 */
export interface TngBuildInfo {
  version: string;
  branch: string | null;
  commit: string | null;
}

export type TngBinaryState = "notInstalled" | "ready" | "invalid";

/** TNG 二进制三态 + 期望与实际构建；`reason` 仅在校验失败时非空。 */
export interface TngBinaryStatus {
  state: TngBinaryState;
  path: string;
  expected: TngBuildInfo;
  actual: TngBuildInfo | null;
  reason: string | null;
}

export async function tngBinaryStatus(): Promise<TngBinaryStatus> {
  return invoke<TngBinaryStatus>("tng_binary_status");
}

/** 原生"打开文件"对话框选择 TNG 二进制；校验通过后由后端安装并返回新状态。 */
export async function selectTngBinary(): Promise<TngBinaryStatus | null> {
  const path = await withDialogGuard(() => openDialog({ multiple: false }));
  if (typeof path !== "string") return null;
  return invoke<TngBinaryStatus>("select_tng_binary", { path });
}

/** 原生"另存为"对话框，返回 TNG 日志目标路径或 null（取消）。 */
export async function pickLogPath(): Promise<string | null> {
  const p = await withDialogGuard(() =>
    saveDialog({
      filters: [{ name: "Log", extensions: ["log", "txt"] }],
      defaultPath: "tng-gateway.log",
    }),
  );
  return p ?? null;
}

/** 把当前 TNG 进程日志快照写入所选路径。 */
export async function exportTngLog(path: string): Promise<void> {
  return invoke<void>("export_tng_log", { path });
}

/** 原生"打开文件"对话框，返回所选路径或 null（取消）。 */
export async function pickImportPath(): Promise<string | null> {
  const p = await withDialogGuard(() =>
    openDialog({
      multiple: false,
      filters: [{ name: "JSON", extensions: ["json"] }],
    }),
  );
  return p ? (p as string) : null;
}

/**
 * 原生"打开文件"对话框，选择参考值容器（gzip tar，内含 corims/*.cose）。
 *
 * 容器文件名形如 `bundle.tar.gz`，其扩展名是 `gz`，因此过滤列表必须包含
 * `gz`；只写 `tar.gz` 会让系统认为没有文件匹配而全部置灰。
 */
export async function pickTraceBundlePath(): Promise<string | null> {
  const p = await withDialogGuard(() =>
    openDialog({
      multiple: false,
      filters: [{ name: "参考值容器", extensions: ["gz", "tgz", "tar", "cose", "corim"] }],
    }),
  );
  return p ? (p as string) : null;
}

/** 原生"另存为"对话框，返回所选路径或 null（取消）。 */
export async function pickExportPath(): Promise<string | null> {
  const p = await withDialogGuard(() =>
    saveDialog({
      filters: [{ name: "JSON", extensions: ["json"] }],
    }),
  );
  return p ?? null;
}

/** 读文件路径，返回 JSON 字符串。 */
export async function importConfig(path: string): Promise<string> {
  return invoke<string>("import_config", { path });
}

/** 把 JSON 字符串写入路径。 */
export async function exportConfig(path: string, json: string): Promise<void> {
  return invoke<void>("export_config", { path, json });
}

/** 原生“另存为”对话框，返回远程证明报告 JSON 目标路径或 null（取消）。 */
export async function pickRemoteAttestationReportPath(): Promise<string | null> {
  const p = await withDialogGuard(() =>
    saveDialog({
      filters: [{ name: "JSON", extensions: ["json"] }],
      defaultPath: "remote-attestation-report.json",
    }),
  );
  return p ?? null;
}

/** 把当前远程证明 keys 快照以 pretty JSON 写入用户所选路径。 */
export async function exportRemoteAttestationReport(path: string, report: unknown): Promise<void> {
  return exportConfig(path, JSON.stringify(report, null, 2));
}
/** 反代缓存盐配置的下发入参（两个数值以字符串传给后端，由后端规整）。 */
export interface CacheSaltApplyInput {
  mode: string;
  timerEnabled: boolean;
  refreshMinutes: number;
  countEnabled: boolean;
  countThreshold: number;
}

/**
 * 把缓存盐策略推给运行中的反代。改动即时生效，不写盘、不重启 tng，
 * 也不进入 TNG 配置的保存流程；当前盐值不受影响，只重置定时与定量记录。
 */
export async function configureCacheSalt(input: CacheSaltApplyInput): Promise<void> {
  return invoke<void>("configure_cache_salt", {
    mode: input.mode,
    timerEnabled: input.timerEnabled,
    refreshMinutes: String(input.refreshMinutes),
    countEnabled: input.countEnabled,
    countThreshold: String(input.countThreshold),
  });
}

/** 直接改盐值：立即换用该值并重置定时与定量记录。 */
export async function setCacheSaltValue(value: string): Promise<void> {
  return invoke<void>("set_cache_salt_value", { value });
}

/** 读取当前实际使用的盐值；忽略模式返回 null。只读，不影响刷新记录。 */
export async function currentCacheSalt(): Promise<string | null> {
  return invoke<string | null>("current_cache_salt");
}

/** 独立设置缓存 payload；后端只校验信封，不解析 `tng` 字段。 */
export interface SettingsCachePayload {
  schemaVersion: 1;
  tng: {
    configJson: string;
    apiKey: string;
    rvsUrl: string;
    /** RVS API Key; an empty string means `RVS_API_KEY` is not injected. */
    rvsApiKey: string;
    cacheSalt: CacheSaltSettings;
    /** 全链路远程证明对比配置；凭据只留在本机缓存。 */
    traceRecheck: TraceRecheckSettings;
    /** 定期对比的启用状态与执行方式；不含任何凭据。 */
    attestationSchedule: AttestationScheduleSettings;
  };
}

/** 启动时读取独立设置缓存；缺失/损坏时后端返回空 object。 */
export async function loadSettingsCache(): Promise<unknown> {
  return invoke<unknown>("load_settings_cache");
}

/** 正常关闭前 flush 当前设置快照。 */
export async function flushSettingsCache(payload: SettingsCachePayload): Promise<void> {
  return invoke<void>("flush_settings_cache", { payload });
}

/** 探测标识与可直接附加到请求的请求头。 */
export interface TraceProbe {
  nonce: string;
  header_name: string;
  header_value: string;
}

export async function traceBegin(): Promise<TraceProbe> {
  return invoke<TraceProbe>("trace_begin");
}

export interface TraceProbeRequest {
  port: number;
  model: string;
  apiKey: string;
  headerName: string;
  headerValue: string;
}

/** 由业务层发出一次最小推理探测请求；返回响应状态码。 */
export async function traceProbe(request: TraceProbeRequest): Promise<{ status: number }> {
  return invoke<{ status: number }>("trace_probe", { request });
}

export interface TraceReportRequest {
  nonce: string;
  infravsUrl: string;
  infravsApiKey: string;
  referenceMode: string;
  bundlePath: string;
  rvsUrl: string;
  rvsApiKey: string;
  tenantId: string;
  expectedHops: number | null;
  pollTimeoutSeconds: number;
  pollIntervalMs: number;
  /** 跳过证明记录服务与参考值服务的证书校验，仅用于自签证书环境。 */
  acceptAnyCert: boolean;
  /** 触发方式：手动发起或定期调度；缺省由后端按手动处理。 */
  trigger?: TraceHistoryTrigger;
}

export type TraceLayer = "platform" | "host" | "application" | "gpu";
export type TraceVerdict = "pass" | "fail" | "incomplete" | "inconclusive";
export type TraceCheckVerdict =
  | "pass"
  | "claim_mismatch"
  | "reference_mismatch"
  | "self_inconsistent"
  | "missing_claim"
  | "unsupported";

export interface TraceCheckRow {
  id: string;
  layer: TraceLayer;
  rule: string;
  name: string;
  claim_value?: unknown;
  cluster_expected?: unknown;
  local_expected?: unknown;
  claim_matched: boolean;
  reference_matched: boolean;
  self_matched?: boolean;
  verdict: TraceCheckVerdict;
  note?: string;
  source?: { corim_id: string; class_id: string };
}

export interface TraceCounts {
  total: number;
  passed: number;
  failed: number;
  reference_mismatch: number;
  self_inconsistent: number;
  missing_claim: number;
  unsupported: number;
}

export interface TraceLayerReport {
  layer: TraceLayer;
  corim_ids: string[];
  checks: TraceCheckRow[];
}

export interface TraceHopReport {
  attestation_id: string;
  app_name: string;
  created_at: string;
  verdict: TraceVerdict;
  counts: TraceCounts;
  layers: TraceLayerReport[];
}

export interface TraceCorimInfo {
  corim_id: string;
  layer: string;
  entries: number;
}

export interface TraceReport {
  schema: string;
  generated_at?: string;
  probe: { nonce: string; expected_hops?: number };
  coverage: { expected?: number; observed: number; complete?: boolean };
  hops: TraceHopReport[];
  overall: { verdict: TraceVerdict; counts: TraceCounts };
  references: {
    mode: string;
    source: string;
    verified: boolean;
    tenant_id?: string;
    corims: TraceCorimInfo[];
  };
  diagnostics: { level: string; code: string; message: string }[];
}

export async function traceReport(request: TraceReportRequest): Promise<TraceReport> {
  return invoke<TraceReport>("trace_report", { request });
}

export interface TraceBundleInfo {
  corims: TraceCorimInfo[];
  verified: boolean;
}

export async function traceInspectBundle(path: string): Promise<TraceBundleInfo> {
  return invoke<TraceBundleInfo>("trace_inspect_bundle", { path });
}

/** 触发方式：手动发起或定期调度。 */
export type TraceHistoryTrigger = "manual" | "scheduled";
/** 复核方式：重放存档证据，或用当前基线重新核验。 */
export type TraceRecheckKind = "replay" | "current_baseline";

export interface TraceHistorySummary {
  id: number;
  started_at_epoch_ms: number;
  finished_at_epoch_ms: number;
  trigger: TraceHistoryTrigger;
  reference_mode: string;
  reference_source: string;
  expected_hops: number | null;
  observed_hops: number;
  verdict: TraceVerdict;
  derived_from: number | null;
  recheck_kind: TraceRecheckKind | null;
  /** 参考值原文是否完整留存；为 false 时不能重放。 */
  replayable: boolean;
}

export interface StoredEar {
  attestation_id: string;
  app_name: string;
  created_at: string;
  token: string;
}

export interface TraceHistoryDetail extends TraceHistorySummary {
  nonce: string;
  ears: StoredEar[];
  report: TraceReport;
}

export async function traceHistoryList(offset = 0, limit = 50): Promise<TraceHistorySummary[]> {
  return invoke<TraceHistorySummary[]>("trace_history_list", { offset, limit });
}

export async function traceHistoryTotal(): Promise<number> {
  return invoke<number>("trace_history_total");
}

export async function traceHistoryLatest(): Promise<TraceHistorySummary | null> {
  return invoke<TraceHistorySummary | null>("trace_history_latest");
}

/** 最新一条定期触发的记录；没有定期记录时返回 null。 */
export async function traceHistoryLatestScheduled(): Promise<TraceHistorySummary | null> {
  return invoke<TraceHistorySummary | null>("trace_history_latest_scheduled");
}

export async function traceHistoryGet(id: number): Promise<TraceHistoryDetail | null> {
  return invoke<TraceHistoryDetail | null>("trace_history_get", { id });
}

export async function traceHistoryDelete(id: number): Promise<void> {
  return invoke<void>("trace_history_delete", { id });
}

export async function traceHistoryReplay(id: number): Promise<TraceReport> {
  return invoke<TraceReport>("trace_history_replay", { id });
}

export interface TraceRecheckRequest {
  id: number;
  referenceMode: string;
  bundlePath: string;
  rvsUrl: string;
  rvsApiKey: string;
  tenantId: string;
  acceptAnyCert: boolean;
}

export async function traceHistoryRecheck(request: TraceRecheckRequest): Promise<TraceReport> {
  return invoke<TraceReport>("trace_history_recheck", { request });
}

export interface CallLogCleanupSettings {
  enabled: boolean;
  retentionDays: number;
}

export async function getCallLogCleanupSettings(): Promise<CallLogCleanupSettings> {
  return invoke<CallLogCleanupSettings>("get_call_log_cleanup_settings");
}

export async function saveCallLogCleanupSettings(settings: CallLogCleanupSettings): Promise<void> {
  return invoke<void>("save_call_log_cleanup_settings", { settings });
}

/** 本机 pre-TNG 代理观察到的单次模型调用；不含请求、响应正文及凭据。 */
export interface CallRecord {
  rate: {
    tps: number | null;
    itl_ms_per_token: number | null;
    reason: string | null;
    first_chunk_estimated: boolean;
  };
  id: string;
  ttft_ms: number | null;
  source: string | null;
  model: string | null;
  api_path: string;
  stream: boolean;
  started_at_ms: number;
  status: "running" | "success" | "failure" | "interrupted" | "cancelled" | "unknown";
  finished_at_ms: number | null;
  duration_ms: number | null;
  http_status: number | null;
  input_tokens: number | null;
  output_tokens: number | null;
  error_code: string | null;
  error_message: string | null;
}
export interface CallFilter {
  from_ms?: number;
  to_ms?: number;
  model?: string;
  model_exact?: boolean;
  status?: string;
  list_model?: string;
  list_query?: string;
  stream?: boolean;
  request_id?: string;
  offset?: number;
  limit?: number;
}
export interface CallPage {
  items: CallRecord[];
  total: number;
  window_total: number;
  window_success: number;
  window_failure: number;
}
export interface MetricPercentiles {
  samples: number;
  p50: number | null;
  p95: number | null;
}
export interface PerformanceBucket {
  rate_excluded?: Record<string, number>;
  start_ms: number;
  success: number;
  failure: number;
  cancelled: number;
  running: number;
  unknown: number;
  success_rate: number | null;
  ttft: MetricPercentiles;
  proxy_tps: MetricPercentiles;
  proxy_itl: MetricPercentiles;
}
export interface PerformanceSummary {
  rate_excluded?: Record<string, number>;
  success: number;
  failure: number;
  cancelled: number;
  running: number;
  unknown: number;
  success_rate: number | null;
  ttft: MetricPercentiles;
  proxy_tps: MetricPercentiles;
  proxy_itl: MetricPercentiles;
  buckets: PerformanceBucket[];
}
export async function getCallPerformance(
  filter: CallFilter,
  bucketMs: number,
): Promise<PerformanceSummary> {
  return invoke<PerformanceSummary>("get_call_performance", { filter, bucketMs });
}
export interface CallCollectionStatus {
  write_failures: number;
  dropped_events: number;
}
export async function listCalls(filter: CallFilter): Promise<CallPage> {
  return invoke<CallPage>("list_calls", { filter });
}
export async function listCallModels(): Promise<string[]> {
  return invoke<string[]>("list_call_models");
}
export async function getCall(id: string): Promise<CallRecord | null> {
  return invoke<CallRecord | null>("get_call", { id });
}
export async function getCallCollectionStatus(): Promise<CallCollectionStatus> {
  return invoke<CallCollectionStatus>("get_call_collection_status");
}
