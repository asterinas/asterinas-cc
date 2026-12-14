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
    port: parsed.port === "" ? null : Number(parsed.port),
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
  // instead of duplicated.
  const base = `${parsed.protocol}//${parsed.hostname}`;
  return port === null ? base : `${base}:${port}`;
}
