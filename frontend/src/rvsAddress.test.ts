import { describe, expect, it } from "vitest";
import { DEFAULT_RVS_URL } from "./formspec";
import { joinRvsUrl, splitRvsUrl, validateServiceUrl } from "./rvsAddress";

describe("splitRvsUrl", () => {
  it("splits the default address into host only", () => {
    expect(splitRvsUrl(DEFAULT_RVS_URL)).toEqual({
      host: "https://rvs.cloud.misuan.com",
      port: null,
      hasPath: false,
    });
  });

  it("keeps an explicit port out of the host", () => {
    expect(splitRvsUrl("https://private-rvs.example.com:8443")).toEqual({
      host: "https://private-rvs.example.com",
      port: 8443,
      hasPath: false,
    });
  });

  it("keeps an explicit default port", () => {
    expect(splitRvsUrl("https://rvs.example.com:443")).toEqual({
      host: "https://rvs.example.com",
      port: 443,
      hasPath: false,
    });
    expect(splitRvsUrl("http://rvs.example.com:80")).toEqual({
      host: "http://rvs.example.com",
      port: 80,
      hasPath: false,
    });
  });

  it("keeps the http scheme", () => {
    expect(splitRvsUrl("http://rvs.test")).toEqual({
      host: "http://rvs.test",
      port: null,
      hasPath: false,
    });
  });

  it("falls back to the whole value when a path prefix is present", () => {
    expect(splitRvsUrl("https://rvs.example.com/prefix")).toEqual({
      host: "https://rvs.example.com/prefix",
      port: null,
      hasPath: true,
    });
  });

  it("flags query and hash as unsupported too", () => {
    expect(splitRvsUrl("https://rvs.example.com?tenant=1").hasPath).toBe(true);
    expect(splitRvsUrl("https://rvs.example.com#frag").hasPath).toBe(true);
  });

  it("returns an empty host for an empty value", () => {
    expect(splitRvsUrl("   ")).toEqual({ host: "", port: null, hasPath: false });
  });

  it("keeps a scheme-less value verbatim and flags it as unsupported", () => {
    expect(splitRvsUrl("rvs.example.com:8443")).toEqual({
      host: "rvs.example.com:8443",
      port: null,
      hasPath: true,
    });
  });
});

describe("joinRvsUrl", () => {
  it("omits the port when it is empty", () => {
    expect(joinRvsUrl("https://rvs.example.com", null)).toBe("https://rvs.example.com");
  });

  it("appends an explicit port", () => {
    expect(joinRvsUrl("https://rvs.example.com", 8443)).toBe("https://rvs.example.com:8443");
  });

  it("replaces an embedded port instead of duplicating it", () => {
    expect(joinRvsUrl("https://rvs.example.com:9443", 8443)).toBe("https://rvs.example.com:8443");
  });

  it("drops the trailing slash so the value stays canonical", () => {
    expect(joinRvsUrl("https://rvs.example.com/", null)).toBe("https://rvs.example.com");
    expect(joinRvsUrl("https://rvs.example.com///", 8443)).toBe("https://rvs.example.com:8443");
  });

  it("returns a path-bearing host verbatim without a port", () => {
    expect(joinRvsUrl("https://rvs.example.com/prefix", 8443)).toBe(
      "https://rvs.example.com/prefix",
    );
  });

  it("keeps a port embedded in the host when the port control is empty", () => {
    expect(joinRvsUrl("https://127.0.0.1:19443", null)).toBe("https://127.0.0.1:19443");
  });

  it("returns an opaque value verbatim", () => {
    expect(joinRvsUrl("rvs.example.com:8443", 8443)).toBe("rvs.example.com:8443");
  });

  it("returns an empty string for an empty host", () => {
    expect(joinRvsUrl("   ", 8443)).toBe("");
  });
});

describe("validateServiceUrl", () => {
  it("accepts valid absolute URLs regardless of scheme or host semantics", () => {
    for (const url of [
      DEFAULT_RVS_URL,
      "https://private-rvs.example.com:8443",
      "http://capi.tsk.com:30524",
      "https://127.0.0.1:19443",
      "http://localhost:8080",
      "https://rvs.example.com/prefix",
      "http://[::1]:8443",
      "https://example.com.",
    ]) {
      expect(validateServiceUrl(url), url).toBe(true);
    }
  });

  it("treats empty or blank values as unconfigured and valid", () => {
    expect(validateServiceUrl("")).toBe(true);
    expect(validateServiceUrl("   ")).toBe(true);
  });

  it("rejects malformed addresses, missing schemes and hostless URLs", () => {
    for (const url of [
      "ht tp://bad host!!",
      "capi.tsk.com",
      "https://",
      "://missing",
      "http://",
      "https://rvs.example.com:99999",
      "https://rvs.example.com:0",
      "ftp://rvs.example.com",
    ]) {
      expect(validateServiceUrl(url), url).toBe(false);
    }
  });

  it("rejects whitespace and control characters", () => {
    expect(validateServiceUrl(" https://rvs.example.com")).toBe(false);
    expect(validateServiceUrl("https://rvs.example.com ")).toBe(false);
    expect(validateServiceUrl("https://rvs.example.com\n")).toBe(false);
    expect(validateServiceUrl("https://rvs.example.com\u0000")).toBe(false);
  });

  it("rejects userinfo addresses instead of silently rewriting the host", () => {
    expect(validateServiceUrl("https://capi.tsk.com@evil.com")).toBe(false);
    expect(validateServiceUrl("https://user:pass@rvs.example.com")).toBe(false);
  });

  it("rejects hosts with invalid characters", () => {
    expect(validateServiceUrl("https://bad_host.example.com")).toBe(false);
    expect(validateServiceUrl("https://-bad.example.com")).toBe(false);
    expect(validateServiceUrl("https://example..com")).toBe(false);
    expect(validateServiceUrl("https://.")).toBe(false);
  });
});

describe("rvs address round trip", () => {
  it("survives split then join", () => {
    for (const url of [
      DEFAULT_RVS_URL,
      "https://private-rvs.example.com:8443",
      "http://rvs.test",
    ]) {
      const { host, port } = splitRvsUrl(url);
      expect(joinRvsUrl(host, port), url).toBe(url);
    }
  });
});
