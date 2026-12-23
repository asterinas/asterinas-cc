export type ReasoningCapability =
  | { mode: "unknown" }
  | { mode: "none" }
  | {
      mode: "discrete";
      values: string[];
      default?: string;
      disable_supported: boolean;
    }
  | { mode: "toggle"; via: string }
  | { mode: "continuous"; via: string; probed_values: number[] };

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
  | { kind: "float"; value: number };

export interface DiscreteReasoningOption {
  value: string;
  label: string;
}

export type ReasoningControl =
  | { kind: "unavailable" }
  | { kind: "discrete"; options: DiscreteReasoningOption[] }
  | { kind: "toggle"; key: string }
  | { kind: "continuous"; key: string; samples: number[] };

export type RunMode = "chat" | "agent";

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
  return key.length > 0 ? key : null;
}

function discreteValues(capability: Extract<ReasoningCapability, { mode: "discrete" }>): string[] {
  const values = [...capability.values];
  if (capability.disable_supported && !values.includes("none")) {
    values.push("none");
  }
  return values;
}

function visibleDiscreteValues(
  capability: Extract<ReasoningCapability, { mode: "discrete" }>,
): string[] {
  return discreteValues(capability).filter((value) => value !== capability.default);
}

export function reasoningControlFor(
  capability: ReasoningCapability | undefined,
  runMode: RunMode,
): ReasoningControl {
  if (!capability) return { kind: "unavailable" };
  switch (capability.mode) {
    case "discrete": {
      const options: DiscreteReasoningOption[] = visibleDiscreteValues(capability).map((value) => ({
        value,
        label: value,
      }));
      return { kind: "discrete", options };
    }
    case "toggle": {
      if (runMode === "agent") return { kind: "unavailable" };
      const key = kwargsKey(capability.via);
      return key ? { kind: "toggle", key } : { kind: "unavailable" };
    }
    case "continuous": {
      if (runMode === "agent") return { kind: "unavailable" };
      const key = kwargsKey(capability.via);
      if (!key || capability.probed_values.length === 0) return { kind: "unavailable" };
      return { kind: "continuous", key, samples: [...capability.probed_values] };
    }
    default:
      return { kind: "unavailable" };
  }
}

export function selectionSupportedByCapability(
  selection: ReasoningUiSelection,
  capability: ReasoningCapability | undefined,
): boolean {
  if (selection.kind === "default") return true;
  if (!capability) return false;
  switch (capability.mode) {
    case "discrete":
      return (
        selection.kind === "discrete" && visibleDiscreteValues(capability).includes(selection.value)
      );
    case "toggle":
      return selection.kind === "toggle";
    case "continuous":
      return selection.kind === "float" && capability.probed_values.includes(selection.value);
    default:
      return false;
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
      if (candidate.kind === "float" && control.samples.includes(candidate.value)) {
        return candidate;
      }
      return defaultReasoningSelection();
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
      return normalized.kind === "float"
        ? { kind: "float", key: control.key, value: normalized.value }
        : null;
  }
}
