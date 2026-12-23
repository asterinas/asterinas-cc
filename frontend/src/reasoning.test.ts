import { describe, expect, it } from "vitest";
import {
  normalizeReasoningSelection,
  reasoningControlFor,
  selectionSupportedByCapability,
  toWireReasoning,
  type ReasoningCapability,
} from "./reasoning";

const discrete: ReasoningCapability = {
  mode: "discrete",
  values: ["low", "high", "none"],
  default: "none",
  disable_supported: false,
};

describe("reasoningControlFor", () => {
  it("treats missing, unknown and none capabilities as unavailable", () => {
    expect(reasoningControlFor(undefined, "chat")).toEqual({ kind: "unavailable" });
    expect(reasoningControlFor({ mode: "unknown" }, "chat")).toEqual({ kind: "unavailable" });
    expect(reasoningControlFor({ mode: "none" }, "chat")).toEqual({ kind: "unavailable" });
  });

  it("hides the default-equivalent option and keeps raw English labels", () => {
    const control = reasoningControlFor(discrete, "chat");
    expect(control).toEqual({
      kind: "discrete",
      options: [
        { value: "low", label: "low" },
        { value: "high", label: "high" },
      ],
    });
  });

  it("adds missing none when disable is supported and filters default-equivalent values", () => {
    const control = reasoningControlFor(
      {
        mode: "discrete",
        values: ["low"],
        default: "low",
        disable_supported: true,
      },
      "chat",
    );
    expect(control.kind).toBe("discrete");
    if (control.kind !== "discrete") return;
    expect(control.options.map((option) => option.label)).toEqual(["none"]);
  });

  it("allows toggle and continuous only in chat mode with valid kwargs via", () => {
    const toggle: ReasoningCapability = {
      mode: "toggle",
      via: "chat_template_kwargs.enable_thinking",
    };
    expect(reasoningControlFor(toggle, "chat")).toEqual({ kind: "toggle", key: "enable_thinking" });
    expect(reasoningControlFor(toggle, "agent")).toEqual({ kind: "unavailable" });
    expect(
      reasoningControlFor({ mode: "toggle", via: "not_kwargs.enable_thinking" }, "chat"),
    ).toEqual({ kind: "unavailable" });

    const continuous: ReasoningCapability = {
      mode: "continuous",
      via: "chat_template_kwargs.reasoning_effort",
      probed_values: [0.0, 0.5, 0.9],
    };
    expect(reasoningControlFor(continuous, "chat")).toEqual({
      kind: "continuous",
      key: "reasoning_effort",
      samples: [0.0, 0.5, 0.9],
    });
    expect(reasoningControlFor(continuous, "agent")).toEqual({ kind: "unavailable" });
  });
});

describe("reasoning selection encoding", () => {
  it("omits fields for default and sends explicit discrete values including none", () => {
    const control = reasoningControlFor(discrete, "chat");
    expect(toWireReasoning({ kind: "default" }, control)).toBeNull();
    expect(toWireReasoning({ kind: "discrete", value: "high" }, control)).toEqual({
      kind: "discrete",
      value: "high",
    });
    expect(toWireReasoning({ kind: "discrete", value: "none" }, control)).toBeNull();

    const explicitNone = reasoningControlFor(
      {
        mode: "discrete",
        values: ["low", "none"],
        default: "low",
        disable_supported: false,
      },
      "chat",
    );
    expect(toWireReasoning({ kind: "discrete", value: "none" }, explicitNone)).toEqual({
      kind: "discrete",
      value: "none",
    });
  });

  it("encodes toggle and float with chat_template_kwargs keys", () => {
    const toggleControl = reasoningControlFor(
      { mode: "toggle", via: "chat_template_kwargs.enable_thinking" },
      "chat",
    );
    expect(toWireReasoning({ kind: "toggle", enabled: false }, toggleControl)).toEqual({
      kind: "toggle",
      key: "enable_thinking",
      enabled: false,
    });
    expect(toWireReasoning({ kind: "default" }, toggleControl)).toBeNull();

    const floatControl = reasoningControlFor(
      {
        mode: "continuous",
        via: "chat_template_kwargs.reasoning_effort",
        probed_values: [0.0, 0.5, 0.9],
      },
      "chat",
    );
    expect(toWireReasoning({ kind: "float", value: 0.5 }, floatControl)).toEqual({
      kind: "float",
      key: "reasoning_effort",
      value: 0.5,
    });
    expect(toWireReasoning({ kind: "float", value: 0.25 }, floatControl)).toBeNull();
  });

  it("normalizes unsupported selections to default", () => {
    const control = reasoningControlFor(discrete, "chat");
    expect(normalizeReasoningSelection({ kind: "discrete", value: "medium" }, control)).toEqual({
      kind: "default",
    });
    expect(normalizeReasoningSelection(undefined, control)).toEqual({ kind: "default" });
    expect(selectionSupportedByCapability({ kind: "discrete", value: "low" }, discrete)).toBe(true);
    expect(selectionSupportedByCapability({ kind: "discrete", value: "medium" }, discrete)).toBe(
      false,
    );
    expect(selectionSupportedByCapability({ kind: "toggle", enabled: true }, discrete)).toBe(false);
  });
});
