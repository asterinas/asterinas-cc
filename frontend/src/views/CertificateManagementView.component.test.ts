import { flushPromises, mount } from "@vue/test-utils";
import { beforeEach, describe, expect, it, vi } from "vitest";

import CertificateManagementView from "./CertificateManagementView.vue";

const storage = vi.hoisted(() => ({
  listCertificates: vi.fn(),
  migrateLegacyCertificates: vi.fn(),
  prepareCertificate: vi.fn(),
  saveCertificate: vi.fn(),
  getCertificateContent: vi.fn(),
}));
vi.mock("../certificates", () => storage);

const record = { id: "native-id", name: "<script>.crt", format: "PEM", importedAt: 1700000000000 };
const draft = { name: record.name, format: record.format, size: 24, contentBase64: "fixture" };

describe("证书管理", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    storage.listCertificates.mockResolvedValue([]);
    storage.migrateLegacyCertificates.mockResolvedValue(undefined);
    storage.prepareCertificate.mockResolvedValue(draft);
    storage.saveCertificate.mockResolvedValue(record);
  });

  it("只有一个导入入口，选择文件后取消不写入证书", async () => {
    const view = mount(CertificateManagementView, { attachTo: document.body });
    await flushPromises();
    expect(view.findAll("button").map((button) => button.text())).toEqual(["导入证书"]);
    expect(view.text()).toContain("暂无证书");
    await view.get("[data-test=import-certificate]").trigger("click");
    const picker = view.get("input[type=file]");
    expect(picker.attributes("accept")).toBeUndefined();
    Object.defineProperty(picker.element, "files", { value: [new File(["test"], record.name)] });
    await picker.trigger("change");
    await flushPromises();
    expect(view.text()).toContain(record.name);
    await view.get("[data-test=cancel-import]").trigger("click");
    expect(storage.saveCertificate).not.toHaveBeenCalled();
    expect(view.text()).toContain("暂无证书");
    view.unmount();
  });

  it("保存失败保留弹框，显式重试成功后才增加记录", async () => {
    storage.saveCertificate.mockRejectedValueOnce(new Error("本地存储已满"));
    const view = mount(CertificateManagementView, { attachTo: document.body });
    await flushPromises();
    await view.get("[data-test=import-certificate]").trigger("click");
    const picker = view.get("input[type=file]");
    Object.defineProperty(picker.element, "files", { value: [new File(["test"], record.name)] });
    await picker.trigger("change");
    await flushPromises();
    await view.get("[data-test=save-certificate]").trigger("submit");
    await flushPromises();
    expect(view.text()).toContain("本地存储已满");
    expect(view.find("tbody tr").exists()).toBe(false);
    await view.get("[data-test=save-certificate]").trigger("submit");
    await flushPromises();
    expect(view.get("tbody tr").text()).toContain("已导入");
    expect(view.get<HTMLButtonElement>("[data-test=import-certificate]").element.disabled).toBe(true);
    expect(view.find("dialog").exists()).toBe(false);
    view.unmount();
  });

  it("旧证书迁移完成前保持禁用，迁入已有证书后仍不可导入", async () => {
    let finishMigration!: () => void;
    storage.migrateLegacyCertificates.mockReturnValue(new Promise<void>(resolve => {
      finishMigration = resolve;
    }));
    storage.listCertificates.mockResolvedValueOnce([]).mockResolvedValueOnce([record]);
    const view = mount(CertificateManagementView, { attachTo: document.body });
    await flushPromises();
    const upload = view.get<HTMLButtonElement>("[data-test=import-certificate]");
    expect(upload.element.disabled).toBe(true);
    finishMigration();
    await flushPromises();
    expect(upload.element.disabled).toBe(true);
    expect(view.get("tbody tr").text()).toContain(record.name);
    view.unmount();
  });

  it("重新加载记录，详情使用可复制的只读文本框并标明二进制编码", async () => {
    storage.listCertificates.mockResolvedValue([record]);
    storage.getCertificateContent.mockResolvedValue({ encoding: "base64", text: "<script>fixture</script>" });
    const view = mount(CertificateManagementView, { attachTo: document.body });
    await flushPromises();
    const upload = view.get<HTMLButtonElement>("[data-test=import-certificate]");
    expect(upload.element.disabled).toBe(true);
    await upload.trigger("click");
    expect(view.find("dialog").exists()).toBe(false);
    await view.get("[data-test=certificate-detail]").trigger("click");
    await flushPromises();
    const text = view.get("textarea");
    expect(text.element.readOnly).toBe(true);
    expect(text.element.value).toBe("<script>fixture</script>");
    expect(view.text()).toContain("Base64");
    expect(view.find("script").exists()).toBe(false);
    await view.get("dialog").trigger("cancel");
    expect(view.find("dialog").exists()).toBe(false);
    expect(view.get("tbody tr").text()).toContain(record.name);
    view.unmount();
  });
});
