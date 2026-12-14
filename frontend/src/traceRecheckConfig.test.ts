import { describe, expect, it } from "vitest";
import {
  DEFAULT_TENANT_ID,
  DEFAULT_TRACE_RECHECK,
  isTraceRecheckReady,
  normalizeExpectedHops,
  normalizePollIntervalMs,
  normalizePollTimeoutSeconds,
  restoredTraceRecheck,
  type TraceRecheckSettings,
} from "./traceRecheckConfig";

describe("trace recheck defaults", () => {
  it("enables the feature, trusts any certificate and expects two hops by default", () => {
    expect(DEFAULT_TRACE_RECHECK.enabled).toBe(true);
    expect(DEFAULT_TRACE_RECHECK.referenceMode).toBe("bundle");
    expect(DEFAULT_TRACE_RECHECK.acceptAnyCert).toBe(true);
    expect(DEFAULT_TRACE_RECHECK.expectedHops).toBe(2);
    expect(DEFAULT_TRACE_RECHECK.tenantId).toBe(DEFAULT_TENANT_ID);
  });
});

describe("normalisation", () => {
  it("accepts in-range values and falls back otherwise", () => {
    expect(normalizePollTimeoutSeconds(1)).toBe(1);
    expect(normalizePollTimeoutSeconds(120)).toBe(120);
    expect(normalizePollTimeoutSeconds(0)).toBe(10);
    expect(normalizePollTimeoutSeconds("30")).toBe(10);

    expect(normalizePollIntervalMs(100)).toBe(100);
    expect(normalizePollIntervalMs(5000)).toBe(5000);
    expect(normalizePollIntervalMs(50)).toBe(500);

    expect(normalizeExpectedHops(2)).toBe(2);
    expect(normalizeExpectedHops(16)).toBe(16);
    expect(normalizeExpectedHops(0)).toBeNull();
    expect(normalizeExpectedHops(null)).toBeNull();
    expect(normalizeExpectedHops("")).toBeNull();
  });
});

describe("restoredTraceRecheck", () => {
  it("falls back to defaults for missing or invalid fields", () => {
    const restored = restoredTraceRecheck({ enabled: "yes", referenceMode: "other" });
    expect(restored).toEqual(DEFAULT_TRACE_RECHECK);
  });

  it("restores a complete cache", () => {
    const cached: TraceRecheckSettings = {
      enabled: true,
      infravsUrl: "http://infravs:3893",
      infravsApiKey: "key",
      referenceMode: "rvs",
      bundlePath: "",
      rvsUrl: "https://rvs",
      rvsApiKey: "rvs-key",
      tenantId: "tenant",
      acceptAnyCert: true,
      expectedHops: 2,
      pollTimeoutSeconds: 20,
      pollIntervalMs: 1000,
    };
    expect(restoredTraceRecheck(cached)).toEqual(cached);
  });

  it("defaults to accepting any certificate when the cached flag is missing or invalid", () => {
    expect(restoredTraceRecheck({}).acceptAnyCert).toBe(true);
    expect(restoredTraceRecheck({ acceptAnyCert: "yes" }).acceptAnyCert).toBe(true);
    expect(restoredTraceRecheck({ acceptAnyCert: false }).acceptAnyCert).toBe(false);
  });

  it("ignores a cached disabled flag because the switch no longer exists", () => {
    expect(restoredTraceRecheck({ enabled: false }).enabled).toBe(true);
  });

  it("fixes the hop count at two regardless of the cached value", () => {
    expect(restoredTraceRecheck({}).expectedHops).toBe(2);
    expect(restoredTraceRecheck({ expectedHops: null }).expectedHops).toBe(2);
    expect(restoredTraceRecheck({ expectedHops: 3 }).expectedHops).toBe(2);
  });

  it("restores the default tenant when the cached value is blank", () => {
    expect(restoredTraceRecheck({ tenantId: "  " }).tenantId).toBe(DEFAULT_TENANT_ID);
  });

  it("keeps both source selections when switching", () => {
    const restored = restoredTraceRecheck({
      referenceMode: "rvs",
      bundlePath: "/tmp/bundle.tar.gz",
      rvsUrl: "https://rvs",
    });
    expect(restored.referenceMode).toBe("rvs");
    expect(restored.bundlePath).toBe("/tmp/bundle.tar.gz");
    expect(restored.rvsUrl).toBe("https://rvs");
  });
});

describe("isTraceRecheckReady", () => {
  const base: TraceRecheckSettings = {
    ...DEFAULT_TRACE_RECHECK,
    enabled: true,
    infravsUrl: "http://infravs:3893",
  };

  it("ignores the legacy enabled flag", () => {
    expect(isTraceRecheckReady({ ...base, enabled: false, bundlePath: "/b" })).toBe(true);
  });

  it("requires the record service address", () => {
    expect(isTraceRecheckReady({ ...base, infravsUrl: " ", bundlePath: "/b" })).toBe(false);
  });

  it("requires the selected source to be configured", () => {
    expect(isTraceRecheckReady({ ...base, referenceMode: "bundle" })).toBe(false);
    expect(isTraceRecheckReady({ ...base, referenceMode: "bundle", bundlePath: "/b" })).toBe(true);
    expect(isTraceRecheckReady({ ...base, referenceMode: "rvs" })).toBe(false);
    expect(isTraceRecheckReady({ ...base, referenceMode: "rvs", rvsUrl: "https://rvs" })).toBe(
      true,
    );
  });
});
