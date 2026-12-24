export type ReasoningCapability =
  | { mode: "unknown" }
  | { mode: "none" }
  | {
      mode: "known";
      values: string[];
      default?: string;
      disable_supported: boolean;
      toggle_via?: string;
      float_via?: string;
    };

export interface DiscoveredModel {
  id: string;
  reasoning: ReasoningCapability;
}

export type ReasoningSelection =
  | { kind: "discrete"; value: string }
  | { kind: "toggle"; key: string; enabled: boolean }
  | { kind: "float"; key: string; value: number };

export type ReasoningUiSelection =
  | { kind: "default" }
  | { kind: "discrete"; value: string }
  | { kind: "toggle"; enabled: boolean }
  | { kind: "float"; percent: number };

export interface DiscreteReasoningOption {
  value: string;
  label: string;
}

export type ReasoningControl =
  | { kind: "unavailable" }
  | { kind: "discrete"; options: DiscreteReasoningOption[] }
  | { kind: "toggle"; key: string }
  | { kind: "continuous"; key: string };

export type RunMode = "chat" | "agent";

export const FLOAT_SLIDER_MIN_PERCENT = 0;
export const FLOAT_SLIDER_MAX_PERCENT = 100;
export const FLOAT_SLIDER_STEP_PERCENT = 5;
export const DEFAULT_FLOAT_PERCENT = 50;

export function isValidFloatPercent(percent: number): boolean {
  return (
    Number.isInteger(percent) &&
    percent >= FLOAT_SLIDER_MIN_PERCENT &&
    percent <= FLOAT_SLIDER_MAX_PERCENT &&
    percent % FLOAT_SLIDER_STEP_PERCENT === 0
  );
}

export function defaultReasoningSelection(): ReasoningUiSelection {
  return { kind: "default" };
}

export function normalizeDiscoveredModel(item: string | DiscoveredModel): DiscoveredModel {
  if (typeof item === "string") {
    return { id: item, reasoning: { mode: "unknown" } };
  }
  const reasoning = item.reasoning;
  if (!reasoning || typeof reasoning !== "object" || typeof reasoning.mode !== "string") {
    return { id: item.id, reasoning: { mode: "unknown" } };
  }
  return item;
}

export function normalizeDiscoveredModels(
  items: Array<string | DiscoveredModel>,
): DiscoveredModel[] {
  return items.map(normalizeDiscoveredModel);
}

function kwargsKey(via: unknown): string | null {
  if (typeof via !== "string") return null;
  const prefix = "chat_template_kwargs.";
  if (!via.startsWith(prefix)) return null;
  const key = via.slice(prefix.length);
  return key.trim().length > 0 ? key : null;
}

function discreteValues(
  capability: Extract<ReasoningCapability, { mode: "known" }>,
): string[] {
  const values = [...capability.values];
  if (capability.disable_supported && !values.includes("none")) {
    values.push("none");
  }
  return values;
}

function visibleDiscreteValues(
  capability: Extract<ReasoningCapability, { mode: "known" }>,
): string[] {
  return discreteValues(capability).filter((value) => value !== capability.default);
}

function discreteControl(capability: Extract<ReasoningCapability, { mode: "known" }>): ReasoningControl {
  return {
    kind: "discrete",
    options: visibleDiscreteValues(capability).map((value) => ({ value, label: value })),
  };
}

export function reasoningControlFor(
  capability: ReasoningCapability | undefined,
  runMode: RunMode,
): ReasoningControl {
  if (!capability || capability.mode !== "known") return { kind: "unavailable" };
  const hasDiscrete = capability.values.length > 0;
  if (runMode === "agent") {
    return hasDiscrete ? discreteControl(capability) : { kind: "unavailable" };
  }
  const floatKey = kwargsKey(capability.float_via);
  if (floatKey) return { kind: "continuous", key: floatKey };
  if (hasDiscrete) return discreteControl(capability);
  const toggleKey = kwargsKey(capability.toggle_via);
  if (toggleKey) return { kind: "toggle", key: toggleKey };
  return { kind: "unavailable" };
}

export function selectionSupportedByCapability(
  selection: ReasoningUiSelection,
  capability: ReasoningCapability | undefined,
): boolean {
  if (selection.kind === "default") return true;
  if (!capability || capability.mode !== "known") return false;
  switch (selection.kind) {
    case "discrete":
      return (
        capability.values.length > 0 &&
        visibleDiscreteValues(capability).includes(selection.value)
      );
    case "toggle":
      return kwargsKey(capability.toggle_via) !== null;
    case "float":
      return kwargsKey(capability.float_via) !== null && isValidFloatPercent(selection.percent);
  }
}

export function normalizeReasoningSelection(
  selection: ReasoningUiSelection | undefined,
  control: ReasoningControl,
): ReasoningUiSelection {
  const candidate = selection ?? defaultReasoningSelection();
  switch (control.kind) {
    case "unavailable":
      return defaultReasoningSelection();
    case "discrete":
      if (
        candidate.kind === "discrete" &&
        control.options.some((option) => option.value === candidate.value)
      ) {
        return candidate;
      }
      return defaultReasoningSelection();
    case "toggle":
      return candidate.kind === "toggle" ? candidate : defaultReasoningSelection();
    case "continuous":
      if (candidate.kind === "float" && isValidFloatPercent(candidate.percent)) {
        return candidate;
      }
      return { kind: "float", percent: DEFAULT_FLOAT_PERCENT };
  }
}

export function toWireReasoning(
  selection: ReasoningUiSelection,
  control: ReasoningControl,
): ReasoningSelection | null {
  const normalized = normalizeReasoningSelection(selection, control);
  switch (control.kind) {
    case "unavailable":
      return null;
    case "discrete":
      return normalized.kind === "discrete" ? { kind: "discrete", value: normalized.value } : null;
    case "toggle":
      return normalized.kind === "toggle"
        ? { kind: "toggle", key: control.key, enabled: normalized.enabled }
        : null;
    case "continuous":
      if (normalized.kind !== "float") return null;
      return {
        kind: "float",
        key: control.key,
        value: Math.round(normalized.percent) / 100,
      };
  }
}
