// RVS address split/join helpers.
// The settings UI edits host and port as two separate controls, while the
// configuration model keeps a single address string consumed by the settings
// cache, the launch argument and the remote attestation report page.
// Path prefixes are not supported: such values are kept verbatim so the user
// never loses what they typed.

export interface RvsAddressParts {
  /** Scheme + hostname, or the original value when it cannot be represented. */
  host: string;
  /** Explicit port, or null when the address relies on the scheme default. */
  port: number | null;
  /** True when the value cannot be represented as host + port: it carries a
   * path, query or hash, or it is not an absolute URL at all. Such values are
   * kept verbatim and never gain a port. */
  hasPath: boolean;
}

function isValidHostname(hostname: string): boolean {
  if (hostname === "") return false;
  if (hostname.startsWith("[") && hostname.endsWith("]")) {
    return /^\[[0-9a-fA-F:.]+\]$/.test(hostname);
  }
  const normalized = hostname.endsWith(".") ? hostname.slice(0, -1) : hostname;
  if (normalized === "") return false;
  if (normalized.length > 253) return false;
  return normalized
    .split(".")
    .every(
      (label) =>
        label.length > 0 &&
        label.length <= 63 &&
        /^[A-Za-z0-9](?:[A-Za-z0-9-]*[A-Za-z0-9])?$/.test(label),
    );
}

/**
 * Validate a service address by format only: an absolute URL with a valid
 * hostname and optional TCP port. Empty or blank values mean "not configured"
 * and are valid. Scheme semantics and loopback/private hosts are not checked.
 */
export function validateServiceUrl(url: string): boolean {
  if (url.trim() === "") return true;
  if (/\s/.test(url)) return false;
  for (const char of url) {
    const code = char.charCodeAt(0);
    if (code <= 0x1f || code === 0x7f) return false;
  }

  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return false;
  }

  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return false;
  if (parsed.username !== "" || parsed.password !== "") return false;
  if (!isValidHostname(parsed.hostname)) return false;

  if (parsed.port !== "") {
    const port = Number(parsed.port);
    if (!Number.isInteger(port) || port < 1 || port > 65535) return false;
  }
  return true;
}

function explicitPortFromAuthority(value: string): number | null {
  const scheme = /^[a-zA-Z][a-zA-Z0-9+.-]*:\/\//.exec(value);
  if (!scheme) return null;
  const rest = value.slice(scheme[0].length);
  const end = rest.search(/[/?#]/);
  const authority = end === -1 ? rest : rest.slice(0, end);
  if (authority === "") return null;

  let portText: string | undefined;
  if (authority.startsWith("[")) {
    const close = authority.indexOf("]");
    if (close === -1) return null;
    const after = authority.slice(close + 1);
    if (after.startsWith(":")) portText = after.slice(1);
  } else {
    const colon = authority.lastIndexOf(":");
    if (colon !== -1) portText = authority.slice(colon + 1);
  }
  if (!portText || !/^\d+$/.test(portText)) return null;
  const port = Number(portText);
  return port >= 1 && port <= 65535 ? port : null;
}

/** Split a stored address into the host and port shown in the two controls. */
export function splitRvsUrl(url: string): RvsAddressParts {
  const trimmed = url.trim();
  if (trimmed === "") return { host: "", port: null, hasPath: false };

  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    // Not an absolute URL: keep it verbatim so nothing is silently dropped.
    return { host: trimmed, port: null, hasPath: false };
  }

  const hasPath =
    (parsed.pathname !== "" && parsed.pathname !== "/") ||
    parsed.search !== "" ||
    parsed.hash !== "";
  if (hasPath) return { host: trimmed, port: null, hasPath: true };

  return {
    host: `${parsed.protocol}//${parsed.hostname}`,
    port: parsed.port === "" ? explicitPortFromAuthority(trimmed) : Number(parsed.port),
    hasPath: false,
  };
}

/** Assemble the address stored in the model from the two controls. */
export function joinRvsUrl(host: string, port: number | null): string {
  const trimmed = host.trim().replace(/\/+$/, "");
  if (trimmed === "") return "";

  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    // Without a scheme the address is opaque: keep it exactly as typed.
    return trimmed;
  }

  const hasPath =
    (parsed.pathname !== "" && parsed.pathname !== "/") ||
    parsed.search !== "" ||
    parsed.hash !== "";
  if (hasPath) return trimmed;

  // Rebuild from protocol + hostname so an already embedded port is replaced
  // instead of duplicated; an empty port control keeps an embedded port.
  const base = `${parsed.protocol}//${parsed.hostname}`;
  const embeddedPort = parsed.port === "" ? null : Number(parsed.port);
  const resolvedPort = port ?? embeddedPort;
  return resolvedPort === null ? base : `${base}:${resolvedPort}`;
}
