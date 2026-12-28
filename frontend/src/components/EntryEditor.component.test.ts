import { beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { nextTick, reactive } from "vue";
import {
  Button,
  Form,
  Input,
  InputGroup,
  InputNumber,
  Select,
  Space,
  Switch,
} from "ant-design-vue";
import EntryEditor from "./EntryEditor.vue";
import { DEFAULT_HTTP_PROXY_DOMAIN, defaultModel } from "../formspec";

const pickAndImportEntryCa = vi.hoisted(() => vi.fn());
const removeEntryCa = vi.hoisted(() => vi.fn());
vi.mock("../tauri", () => ({ pickAndImportEntryCa, removeEntryCa }));

const globalComponents = {
  components: {
    "a-button": Button,
    "a-form": Form,
    "a-form-item": Form.Item,
    "a-input": Input,
    "a-input-group": InputGroup,
    "a-input-number": InputNumber,
    "a-select": Select,
    "a-space": Space,
    "a-switch": Switch,
  },
};

function mountEditor(props: Record<string, unknown> = {}) {
  const entry = reactive(defaultModel().ingress);
  const wrapper = mount(EntryEditor, {
    props: { entry, ...props },
    global: globalComponents,
  });
  return { wrapper, entry };
}

beforeEach(() => {
  vi.clearAllMocks();
  removeEntryCa.mockResolvedValue(undefined);
});

describe("EntryEditor", () => {
  it("默认渲染中文域名代理选项与常用默认值", () => {
    const { wrapper } = mountEditor();
    const select = wrapper.getComponent(Select);

    expect(select.props("options")).toEqual([
      { value: "mapping", label: "端点映射" },
      { value: "http_proxy", label: "域名代理" },
    ]);
    expect(select.props("value")).toBe("http_proxy");
    expect(
      (wrapper.find('input[placeholder^="如 https://"]').element as HTMLInputElement).value,
    ).toBe(DEFAULT_HTTP_PROXY_DOMAIN);
    expect(
      (wrapper.find('input[placeholder="端口（可留空）"]').element as HTMLInputElement).value,
    ).toBe("443");
    expect(wrapper.text()).not.toContain("mapping");
    expect(wrapper.text()).not.toContain("http_proxy");
  });

  it("不渲染卡片外壳，也不渲染 verify 输入框或删除动作", () => {
    const { wrapper } = mountEditor();

    // 卡片边界与标题由宿主提供，避免出现三层嵌套卡片。
    expect(wrapper.find(".ant-card").exists()).toBe(false);
    expect(wrapper.find(".ant-card-extra").exists()).toBe(false);
    expect(wrapper.text()).not.toContain("入口配置");
    expect(wrapper.text()).not.toContain("删除");
    expect(wrapper.text()).not.toContain("verify.model");
    expect(wrapper.text()).not.toContain("verify.as_provider");
  });

  it("内容区不出现独立远程证明行", () => {
    const { wrapper } = mountEditor();
    expect(wrapper.findAll(".ant-form-item").map((item) => item.text())).not.toContain("远程证明");
  });

  it("本机端口行顶部对齐，端口错误不改变行结构", async () => {
    const { wrapper, entry } = mountEditor();
    const row = wrapper.get(".entry-port-row");
    expect(row.attributes("style")).toContain("align-items: flex-start");

    entry.outward.port = null;
    await nextTick();

    expect(row.find(".port-input-error").text()).toBe("端口必填");
    expect(row.element.children).toHaveLength(3);
  });

  it("切换远端类型即时重置为对应默认字段且无确认弹窗", async () => {
    const { wrapper, entry } = mountEditor();
    const select = wrapper.getComponent(Select);

    select.vm.$emit("update:value", "mapping");
    await nextTick();

    expect(entry.mode).toBe("mapping");
    expect((entry.fields.rules as Array<{ out: { host: string; port: number } }>)[0].out).toEqual({
      host: "",
      port: 80,
    });
    expect(wrapper.find('input[placeholder="远端 IP（按 TNG 约束须为 IP）"]').exists()).toBe(true);
  });

  it("锁定时本机绑定、远端类型和远端字段不可交互", () => {
    const { wrapper } = mountEditor({ disabled: true });
    const outwardBinding = wrapper.find('[aria-label="反代对外绑定"]');
    const select = wrapper.getComponent(Select);
    const domain = wrapper.find('input[placeholder^="如 https://"]');
    const port = wrapper.find('input[placeholder="端口（必填）"]');

    expect(outwardBinding.classes()).toContain("ant-switch-disabled");
    expect(select.props("disabled")).toBe(true);
    expect((domain.element as HTMLInputElement).disabled).toBe(true);
    expect((port.element as HTMLInputElement).disabled).toBe(true);
  });

  it("解锁后控件恢复可交互", () => {
    const { wrapper } = mountEditor({ disabled: false });
    const outwardBinding = wrapper.find('[aria-label="反代对外绑定"]');
    const domain = wrapper.find('input[placeholder^="如 https://"]');

    expect(outwardBinding.classes()).not.toContain("ant-switch-disabled");
    expect((domain.element as HTMLInputElement).disabled).toBe(false);
  });

  it("为当前 HTTPS 入口选择、显示并清除自定义 CA", async () => {
    pickAndImportEntryCa.mockResolvedValueOnce({ id: "a".repeat(64), name: "entry.crt" });
    const { wrapper, entry } = mountEditor();
    const choose = wrapper
      .findAllComponents(Button)
      .find((button) => button.text() === "选择证书")!;

    await choose.trigger("click");
    await flushPromises();

    expect(entry.entryCa).toEqual({
      id: "a".repeat(64),
      name: "entry.crt",
      origin: "https://inference.cloud.misuan.com:443",
    });
    expect(wrapper.text()).toContain("entry.crt");
    const clear = wrapper.findAllComponents(Button).find((button) => button.text() === "清除配置")!;
    await clear.trigger("click");
    await flushPromises();
    expect(entry.entryCa).toBeUndefined();
    expect(removeEntryCa).toHaveBeenCalledWith("a".repeat(64));
    expect(wrapper.text()).toContain("默认信任库");
  });

  it("端口留空的 HTTPS 域名代理仍显示并可选 CA", async () => {
    pickAndImportEntryCa.mockResolvedValueOnce({ id: "f".repeat(64), name: "empty-port.crt" });
    const entry = defaultModel().ingress;
    entry.fields = {
      ...entry.fields,
      dst_filters: { domain: "https://inference.cloud.misuan.com", port: null },
    };
    const wrapper = mount(EntryEditor, {
      props: { entry },
      global: globalComponents,
    });
    const choose = wrapper
      .findAllComponents(Button)
      .find((button) => button.text() === "选择证书")!;
    expect(choose.attributes("disabled")).toBeUndefined();

    await choose.trigger("click");
    await flushPromises();

    expect(entry.entryCa).toEqual({
      id: "f".repeat(64),
      name: "empty-port.crt",
      origin: "https://inference.cloud.misuan.com:443",
    });
  });

  it("非 HTTPS 域名代理显示 CA 行但禁用并说明原因", async () => {
    const entry = defaultModel().ingress;
    entry.fields = {
      ...entry.fields,
      dst_filters: { domain: "http://inference.cloud.misuan.com", port: 443 },
    };
    const wrapper = mount(EntryEditor, {
      props: { entry },
      global: globalComponents,
    });

    expect(wrapper.find('[data-test="entry-ca-disabled-reason"]').text()).toContain("HTTP");
    const choose = wrapper
      .findAllComponents(Button)
      .find((button) => button.text() === "选择证书")!;
    expect(choose.attributes("disabled")).toBeDefined();
  });

  it("端点映射模式不显示 CA 行", () => {
    const entry = defaultModel().ingress;
    entry.mode = "mapping";
    entry.fields = { rules: [] };
    const wrapper = mount(EntryEditor, {
      props: { entry },
      global: globalComponents,
    });

    expect(wrapper.text()).not.toContain("自定义入口 CA");
  });

  it("入口变化时提示原证书已不适用", async () => {
    const { wrapper, entry } = mountEditor();
    const ca = {
      id: "d".repeat(64),
      name: "old.crt",
      origin: "https://inference.cloud.misuan.com:443",
    };
    await wrapper.setProps({ entry: { ...entry, entryCa: ca } });
    await nextTick();

    const changed = {
      ...entry,
      entryCa: ca,
      fields: {
        ...entry.fields,
        dst_filters: { domain: "https://inference.cloud.misuan.com", port: 30733 },
      },
    };
    await wrapper.setProps({ entry: changed });
    await nextTick();

    expect(wrapper.find('[data-test="entry-ca-mismatch"]').text()).toContain("重新选择");
    expect(wrapper.find('[data-test="entry-ca-mismatch"]').text()).toContain("old.crt");
  });

  it("入口 origin 中间变化不立即清除引用与受管文件，恢复后仍可继续使用", async () => {
    const { wrapper, entry } = mountEditor();
    const ca = {
      id: "c".repeat(64),
      name: "entry.crt",
      origin: "https://inference.cloud.misuan.com:443",
    };
    const withCa = { ...entry, entryCa: ca };
    await wrapper.setProps({ entry: withCa });
    await nextTick();
    expect(wrapper.text()).toContain("entry.crt");
    expect(removeEntryCa).not.toHaveBeenCalled();

    const changed = {
      ...withCa,
      fields: {
        ...withCa.fields,
        dst_filters: { domain: "https://inference.cloud.misuan.com", port: 30733 },
      },
    };
    await wrapper.setProps({ entry: changed });
    await flushPromises();

    expect(changed.entryCa).toEqual(ca);
    expect(removeEntryCa).not.toHaveBeenCalled();
    expect(wrapper.text()).toContain("默认信任库");

    await wrapper.setProps({ entry: withCa });
    await nextTick();
    expect(wrapper.text()).toContain("entry.crt");
    expect(removeEntryCa).not.toHaveBeenCalled();
  });

  it("清除配置时删除受管文件失败不阻塞引用清除", async () => {
    const errorSpy = vi.spyOn(console, "error").mockImplementation(() => {});
    removeEntryCa.mockRejectedValueOnce(new Error("disk"));
    const { wrapper, entry } = mountEditor();
    const ca = {
      id: "e".repeat(64),
      name: "entry.crt",
      origin: "https://inference.cloud.misuan.com:443",
    };
    const withCa = { ...entry, entryCa: ca };
    await wrapper.setProps({ entry: withCa });
    await nextTick();
    const clear = wrapper.findAllComponents(Button).find((button) => button.text() === "清除配置")!;
    await clear.trigger("click");
    await flushPromises();

    expect(withCa.entryCa).toBeUndefined();
    expect(removeEntryCa).toHaveBeenCalledWith(ca.id);
    expect(errorSpy).toHaveBeenCalled();
    errorSpy.mockRestore();
  });

  it("选择证书期间入口变化时不绑定到新入口", async () => {
    let finish!: (value: { id: string; name: string }) => void;
    pickAndImportEntryCa.mockReturnValueOnce(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    const { wrapper, entry } = mountEditor();
    const choose = wrapper
      .findAllComponents(Button)
      .find((button) => button.text() === "选择证书")!;

    await choose.trigger("click");
    await wrapper.setProps({
      entry: {
        ...entry,
        fields: {
          ...entry.fields,
          dst_filters: { domain: "https://inference.cloud.misuan.com", port: 30733 },
        },
      },
    });
    finish({ id: "b".repeat(64), name: "stale.crt" });
    await flushPromises();

    expect(entry.entryCa).toBeUndefined();
  });
});
