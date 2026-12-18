import { describe, expect, it } from "vitest";
import {
  DEFAULT_TENANT_ID,
  DEFAULT_TRACE_RECHECK,
  traceRecheckBlockedReason,
  restoredTraceRecheck,
  type TraceRecheckSettings,
} from "./traceRecheckConfig";

describe("restoredTraceRecheck", () => {
  it("falls back to defaults for missing or invalid fields", () => {
    const restored = restoredTraceRecheck({ referenceMode: "other" });
    expect(restored).toEqual(DEFAULT_TRACE_RECHECK);
  });

  it("restores a complete cache", () => {
    const cached: TraceRecheckSettings = {
      infravsUrl: "http://infravs:3893",
      infravsApiKey: "key",
      referenceMode: "rvs",
      bundlePath: "",
      tenantId: "tenant",
      acceptAnyCert: false,
    };
    expect(restoredTraceRecheck(cached)).toEqual(cached);
  });

  it("defaults to accepting any certificate when the cached flag is missing or invalid", () => {
    expect(restoredTraceRecheck({}).acceptAnyCert).toBe(true);
    expect(restoredTraceRecheck({ acceptAnyCert: "yes" }).acceptAnyCert).toBe(true);
    expect(restoredTraceRecheck({ acceptAnyCert: false }).acceptAnyCert).toBe(false);
  });

  it("restores the default tenant when the cached value is blank", () => {
    expect(restoredTraceRecheck({ tenantId: "  " }).tenantId).toBe(DEFAULT_TENANT_ID);
  });
});

describe("traceRecheckBlockedReason", () => {
  const base: TraceRecheckSettings = {
    ...DEFAULT_TRACE_RECHECK,
    infravsUrl: "http://infravs:3893",
  };

  it("requires the record service address", () => {
    expect(traceRecheckBlockedReason({ ...base, infravsUrl: " ", bundlePath: "/b" }, "")).toBe(
      "请填写证明服务地址",
    );
  });

  it("requires the selected source to be configured", () => {
    expect(traceRecheckBlockedReason({ ...base, referenceMode: "bundle" }, "https://rvs")).toBe(
      "请导入本地参考值容器",
    );
    expect(
      traceRecheckBlockedReason({ ...base, referenceMode: "bundle", bundlePath: "/b" }, ""),
    ).toBe("");
    expect(traceRecheckBlockedReason({ ...base, referenceMode: "rvs" }, " ")).toBe(
      "请在「设置」的参考值服务配置中填写地址",
    );
    expect(traceRecheckBlockedReason({ ...base, referenceMode: "rvs" }, "https://rvs")).toBe("");
  });
});
