import { describe, expect, it } from "vitest";
import {
  DEFAULT_FLOAT_PERCENT,
  normalizeReasoningSelection,
  reasoningControlFor,
  selectionSupportedByCapability,
  toWireReasoning,
  type ReasoningCapability,
} from "./reasoning";

const discrete: ReasoningCapability = {
  mode: "known",
  values: ["low", "high", "none"],
  default: "none",
  disable_supported: false,
};

const floatCapability: ReasoningCapability = {
  mode: "known",
  values: [],
  default: undefined,
  disable_supported: false,
  float_via: "chat_template_kwargs.reasoning_effort",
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
        mode: "known",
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

  it("prefers float over discrete and toggle in chat mode", () => {
    const both: ReasoningCapability = {
      mode: "known",
      values: ["low", "high"],
      default: "low",
      disable_supported: false,
      toggle_via: "chat_template_kwargs.enable_thinking",
      float_via: "chat_template_kwargs.reasoning_effort",
    };
    expect(reasoningControlFor(both, "chat")).toEqual({
      kind: "continuous",
      key: "reasoning_effort",
    });
    expect(reasoningControlFor(both, "agent")).toEqual({
      kind: "discrete",
      options: [{ value: "high", label: "high" }],
    });
  });

  it("falls back to discrete when float via is invalid, then toggle", () => {
    expect(
      reasoningControlFor(
        {
          mode: "known",
          values: ["low"],
          disable_supported: false,
          float_via: "not_kwargs.reasoning_effort",
        },
        "chat",
      ),
    ).toEqual({ kind: "discrete", options: [{ value: "low", label: "low" }] });

    const toggle: ReasoningCapability = {
      mode: "known",
      values: [],
      disable_supported: false,
      toggle_via: "chat_template_kwargs.enable_thinking",
    };
    expect(reasoningControlFor(toggle, "chat")).toEqual({
      kind: "toggle",
      key: "enable_thinking",
    });
    expect(reasoningControlFor(toggle, "agent")).toEqual({ kind: "unavailable" });
    expect(
      reasoningControlFor(
        { ...toggle, toggle_via: "not_kwargs.enable_thinking" },
        "chat",
      ),
    ).toEqual({ kind: "unavailable" });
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
        mode: "known",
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

  it("encodes toggle with chat_template_kwargs key and omits default", () => {
    const toggleControl = reasoningControlFor(
      {
        mode: "known",
        values: [],
        disable_supported: false,
        toggle_via: "chat_template_kwargs.enable_thinking",
      },
      "chat",
    );
    expect(toWireReasoning({ kind: "toggle", enabled: false }, toggleControl)).toEqual({
      kind: "toggle",
      key: "enable_thinking",
      enabled: false,
    });
    expect(toWireReasoning({ kind: "default" }, toggleControl)).toBeNull();
  });

  it("always sends the float slider percent converted to 0.0-1.0", () => {
    const floatControl = reasoningControlFor(floatCapability, "chat");
    expect(toWireReasoning({ kind: "default" }, floatControl)).toEqual({
      kind: "float",
      key: "reasoning_effort",
      value: DEFAULT_FLOAT_PERCENT / 100,
    });
    expect(toWireReasoning({ kind: "float", percent: 0 }, floatControl)).toEqual({
      kind: "float",
      key: "reasoning_effort",
      value: 0,
    });
    expect(toWireReasoning({ kind: "float", percent: 5 }, floatControl)).toEqual({
      kind: "float",
      key: "reasoning_effort",
      value: 0.05,
    });
    expect(toWireReasoning({ kind: "float", percent: 100 }, floatControl)).toEqual({
      kind: "float",
      key: "reasoning_effort",
      value: 1,
    });
    // 非 5% 倍数回退到 50% 默认档。
    expect(toWireReasoning({ kind: "float", percent: 23 }, floatControl)).toEqual({
      kind: "float",
      key: "reasoning_effort",
      value: 0.5,
    });
  });

  it("normalizes unsupported selections and checks capability support", () => {
    const control = reasoningControlFor(discrete, "chat");
    expect(normalizeReasoningSelection({ kind: "discrete", value: "medium" }, control)).toEqual({
      kind: "default",
    });
    expect(normalizeReasoningSelection(undefined, control)).toEqual({ kind: "default" });
    expect(
      normalizeReasoningSelection(undefined, reasoningControlFor(floatCapability, "chat")),
    ).toEqual({ kind: "float", percent: 50 });
    expect(selectionSupportedByCapability({ kind: "discrete", value: "low" }, discrete)).toBe(true);
    expect(selectionSupportedByCapability({ kind: "discrete", value: "medium" }, discrete)).toBe(
      false,
    );
    expect(selectionSupportedByCapability({ kind: "toggle", enabled: true }, discrete)).toBe(false);
    expect(selectionSupportedByCapability({ kind: "float", percent: 50 }, floatCapability)).toBe(
      true,
    );
    expect(selectionSupportedByCapability({ kind: "float", percent: 23 }, floatCapability)).toBe(
      false,
    );
  });
});
