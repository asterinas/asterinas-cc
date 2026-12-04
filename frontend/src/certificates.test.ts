import { beforeEach, describe, expect, it, vi } from "vitest";

import {
  getCertificateContent,
  listCertificates,
  prepareCertificate,
  saveCertificate,
} from "./certificates";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

const file = new File([new Uint8Array([0, 255, 1])], "内容.data");
const contentBase64 = "AP8B";
const record = { id: "native-id", name: file.name, format: "DATA", importedAt: 1700000000000 };

describe("certificate storage bridge", () => {
  beforeEach(() => vi.resetAllMocks());

  it("rejects empty and oversized files before invoking Tauri", async () => {
    await expect(prepareCertificate(new File([], "empty.pem"))).rejects.toThrow("文件为空");
    await expect(prepareCertificate(new File([new Uint8Array(1048577)], "large"))).rejects.toThrow(
      "1 MiB",
    );
    expect(invoke).not.toHaveBeenCalled();
  });

  it("passes original bytes to Rust for format detection and only saves after confirmation", async () => {
    invoke.mockResolvedValueOnce("DATA").mockResolvedValueOnce(record);
    const draft = await prepareCertificate(file);
    expect(draft).toEqual({ name: file.name, format: "DATA", size: 3, contentBase64 });
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith("inspect_certificate_file", {
      name: file.name,
      contentBase64,
    });
    await expect(saveCertificate(draft)).resolves.toEqual(record);
    expect(invoke).toHaveBeenLastCalledWith("save_certificate", { name: file.name, contentBase64 });
  });

  it("loads the list and the selected entry's read-only preview from Rust", async () => {
    const preview = { encoding: "base64", text: contentBase64 };
    invoke.mockResolvedValueOnce([record]).mockResolvedValueOnce(preview);
    await expect(listCertificates()).resolves.toEqual([record]);
    await expect(getCertificateContent(record.id)).resolves.toEqual(preview);
    expect(invoke).toHaveBeenNthCalledWith(1, "list_certificates", undefined);
    expect(invoke).toHaveBeenNthCalledWith(2, "get_certificate_content", { id: record.id });
  });

  it("returns the native duplicate error as readable UI feedback", async () => {
    invoke.mockRejectedValue({ code: "duplicate", message: "该证书已导入。" });
    await expect(saveCertificate({ name: file.name, contentBase64 })).rejects.toThrow(
      "该证书已导入。",
    );
  });
});
