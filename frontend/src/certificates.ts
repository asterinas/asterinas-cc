import { invoke } from "@tauri-apps/api/core";

const MAX_BYTES = 1024 * 1024;
const LEGACY_DB = "tngui-certificates";
const LEGACY_STORE = "certificates";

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

interface LegacyCertificate {
  name: string;
  bytes: ArrayBuffer;
  importedAt: number;
}

class CertificateCommandError extends Error {
  constructor(message: string, readonly code?: string) {
    super(message);
  }
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (cause) {
    if (cause && typeof cause === "object" && "message" in cause && typeof cause.message === "string") {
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

function openLegacyDatabase(): Promise<IDBDatabase | undefined> {
  if (typeof indexedDB === "undefined") return Promise.resolve(undefined);
  return new Promise((resolve, reject) => {
    const request = indexedDB.open(LEGACY_DB);
    let blocked = false;
    request.onblocked = () => {
      blocked = true;
      reject(new Error("旧证书存储暂时被占用。"));
    };
    request.onupgradeneeded = () => {
      // A new origin has no legacy database. Avoid creating an empty one.
      request.transaction?.abort();
      resolve(undefined);
    };
    request.onsuccess = () => {
      if (blocked) request.result.close();
      else resolve(request.result);
    };
    request.onerror = () => reject(request.error);
  });
}

function legacyResult<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

async function migrate(): Promise<void> {
  const database = await openLegacyDatabase();
  if (database) {
    try {
      if (database.objectStoreNames.contains(LEGACY_STORE)) {
        const keys = await legacyResult(database.transaction(LEGACY_STORE).objectStore(LEGACY_STORE).getAllKeys());
        for (const key of keys) {
          const record: LegacyCertificate | undefined = await legacyResult(
            database.transaction(LEGACY_STORE).objectStore(LEGACY_STORE).get(key),
          );
          if (!record) continue;
          try {
            await call<CertificateSummary>("save_certificate", {
              name: record.name,
              contentBase64: toBase64(record.bytes),
              importedAt: record.importedAt,
            });
          } catch (error) {
            if (!(error instanceof CertificateCommandError) || error.code !== "duplicate") throw error;
          }
        }
      }
    } finally {
      database.close();
    }
  }
}

let migration: Promise<void> | undefined;
export function migrateLegacyCertificates(): Promise<void> {
  migration ??= migrate().catch((error) => {
    migration = undefined;
    throw error;
  });
  return migration;
}
