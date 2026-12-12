// 全 App 共享的全链路远程证明对比配置。
// 它不进 TNG 配置的 dirty 基线：改动只影响客户端自身的采集与对比，不重启 tng。
// 凭据只留在本机设置缓存，不进入 TNG 子进程环境、日志或导出。
import { ref, type Ref } from "vue";
import { DEFAULT_TRACE_RECHECK, type TraceRecheckSettings } from "../traceRecheckConfig";

const traceRecheck: Ref<TraceRecheckSettings> = ref({ ...DEFAULT_TRACE_RECHECK });

function traceRecheckSnapshot(): TraceRecheckSettings {
  return { ...traceRecheck.value };
}

/** 设置页改动：只更新共享状态，随设置缓存一起持久化。 */
function updateTraceRecheck(next: TraceRecheckSettings): void {
  traceRecheck.value = { ...next };
}

/** 局部字段更新，保留其余字段。 */
function patchTraceRecheck(patch: Partial<TraceRecheckSettings>): void {
  traceRecheck.value = { ...traceRecheck.value, ...patch };
}

/** bootstrap 恢复：直接用缓存值替换默认值。 */
function initializeTraceRecheck(next: TraceRecheckSettings): void {
  traceRecheck.value = { ...next };
}

export function useTraceRecheckConfig() {
  return {
    traceRecheck,
    traceRecheckSnapshot,
    updateTraceRecheck,
    patchTraceRecheck,
    initializeTraceRecheck,
  };
}
