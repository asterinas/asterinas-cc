import { invoke } from "@tauri-apps/api/core";

const MAX_BYTES = 1024 * 1024;

interface CertificateFile {
  name: string;
  contentBase64: string;
}

export interface CertificateDraft extends CertificateFile {
  format: string;
  size: number;
}

export interface CertificateSummary {
  id: string;
  name: string;
  format: string;
  importedAt: number;
}

interface CertificatePreview {
  encoding: "text" | "pem" | "base64";
  text: string;
}

class CertificateCommandError extends Error {
  constructor(
    message: string,
    readonly code?: string,
  ) {
    super(message);
  }
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (cause) {
    if (
      cause &&
      typeof cause === "object" &&
      "message" in cause &&
      typeof cause.message === "string"
    ) {
      const code = "code" in cause && typeof cause.code === "string" ? cause.code : undefined;
      throw new CertificateCommandError(cause.message, code);
    }
    throw new CertificateCommandError(typeof cause === "string" ? cause : "本地证书操作失败。");
  }
}

function toBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer);
  let binary = "";
  for (let start = 0; start < bytes.length; start += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(start, start + 0x8000));
  }
  return btoa(binary);
}

export async function prepareCertificate(file: File): Promise<CertificateDraft> {
  if (file.size === 0) throw new Error("文件为空，请重新选择。");
  if (file.size > MAX_BYTES) throw new Error("单个文件不能超过 1 MiB，请重新选择。");

  const contentBase64 = toBase64(await file.arrayBuffer());
  const format = await call<string>("inspect_certificate_file", { name: file.name, contentBase64 });
  return { name: file.name, format, size: file.size, contentBase64 };
}

export function saveCertificate(file: CertificateFile): Promise<CertificateSummary> {
  return call("save_certificate", { name: file.name, contentBase64: file.contentBase64 });
}

export function listCertificates(): Promise<CertificateSummary[]> {
  return call("list_certificates");
}

export function getCertificateContent(id: string): Promise<CertificatePreview> {
  return call("get_certificate_content", { id });
}

export function removeCertificate(id: string): Promise<void> {
  return call("remove_certificate", { id });
}
