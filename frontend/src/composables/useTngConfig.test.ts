import { beforeEach, describe, expect, it } from "vitest";
import { useTngConfig } from "./useTngConfig";
import { useInferenceConfig } from "./useInferenceConfig";
import { defaultModel } from "../formspec";

describe("useTngConfig dirty", () => {
  beforeEach(() => {
    const { initialize, initializeRvsApiKey } = useTngConfig();
    initialize(defaultModel());
    initializeRvsApiKey("");
  });

  it("仅改 RVS API Key 也算 dirty，提交后复位", () => {
    const { rvsApiKey, isDirty, markSaved } = useTngConfig();
    expect(isDirty()).toBe(false);

    rvsApiKey.value = "adm-key";
    expect(isDirty()).toBe(true);

    markSaved();
    expect(isDirty()).toBe(false);
  });

  it("仅改 RVS 地址（属 model 序列化）也算 dirty", () => {
    const { model, isDirty } = useTngConfig();
    expect(isDirty()).toBe(false);

    model.value.rvsUrl = "https://private-rvs.example.com:8443";
    expect(isDirty()).toBe(true);
  });

  it("改推理 apiKey 不影响 TNG dirty（它不参与重启判定）", () => {
    const { isDirty } = useTngConfig();
    const { initializeApiKey } = useInferenceConfig();

    initializeApiKey("sk-inference");
    expect(isDirty()).toBe(false);
  });

  it("恢复 RVS API Key 时重置基线，不把恢复动作本身当成 dirty", () => {
    const { initializeRvsApiKey, isDirty } = useTngConfig();
    initializeRvsApiKey("adm-restored");
    expect(isDirty()).toBe(false);
  });
});
