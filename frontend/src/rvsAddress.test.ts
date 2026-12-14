import { describe, expect, it } from "vitest";
import { DEFAULT_RVS_URL } from "./formspec";
import { joinRvsUrl, splitRvsUrl } from "./rvsAddress";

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

  it("returns an opaque value verbatim", () => {
    expect(joinRvsUrl("rvs.example.com:8443", 8443)).toBe("rvs.example.com:8443");
  });

  it("returns an empty string for an empty host", () => {
    expect(joinRvsUrl("   ", 8443)).toBe("");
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
