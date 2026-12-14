// 全 App 共享的 TNG 配置 model + dirty 检测。
// The RVS address and API Key are GUI-side settings that never enter the TNG config
// JSON (so they cannot be exported or shared), yet changing either needs a tng
// restart, so both take part in dirty alongside the serialized model.
import { ref, type Ref } from "vue";
import { defaultModel, type ConfigModel } from "../formspec";
import { serialize } from "../configmodel";

const model: Ref<ConfigModel> = ref(defaultModel());
const rvsApiKey: Ref<string> = ref("");
// Baseline of the last commit, used for dirty detection.
let lastSavedSerialized = serialize(model.value);
let lastSavedRvsUrl = model.value.rvsUrl;
let lastSavedRvsApiKey = "";

export function useTngConfig() {
  return {
    model,
    rvsApiKey,
    isDirty,
    initialize,
    initializeRvsUrl,
    initializeRvsApiKey,
    currentRvsUrl,
    currentRvsApiKey,
    markSaved,
    serializeCurrent,
  };
}

function isDirty(): boolean {
  return (
    serialize(model.value) !== lastSavedSerialized ||
    // rvsUrl 不再进序列化结果，必须单独比对，否则改地址不会触发重启。
    model.value.rvsUrl !== lastSavedRvsUrl ||
    rvsApiKey.value !== lastSavedRvsApiKey
  );
}

/** Used by bootstrap: restores the model and resets the last-committed baseline. */
function initialize(next: ConfigModel): void {
  model.value = next;
  markSaved();
}

/** 独立恢复缓存中的 RVS 地址，避免有效缓存值被默认值覆盖。 */
function initializeRvsUrl(next: string): void {
  model.value.rvsUrl = next;
  markSaved();
}

/** Restores the cached RVS API Key on its own (empty means the variable is not injected). */
function initializeRvsApiKey(next: string): void {
  rvsApiKey.value = next;
  markSaved();
}

function markSaved(): void {
  lastSavedSerialized = serialize(model.value);
  lastSavedRvsUrl = model.value.rvsUrl;
  lastSavedRvsApiKey = rvsApiKey.value;
}

function currentRvsUrl(): string {
  return model.value.rvsUrl;
}

function currentRvsApiKey(): string {
  return rvsApiKey.value;
}

function serializeCurrent(): string {
  return serialize(model.value);
}
