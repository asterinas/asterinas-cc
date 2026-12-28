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
    };
    expect(restoredTraceRecheck(cached)).toEqual(cached);
  });

  it("falls back to an empty address when infravsUrl is malformed", () => {
    for (const infravsUrl of [
      "ht tp://bad host!!",
      "capi.tsk.com",
      "https://",
      "https://capi.tsk.com@evil.com",
      42,
      null,
    ]) {
      const restored = restoredTraceRecheck({
        infravsUrl,
        infravsApiKey: "key",
        referenceMode: "rvs",
        bundlePath: "",
      });
      expect(restored.infravsUrl).toBe("");
      expect(restored.infravsApiKey).toBe("key");
    }
  });

  it("keeps format-valid http and loopback infravs addresses", () => {
    for (const infravsUrl of ["http://capi.tsk.com:30524", "https://127.0.0.1:19443"]) {
      const restored = restoredTraceRecheck({
        infravsUrl,
        infravsApiKey: "key",
        referenceMode: "rvs",
        bundlePath: "",
      });
      expect(restored.infravsUrl).toBe(infravsUrl);
    }
  });

  it("ignores legacy certificate and tenant fields from older caches", () => {
    const restored = restoredTraceRecheck({
      infravsUrl: "http://infravs:3893",
      infravsApiKey: "key",
      referenceMode: "rvs",
      bundlePath: "",
      tenantId: "tenant",
      acceptAnyCert: false,
    });
    expect(restored).toEqual({
      infravsUrl: "http://infravs:3893",
      infravsApiKey: "key",
      referenceMode: "rvs",
      bundlePath: "",
    });
    expect(restored).not.toHaveProperty("tenantId");
    expect(restored).not.toHaveProperty("acceptAnyCert");
    expect(DEFAULT_TENANT_ID).toBe("00000000-0000-0000-0000-000000000002");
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
