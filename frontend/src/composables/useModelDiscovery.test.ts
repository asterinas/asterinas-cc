import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { useInferenceConfig } from "./useInferenceConfig";
import {
  MODEL_DISCOVERY_REFRESH_MS,
  resetModelDiscovery,
  useModelDiscovery,
} from "./useModelDiscovery";

const discoverModels = vi.hoisted(() => vi.fn());
vi.mock("../tauri", () => ({ discoverModels }));

describe("useModelDiscovery silent refresh", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(0);
    discoverModels.mockReset();
    resetModelDiscovery();
    useInferenceConfig().failModelDiscovery();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("refreshes loaded models after the interval and keeps old list on failure", async () => {
    const { refreshModels, retryModelDiscovery } = useModelDiscovery();
    const state = useInferenceConfig();
    discoverModels.mockResolvedValueOnce([
      {
        id: "model-a",
        reasoning: {
          mode: "discrete",
          values: ["low", "high", "none"],
          default: "none",
          disable_supported: false,
        },
      },
    ]);
    await refreshModels();
    expect(state.modelDiscoveryState.value).toBe("loaded-nonempty");
    expect(state.modelIds.value).toEqual(["model-a"]);
    state.setReasoningSelection("model-a", { kind: "discrete", value: "high" });

    // 未到刷新间隔不重复请求。
    retryModelDiscovery();
    expect(discoverModels).toHaveBeenCalledTimes(1);

    vi.setSystemTime(MODEL_DISCOVERY_REFRESH_MS);
    discoverModels.mockRejectedValueOnce(new Error("gateway down"));
    retryModelDiscovery();
    await flushPromises();
    expect(discoverModels).toHaveBeenCalledTimes(2);
    expect(state.modelDiscoveryState.value).toBe("loaded-nonempty");
    expect(state.modelIds.value).toEqual(["model-a"]);
    expect(state.reasoningSelectionFor("model-a")).toEqual({
      kind: "discrete",
      value: "high",
    });

    // 下一次刷新成功时更新能力，失效选择回退默认。
    vi.setSystemTime(MODEL_DISCOVERY_REFRESH_MS * 2);
    discoverModels.mockResolvedValueOnce([
      {
        id: "model-a",
        reasoning: {
          mode: "discrete",
          values: ["low"],
          default: "low",
          disable_supported: false,
        },
      },
    ]);
    retryModelDiscovery();
    await flushPromises();
    expect(discoverModels).toHaveBeenCalledTimes(3);
    expect(state.modelDiscoveryState.value).toBe("loaded-nonempty");
    expect(state.reasoningSelectionFor("model-a")).toEqual({ kind: "default" });
  });
});
