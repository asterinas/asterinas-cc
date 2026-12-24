<script setup lang="ts">
import { computed } from "vue";
import {
  DEFAULT_FLOAT_PERCENT,
  FLOAT_SLIDER_MAX_PERCENT,
  FLOAT_SLIDER_MIN_PERCENT,
  FLOAT_SLIDER_STEP_PERCENT,
  defaultReasoningSelection,
  isValidFloatPercent,
  normalizeReasoningSelection,
  type DiscreteReasoningOption,
  type ReasoningControl,
  type ReasoningUiSelection,
} from "../reasoning";

const props = defineProps<{
  control: ReasoningControl;
  selection: ReasoningUiSelection;
  open: boolean;
}>();

const emit = defineEmits<{
  (event: "update:selection", selection: ReasoningUiSelection): void;
  (event: "toggle"): void;
}>();

const activeSelection = computed(() => normalizeReasoningSelection(props.selection, props.control));

const isDefault = computed(() => {
  if (props.control.kind === "continuous") return props.selection.kind !== "float";
  return activeSelection.value.kind === "default";
});

const triggerLabel = computed(() => {
  const control = props.control;
  if (control.kind === "unavailable") return "思考强度不可调";
  if (isDefault.value) return "默认";
  const active = activeSelection.value;
  if (active.kind === "discrete") return active.value;
  if (active.kind === "toggle") return active.enabled ? "on" : "off";
  if (active.kind === "float") return `${active.percent}%`;
  return "默认";
});

const triggerActive = computed(() => props.control.kind !== "unavailable" && !isDefault.value);

function selectDefault(): void {
  emit("update:selection", defaultReasoningSelection());
}

function selectDiscrete(option: DiscreteReasoningOption): void {
  if (isDiscreteActive(option)) return;
  emit("update:selection", { kind: "discrete", value: option.value });
}

function selectToggle(enabled: boolean): void {
  emit(
    "update:selection",
    isToggleActive(enabled) ? defaultReasoningSelection() : { kind: "toggle", enabled },
  );
}

function selectFloat(event: Event): void {
  const percent = Number((event.target as HTMLInputElement).value);
  if (!isValidFloatPercent(percent)) return;
  emit("update:selection", { kind: "float", percent });
}

function isDiscreteActive(option: DiscreteReasoningOption): boolean {
  return activeSelection.value.kind === "discrete" && activeSelection.value.value === option.value;
}

function isToggleActive(enabled: boolean): boolean {
  return activeSelection.value.kind === "toggle" && activeSelection.value.enabled === enabled;
}

const floatPercent = computed(() => {
  const active = activeSelection.value;
  return active.kind === "float" ? active.percent : DEFAULT_FLOAT_PERCENT;
});

const toggleOptions = computed(() =>
  props.control.kind === "toggle"
    ? [
        { value: true, label: "on" },
        { value: false, label: "off" },
      ]
    : [],
);
</script>

<template>
  <div class="reasoning-control">
    <button
      type="button"
      class="control-trigger reasoning-trigger"
      :class="{ open, active: triggerActive, disabled: control.kind === 'unavailable' }"
      :disabled="control.kind === 'unavailable'"
      aria-label="思考强度"
      aria-haspopup="dialog"
      :aria-expanded="open"
      @click="emit('toggle')"
    >
      <span v-if="control.kind === 'unavailable'" class="reasoning-unavailable">
        思考强度不可调
      </span>
      <template v-else>
        <svg
          class="control-icon"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.8"
          stroke-linecap="round"
          stroke-linejoin="round"
          aria-hidden="true"
        >
          <circle cx="12" cy="12" r="3" />
          <path
            d="M12 2v3M12 19v3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M2 12h3M19 12h3M4.9 19.1L7 17M17 7l2.1-2.1"
          />
        </svg>
        <span class="trigger-label reasoning-trigger-label">{{ triggerLabel }}</span>
      </template>
    </button>

    <div
      v-if="control.kind !== 'unavailable'"
      class="drawer reasoning-drawer align-right"
      :class="{ open }"
      role="dialog"
      aria-label="思考强度"
    >
      <button
        type="button"
        class="reasoning-default-row"
        :class="{ selected: isDefault }"
        data-action="default"
        @click="selectDefault"
      >
        <span>默认</span>
        <span class="sub">{{ isDefault ? "当前" : "不指定" }}</span>
      </button>

      <template v-if="control.kind === 'discrete'">
        <div class="drawer-title">离散选项</div>
        <div
          class="reasoning-options reasoning-option-list"
          role="radiogroup"
          aria-label="思考强度"
        >
          <button
            v-for="option in control.options"
            :key="option.value"
            type="button"
            class="reasoning-option"
            :data-value="option.value"
            :class="{ 'reasoning-option-active': isDiscreteActive(option) }"
            :aria-pressed="isDiscreteActive(option)"
            @click="selectDiscrete(option)"
          >
            <span>{{ option.label }}</span>
            <svg
              class="menu-check"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2.4"
              stroke-linecap="round"
              stroke-linejoin="round"
              aria-hidden="true"
            >
              <path d="M5 12.5l4.5 4.5L19 7.5" />
            </svg>
          </button>
        </div>
      </template>

      <template v-else-if="control.kind === 'toggle'">
        <div class="drawer-title">开关选项</div>
        <div
          class="reasoning-options reasoning-option-list"
          role="radiogroup"
          aria-label="思考强度"
        >
          <button
            v-for="option in toggleOptions"
            :key="String(option.value)"
            type="button"
            class="reasoning-option"
            :data-value="String(option.value)"
            :class="{ 'reasoning-option-active': isToggleActive(option.value) }"
            :aria-pressed="isToggleActive(option.value)"
            @click="selectToggle(option.value)"
          >
            <span>{{ option.label }}</span>
            <svg
              class="menu-check"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2.4"
              stroke-linecap="round"
              stroke-linejoin="round"
              aria-hidden="true"
            >
              <path d="M5 12.5l4.5 4.5L19 7.5" />
            </svg>
          </button>
        </div>
      </template>

      <template v-else-if="control.kind === 'continuous'">
        <div class="drawer-title">连续强度</div>
        <div class="reasoning-slider">
          <input
            class="reasoning-slider-input"
            type="range"
            :min="FLOAT_SLIDER_MIN_PERCENT"
            :max="FLOAT_SLIDER_MAX_PERCENT"
            :step="FLOAT_SLIDER_STEP_PERCENT"
            :value="floatPercent"
            aria-label="思考强度"
            @input="selectFloat"
          />
          <div class="reasoning-slider-meta">
            <span class="reasoning-slider-value">{{ floatPercent }}%</span>
            <span class="reasoning-slider-caption"
              >拖动滑块设置思考预算占比；不选时按模型默认。</span
            >
          </div>
        </div>
      </template>
    </div>
  </div>
</template>
