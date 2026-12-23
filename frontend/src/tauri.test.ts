import { beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.hoisted(() => vi.fn());
const saveDialogMock = vi.hoisted(() => vi.fn());
const openDialogMock = vi.hoisted(() => vi.fn());

// Channel 以最小测试替身提供（真实实现依赖 window.__TAURI_INTERNALS__）。
vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
  Channel: class Channel<T> {
    onmessage?: (message: T) => void;
  },
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: openDialogMock,
  save: saveDialogMock,
}));

const {
  exportRemoteAttestationReport,
  launchTng,
  pickRemoteAttestationReportPath,
  pickTraceBundlePath,
  runAgentMessage,
  sendInferenceStream,
  stopInferenceStream,
} = await import("./tauri");

describe("launch tng wrapper", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("passes config, RVS address and RVS API Key in that order", async () => {
    invokeMock.mockResolvedValue(1234);

    await expect(
      launchTng('{"add_ingress":[]}', "https://rvs.example.com", "adm-key"),
    ).resolves.toBe(1234);

    expect(invokeMock).toHaveBeenCalledWith("launch_tng", {
      configJson: '{"add_ingress":[]}',
      rvsUrl: "https://rvs.example.com",
      rvsApiKey: "adm-key",
    });
  });
});

describe("remote attestation report Tauri wrappers", () => {
  beforeEach(() => {
    invokeMock.mockReset();
    saveDialogMock.mockReset();
  });

  it("opens a native save dialog with the JSON filter and default filename", async () => {
    saveDialogMock.mockResolvedValue("/tmp/remote-attestation-report.json");

    await expect(pickRemoteAttestationReportPath()).resolves.toBe(
      "/tmp/remote-attestation-report.json",
    );
    expect(saveDialogMock).toHaveBeenCalledWith({
      filters: [{ name: "JSON", extensions: ["json"] }],
      defaultPath: "remote-attestation-report.json",
    });
  });

  it("normalizes a cancelled dialog to null", async () => {
    saveDialogMock.mockResolvedValue(undefined);

    await expect(pickRemoteAttestationReportPath()).resolves.toBeNull();
  });

  it("allows a .tar.gz bundle by filtering on the gz extension", async () => {
    openDialogMock.mockResolvedValue("/tmp/reference-baseline-demo.tar.gz");

    await expect(pickTraceBundlePath()).resolves.toBe("/tmp/reference-baseline-demo.tar.gz");
    expect(openDialogMock).toHaveBeenCalledWith({
      multiple: false,
      filters: [{ name: "参考值容器", extensions: ["gz", "tgz", "tar", "cose", "corim"] }],
    });
  });

  it("writes the report as pretty JSON through export_config", async () => {
    invokeMock.mockResolvedValue(undefined);
    const report = { servers: [{ server_attestation: "jwt" }] };

    await exportRemoteAttestationReport("/tmp/report.json", report);

    expect(invokeMock).toHaveBeenCalledWith("export_config", {
      path: "/tmp/report.json",
      json: JSON.stringify(report, null, 2),
    });
  });
});

describe("sendInferenceStream Tauri wrapper", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("streams each unified event through a per-invocation channel and resolves on completion", async () => {
    const events: unknown[] = [];
    invokeMock.mockImplementation(async (_cmd, args) => {
      const channel = args.onEvent as { onmessage?: (event: unknown) => void };
      channel.onmessage?.({ kind: "reasoningDelta", text: "先分析" });
      channel.onmessage?.({ kind: "contentDelta", text: "回答" });
      channel.onmessage?.({ kind: "done" });
      return "completed";
    });

    const messages = [
      { role: "user" as const, content: "第一轮" },
      { role: "assistant" as const, content: "第一轮回答" },
      { role: "user" as const, content: "第二轮" },
    ];
    await expect(
      sendInferenceStream(
        "assistant-1",
        18080,
        "model-a",
        "key-t",
        messages,
        "  身份快照\n包含空白保留  ",
        { kind: "discrete", value: "medium" },
        (event) => events.push(event),
      ),
    ).resolves.toBe("completed");

    expect(events).toEqual([
      { kind: "reasoningDelta", text: "先分析" },
      { kind: "contentDelta", text: "回答" },
      { kind: "done" },
    ]);
    expect(invokeMock).toHaveBeenCalledTimes(1);
    const [command, payload] = invokeMock.mock.calls[0];
    expect(command).toBe("send_inference_stream");
    expect(payload).toEqual({
      requestId: "assistant-1",
      port: 18080,
      model: "model-a",
      apiKey: "key-t",
      messages,
      systemPrompt: "  身份快照\n包含空白保留  ",
      reasoning: { kind: "discrete", value: "medium" },
      onEvent: expect.anything(),
    });
    // stream 由后端负责组装；调用层绝不发送 x-model。
    expect(Object.keys(payload).sort()).toEqual([
      "apiKey",
      "messages",
      "model",
      "onEvent",
      "port",
      "reasoning",
      "requestId",
      "systemPrompt",
    ]);
    expect(payload.systemPrompt).toBe("  身份快照\n包含空白保留  ");
    expect(JSON.stringify(payload)).not.toContain("x-model");
    expect(JSON.stringify(payload)).not.toContain('"stream"');
    expect(JSON.stringify(payload)).not.toContain("thinking_token_budget");
  });

  it("propagates failures as rejection so the UI keeps showing diagnostics", async () => {
    invokeMock.mockRejectedValue(new Error("发送失败: HTTP 502"));
    await expect(
      sendInferenceStream(
        "assistant-2",
        18081,
        "m",
        "k",
        [{ role: "user", content: "p" }],
        null,
        { kind: "discrete", value: "low" },
        () => {},
      ),
    ).rejects.toThrow("发送失败: HTTP 502");
  });

  it("invokes the stop command by request id and returns the backend idempotent result", async () => {
    invokeMock.mockResolvedValue(true);
    await expect(stopInferenceStream("assistant-1")).resolves.toBe(true);
    expect(invokeMock).toHaveBeenCalledWith("stop_inference_stream", {
      requestId: "assistant-1",
    });
  });
});

describe("runAgentMessage Tauri wrapper", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("streams agent events through one channel and returns the produced messages", async () => {
    const events: unknown[] = [];
    invokeMock.mockImplementation(async (_cmd, args) => {
      const channel = args.onEvent as { onmessage?: (event: unknown) => void };
      channel.onmessage?.({ kind: "turnStart", turn: 1 });
      channel.onmessage?.({ kind: "toolStart", id: "c1", name: "read", arguments: "{}" });
      channel.onmessage?.({ kind: "toolEnd", id: "c1", status: "ok", summary: "文件内容" });
      channel.onmessage?.({ kind: "done" });
      return { stopped: false, messages: [{ role: "assistant", content: "最终回答" }] };
    });

    const messages = [{ role: "user" as const, content: "读文件" }];
    await expect(
      runAgentMessage(
        "assistant-1",
        18080,
        "model-a",
        "key-t",
        messages,
        null,
        { kind: "discrete", value: "high" },
        (event) => events.push(event),
      ),
    ).resolves.toEqual({
      stopped: false,
      messages: [{ role: "assistant", content: "最终回答" }],
    });

    expect(events).toEqual([
      { kind: "turnStart", turn: 1 },
      { kind: "toolStart", id: "c1", name: "read", arguments: "{}" },
      { kind: "toolEnd", id: "c1", status: "ok", summary: "文件内容" },
      { kind: "done" },
    ]);
    const [command, payload] = invokeMock.mock.calls[0];
    expect(command).toBe("run_agent_message");
    expect(payload).toEqual({
      requestId: "assistant-1",
      port: 18080,
      model: "model-a",
      apiKey: "key-t",
      messages,
      systemPrompt: null,
      reasoning: { kind: "discrete", value: "high" },
      onEvent: expect.anything(),
    });
    expect(Object.keys(payload).sort()).toEqual([
      "apiKey",
      "messages",
      "model",
      "onEvent",
      "port",
      "reasoning",
      "requestId",
      "systemPrompt",
    ]);
  });
});
