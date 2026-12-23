import { flushPromises, mount } from "@vue/test-utils";
import { beforeEach, describe, expect, it, vi } from "vitest";

import CertificateManagementView from "./CertificateManagementView.vue";

const storage = vi.hoisted(() => ({
  listCertificates: vi.fn(),
  prepareCertificate: vi.fn(),
  saveCertificate: vi.fn(),
  removeCertificate: vi.fn(),
  getCertificateContent: vi.fn(),
}));
vi.mock("../certificates", () => storage);

const record = { id: "native-id", name: "<script>.pem", format: "PEM", importedAt: 1700000000000 };
const draft = { name: record.name, format: record.format, size: 24, contentBase64: "fixture" };

describe("证书管理", () => {
  beforeEach(() => {
    vi.resetAllMocks();
    storage.listCertificates.mockResolvedValue([]);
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
    expect(picker.attributes("accept")).toBe(".pem");
    Object.defineProperty(picker.element, "files", { value: [new File(["test"], record.name)] });
    await picker.trigger("change");
    await flushPromises();
    expect(view.text()).toContain(record.name);
    await view.get("[data-test=cancel-import]").trigger("click");
    expect(storage.saveCertificate).not.toHaveBeenCalled();
    expect(view.text()).toContain("暂无证书");
    view.unmount();
  });

  it("运行时导入成功提示手动重启，保存失败可重试", async () => {
    storage.saveCertificate.mockRejectedValueOnce(new Error("本地存储已满"));
    const view = mount(CertificateManagementView, {
      attachTo: document.body,
      props: { tngRunning: true },
    });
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
    expect(view.get<HTMLButtonElement>("[data-test=import-certificate]").element.disabled).toBe(
      true,
    );
    expect(view.find("dialog").exists()).toBe(false);
    expect(view.get(".notice[role=status]").text()).toBe("证书已导入。请手动重启 TNG 使变更生效。");
    view.unmount();
  });

  it("重新加载记录，详情使用可复制的只读文本框并标明二进制编码", async () => {
    storage.listCertificates.mockResolvedValue([record]);
    storage.getCertificateContent.mockResolvedValue({
      encoding: "base64",
      text: "<script>fixture</script>",
    });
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

  it("把拖入的文件交给同一个导入流程，确认前不保存", async () => {
    const view = mount(CertificateManagementView, { attachTo: document.body });
    await flushPromises();
    await view.get("[data-test=import-certificate]").trigger("click");
    const file = new File(["certificate"], "example.pem");
    await view.get(".file-picker").trigger("drop", { dataTransfer: { files: [file] } });
    await flushPromises();
    expect(storage.prepareCertificate).toHaveBeenCalledWith(file);
    expect(storage.saveCertificate).not.toHaveBeenCalled();
    await view.get("[data-test=save-certificate]").trigger("submit");
    await flushPromises();
    expect(storage.saveCertificate).toHaveBeenCalledWith(draft);
    view.unmount();
  });

  it("非 PEM 文件被拒绝且不进入导入流程", async () => {
    const view = mount(CertificateManagementView, { attachTo: document.body });
    await flushPromises();
    await view.get("[data-test=import-certificate]").trigger("click");
    const file = new File(["certificate"], "example.cer");
    await view.get(".file-picker").trigger("drop", { dataTransfer: { files: [file] } });
    await flushPromises();

    expect(view.text()).toContain("仅支持 .pem");
    expect(storage.prepareCertificate).not.toHaveBeenCalled();
    expect(view.get("[data-test=save-certificate] .primary").attributes("disabled")).toBeDefined();
    view.unmount();
  });

  it("确认移除后恢复导入，移除失败时保留记录", async () => {
    storage.listCertificates.mockResolvedValue([record]);
    storage.removeCertificate
      .mockRejectedValueOnce(new Error("本地文件移除失败"))
      .mockResolvedValue(undefined);
    const view = mount(CertificateManagementView, { attachTo: document.body });
    await flushPromises();
    await view.get("[data-test=remove-certificate]").trigger("click");
    expect(storage.removeCertificate).not.toHaveBeenCalled();
    expect(view.get("[data-test=confirm-remove-certificate]").text()).toContain("移除后可重新导入");
    await view.get("[data-test=confirm-remove-certificate]").trigger("submit");
    await flushPromises();
    expect(view.text()).toContain("本地文件移除失败");
    expect(view.get("tbody tr").text()).toContain(record.name);
    await view.get("[data-test=confirm-remove-certificate]").trigger("submit");
    await flushPromises();
    expect(storage.removeCertificate).toHaveBeenCalledWith(record.id);
    expect(view.get(".notice[role=status]").text()).toBe(
      "证书已移除。变更将在下次启动 TNG 时生效。",
    );
    expect(view.find("tbody tr").exists()).toBe(false);
    expect(view.get<HTMLButtonElement>("[data-test=import-certificate]").element.disabled).toBe(
      false,
    );
    view.unmount();
  });

  it("证书损坏时显示原因并允许重新导入", async () => {
    storage.listCertificates.mockRejectedValueOnce(
      Object.assign(new Error("证书文件缺失，请重新导入。"), { code: "damaged" }),
    );
    const view = mount(CertificateManagementView, { attachTo: document.body });
    await flushPromises();
    expect(view.text()).toContain("证书文件缺失");
    const upload = view.get<HTMLButtonElement>("[data-test=import-certificate]");
    expect(upload.element.disabled).toBe(false);
    await upload.trigger("click");
    await view
      .get(".file-picker")
      .trigger("drop", { dataTransfer: { files: [new File(["cert"], "cert.pem")] } });
    await flushPromises();
    await view.get("[data-test=save-certificate]").trigger("submit");
    await flushPromises();
    expect(view.text()).not.toContain("证书文件缺失");
    expect(view.get("tbody tr").text()).toContain("已导入");
    view.unmount();
  });
});
