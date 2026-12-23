// 模型发现：清单、选中模型与发现状态统一取自 useInferenceConfig。
// 推理页与远程证明报告页共用同一份状态与同一个在途锁，避免重复请求与两份选中模型。
import { discoverModels } from "../tauri";
import { useInferenceConfig } from "./useInferenceConfig";
import { useTngConfig } from "./useTngConfig";

/** 模型发现的重试间隔：远端模型可能比网关晚就绪，空清单不是终态。 */
export const MODEL_DISCOVERY_RETRY_MS = 10_000;

/** 已加载清单后的静默刷新间隔：能力可能从 unknown 变为 known。 */
export const MODEL_DISCOVERY_REFRESH_MS = 60_000;

let inFlight = false;
let lastAttemptAt = 0;

export interface ModelDiscoveryOptions {
  /** 后台重试：不切到加载态，也不提示错误。 */
  silent?: boolean;
  /** 失败回调；不传则不提示，由调用方用页面内状态呈现。 */
  onError?: (message: string) => void;
}

/** 清空在途与节流状态；仅用于测试，生产路径不应调用。 */
export function resetModelDiscovery(): void {
  inFlight = false;
  lastAttemptAt = 0;
}

export function useModelDiscovery() {
  const { modelDiscoveryState, replaceModelList, startModelDiscovery, failModelDiscovery } =
    useInferenceConfig();
  const { serializeCurrent } = useTngConfig();

  /**
   * 刷新模型清单。
   *
   * 直接问入口 origin，不经过反代：模型发现与 TNG 是否运行无关，因此不等反代端口。
   */
  async function refreshModels(options: ModelDiscoveryOptions = {}): Promise<void> {
    if (inFlight) return;
    inFlight = true;
    lastAttemptAt = Date.now();
    if (!options.silent) startModelDiscovery();
    try {
      const models = await discoverModels(serializeCurrent());
      if (models === null) {
        // 还没有可用入口：这是配置状态，不是请求失败。
        failModelDiscovery();
      } else {
        replaceModelList(models);
      }
    } catch (error) {
      if (!(options.silent && modelDiscoveryState.value === "loaded-nonempty")) {
        failModelDiscovery();
      }
      options.onError?.(String(error));
    } finally {
      inFlight = false;
    }
  }

  /** 清单为空或失败时按重试间隔补取；已加载清单后按刷新间隔静默更新能力。 */
  function retryModelDiscovery(): void {
    if (inFlight) return;
    if (modelDiscoveryState.value === "loaded-nonempty") {
      if (Date.now() - lastAttemptAt < MODEL_DISCOVERY_REFRESH_MS) return;
      void refreshModels({ silent: true });
      return;
    }
    if (Date.now() - lastAttemptAt < MODEL_DISCOVERY_RETRY_MS) return;
    void refreshModels({ silent: true });
  }

  return { modelDiscoveryState, refreshModels, retryModelDiscovery };
}
