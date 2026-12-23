<script setup lang="ts">
import { computed } from "vue";
import {
  defaultReasoningSelection,
  normalizeReasoningSelection,
  type DiscreteReasoningOption,
  type ReasoningControl,
  type ReasoningUiSelection,
} from "../reasoning";

const props = defineProps<{
  control: ReasoningControl;
  selection: ReasoningUiSelection;
}>();

const emit = defineEmits<{
  (event: "update:selection", selection: ReasoningUiSelection): void;
}>();

const activeSelection = computed(() => normalizeReasoningSelection(props.selection, props.control));

function selectDiscrete(option: DiscreteReasoningOption): void {
  emit(
    "update:selection",
    isDiscreteActive(option)
      ? defaultReasoningSelection()
      : { kind: "discrete", value: option.value },
  );
}

function selectToggle(enabled: boolean): void {
  emit(
    "update:selection",
    isToggleActive(enabled) ? defaultReasoningSelection() : { kind: "toggle", enabled },
  );
}

function selectFloat(value: number): void {
  emit(
    "update:selection",
    isFloatActive(value) ? defaultReasoningSelection() : { kind: "float", value },
  );
}

function isDiscreteActive(option: DiscreteReasoningOption): boolean {
  return activeSelection.value.kind === "discrete" && activeSelection.value.value === option.value;
}

function isToggleActive(enabled: boolean): boolean {
  return activeSelection.value.kind === "toggle" && activeSelection.value.enabled === enabled;
}

function isFloatActive(value: number): boolean {
  return activeSelection.value.kind === "float" && activeSelection.value.value === value;
}

const toggleOptions = computed(() =>
  props.control.kind === "toggle"
    ? [
        { value: true, label: "on" },
        { value: false, label: "off" },
      ]
    : [],
);

const floatOptions = computed(() =>
  props.control.kind === "continuous"
    ? props.control.samples.map((value) => ({ value, label: String(value) }))
    : [],
);
</script>

<template>
  <div class="reasoning-control">
    <span v-if="control.kind === 'unavailable'" class="reasoning-unavailable">
      思考强度不可调
    </span>
    <div
      v-else-if="control.kind === 'discrete'"
      class="reasoning-options"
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
      </button>
    </div>
    <div
      v-else-if="control.kind === 'toggle'"
      class="reasoning-options"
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
        {{ option.label }}
      </button>
    </div>
    <div
      v-else-if="control.kind === 'continuous'"
      class="reasoning-options"
      role="radiogroup"
      aria-label="思考强度"
    >
      <button
        v-for="option in floatOptions"
        :key="String(option.value)"
        type="button"
        class="reasoning-option"
        :data-value="String(option.value)"
        :class="{ 'reasoning-option-active': isFloatActive(option.value) }"
        :aria-pressed="isFloatActive(option.value)"
        @click="selectFloat(option.value)"
      >
        {{ option.label }}
      </button>
    </div>
  </div>
</template>
