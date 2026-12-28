<script setup lang="ts">
// 服务地址输入：域名 + 端口两个独立控件，设置页与报告页共用同一形态与校验逻辑。
import { computed, ref, watch } from "vue";
import { Input as AInput, InputGroup as AInputGroup } from "ant-design-vue";
import { joinRvsUrl, splitRvsUrl, validateServiceUrl } from "../rvsAddress";
import PortInput from "./PortInput.vue";

const props = defineProps<{
  value: string;
  disabled?: boolean;
  placeholder: string;
  portPlaceholder: string;
  hostTestId: string;
  portTestId: string;
  errorTestId: string;
  warningTestId?: string;
  errorMessage?: string;
}>();

const emit = defineEmits<{
  "update:value": [value: string];
  change: [];
  "invalid-change": [invalid: boolean];
}>();

const parts = computed(() => splitRvsUrl(props.value));
const hostDraft = ref("");
const portDraft = ref<number | null>(null);
const hostError = ref(false);

watch(hostError, (invalid) => emit("invalid-change", invalid));

function syncFromValue(value: string): void {
  const split = splitRvsUrl(value);
  hostDraft.value = split.host;
  portDraft.value = split.port;
  hostError.value = value.trim() !== "" && !validateServiceUrl(value.trim());
}

function draftMatchesValue(value: string): boolean {
  const trimmed = hostDraft.value.trim();
  if (trimmed === "") return value.trim() === "";
  if (!validateServiceUrl(trimmed)) return false;
  const split = splitRvsUrl(trimmed);
  const nextPort = split.hasPath ? null : (split.port ?? portDraft.value);
  return joinRvsUrl(split.host, nextPort) === value;
}

syncFromValue(props.value);
watch(
  () => props.value,
  (value) => {
    // 输入过程中 emit 会让父级回传同一地址；此时保留用户正在编辑的原文草稿，
    // 否则带端口的地址会被剥掉端口，逐键输入无法完成。
    if (draftMatchesValue(value)) {
      hostError.value = false;
      return;
    }
    syncFromValue(value);
  },
);

function updateHost(raw: string): void {
  hostDraft.value = raw;
  const trimmed = raw.trim();
  if (trimmed === "") {
    hostError.value = false;
    portDraft.value = null;
    emit("update:value", "");
    return;
  }
  if (!validateServiceUrl(trimmed)) {
    hostError.value = true;
    return;
  }
  const split = splitRvsUrl(trimmed);
  const nextPort = split.hasPath ? null : (split.port ?? portDraft.value);
  const candidate = joinRvsUrl(split.host, nextPort);
  if (!validateServiceUrl(candidate)) {
    hostError.value = true;
    return;
  }
  hostError.value = false;
  portDraft.value = nextPort;
  emit("update:value", candidate);
}

function onHostBlur(): void {
  const trimmed = hostDraft.value.trim();
  if (trimmed === "") {
    hostDraft.value = "";
    emit("change");
    return;
  }
  if (!validateServiceUrl(trimmed)) {
    // 非法状态失焦：用已保存的合法配置覆盖非法草稿。
    syncFromValue(props.value);
    emit("change");
    return;
  }
  const split = splitRvsUrl(trimmed);
  hostDraft.value = split.hasPath ? trimmed : split.host;
  emit("change");
}

function updatePort(port: number | null): void {
  portDraft.value = port;
  const trimmed = hostDraft.value.trim();
  if (trimmed === "") {
    hostError.value = false;
    emit("update:value", "");
    return;
  }
  if (!validateServiceUrl(trimmed)) {
    hostError.value = true;
    return;
  }
  const split = splitRvsUrl(trimmed);
  const candidate = joinRvsUrl(split.host, port);
  if (!validateServiceUrl(candidate)) {
    hostError.value = true;
    return;
  }
  hostError.value = false;
  hostDraft.value = split.hasPath ? trimmed : split.host;
  emit("update:value", candidate);
}

function onPortFocusout(): void {
  const trimmed = hostDraft.value.trim();
  if (trimmed !== "" && !validateServiceUrl(trimmed)) {
    syncFromValue(props.value);
  }
  emit("change");
}
</script>

<template>
  <div class="service-address-field">
    <AInputGroup compact>
      <AInput
        :value="hostDraft"
        :disabled="disabled"
        :status="hostError ? 'error' : undefined"
        :placeholder="placeholder"
        :data-test="hostTestId"
        style="width: calc(100% - 112px)"
        autocapitalize="off"
        autocorrect="off"
        spellcheck="false"
        @update:value="updateHost"
        @blur="onHostBlur"
      />
      <PortInput
        :model-value="portDraft"
        :disabled="disabled || parts.hasPath"
        width="112px"
        :placeholder="portPlaceholder"
        :data-test="portTestId"
        @update:model-value="updatePort"
        @focusout="onPortFocusout"
      />
    </AInputGroup>
    <div v-if="hostError || parts.hasPath" class="service-address-warnings">
      <div v-if="hostError" class="subblock-warning" :data-test="errorTestId">
        {{ errorMessage ?? "地址格式非法，请输入完整的 URL（例如 https://example.com）" }}
      </div>
      <div v-if="parts.hasPath" class="subblock-warning" :data-test="warningTestId">
        当前地址含路径或非标准格式，界面不支持编辑这部分，已按原值保留。
      </div>
    </div>
  </div>
</template>

<style scoped>
.service-address-field {
  position: relative;
  width: 100%;
}
.service-address-warnings {
  position: absolute;
  top: 100%;
  left: 0;
  right: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
  margin-top: 2px;
  pointer-events: none;
}
.service-address-warnings .subblock-warning {
  margin-top: 0;
}
</style>
