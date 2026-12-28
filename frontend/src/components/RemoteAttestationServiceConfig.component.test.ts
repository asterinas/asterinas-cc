import { describe, expect, it } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { Card, Form, Input, InputGroup } from "ant-design-vue";
import { DOMAIN_PLACEHOLDER } from "../formspec";
import RemoteAttestationServiceConfig from "./RemoteAttestationServiceConfig.vue";

const globalComponents = {
  components: {
    "a-card": Card,
    "a-form": Form,
    "a-form-item": Form.Item,
    "a-input": Input,
    "a-input-group": InputGroup,
    "a-input-password": Input.Password,
  },
};

const baseProps = { value: "https://rvs.cloud.misuan.com:9443", apiKey: "" };

function mountConfig(props: Record<string, unknown> = {}) {
  return mount(RemoteAttestationServiceConfig, {
    props: { ...baseProps, ...props },
    global: globalComponents,
  });
}

const hostInput = (wrapper: ReturnType<typeof mountConfig>) =>
  wrapper.get('input[data-test="rvs-host"]').element as HTMLInputElement;

const portInput = (wrapper: ReturnType<typeof mountConfig>) =>
  wrapper.get('input[placeholder="端口（可留空）"]').element as HTMLInputElement;

describe("RemoteAttestationServiceConfig", () => {
  it("不依赖远程证明开关，始终渲染标题与两个地址控件", () => {
    const wrapper = mountConfig({ value: "https://private-rvs.example.com:8443" });

    expect(wrapper.text()).toContain("参考值服务配置");
    // 说明这份配置同时被 TNG 与远程证明报告页使用。
    expect(wrapper.text()).toContain("远程证明报告页");
    expect(wrapper.text()).toContain("参考值服务地址");
    expect(wrapper.text()).not.toContain("RVS 地址");
    expect(wrapper.text()).not.toContain("RATS_TEE_VERIFIER_URL");
    expect(wrapper.text()).not.toContain("RVS_API_KEY");
    expect(wrapper.find('[data-test="rvs-host"]').exists()).toBe(true);
    expect(wrapper.find('input[placeholder="端口（可留空）"]').exists()).toBe(true);
  });

  it("把地址拆成域名与端口两个控件", () => {
    const wrapper = mountConfig({ value: "https://private-rvs.example.com:8443" });

    expect(hostInput(wrapper).value).toBe("https://private-rvs.example.com");
    expect(portInput(wrapper).value).toBe("8443");
  });

  it("默认地址的端口控件留空", () => {
    const wrapper = mountConfig({ value: "https://rvs.cloud.misuan.com" });

    expect(hostInput(wrapper).value).toBe("https://rvs.cloud.misuan.com");
    expect(hostInput(wrapper).placeholder).toBe(DOMAIN_PLACEHOLDER);
    expect(portInput(wrapper).value).toBe("");
  });

  it("填写端口后拼装出带端口的地址", async () => {
    const wrapper = mountConfig({ value: "https://rvs.example.com" });

    await wrapper.get('input[placeholder="端口（可留空）"]').setValue("8443");
    expect(wrapper.emitted("update:value")?.at(-1)).toEqual(["https://rvs.example.com:8443"]);
  });

  it("清空端口后回到 scheme 默认端口", async () => {
    const wrapper = mountConfig({ value: "https://rvs.example.com:8443" });

    await wrapper.get('input[placeholder="端口（可留空）"]').setValue("");
    expect(wrapper.emitted("update:value")?.at(-1)).toEqual(["https://rvs.example.com"]);
  });

  it("域名输入扣除首尾空白后再拼装，端口不受影响", async () => {
    const wrapper = mountConfig({ value: "https://rvs.example.com:8443" });

    await wrapper.get('[data-test="rvs-host"]').setValue("  https://rvs.example.com  ");
    expect(wrapper.emitted("update:value")?.at(-1)).toEqual(["https://rvs.example.com:8443"]);
  });

  it("域名清空后提交空地址", async () => {
    const wrapper = mountConfig({ value: "https://rvs.example.com" });

    await wrapper.get('[data-test="rvs-host"]').setValue("   ");
    expect(wrapper.emitted("update:value")?.at(-1)).toEqual([""]);
  });

  it("地址含路径前缀时保留原值并提示", () => {
    const wrapper = mountConfig({ value: "https://rvs.example.com/prefix" });

    expect(hostInput(wrapper).value).toBe("https://rvs.example.com/prefix");
    expect(portInput(wrapper).value).toBe("");
    expect(portInput(wrapper).disabled).toBe(true);
    expect(wrapper.find('[data-test="rvs-path-warning"]').exists()).toBe(true);
  });

  it("标准地址不显示路径提示", () => {
    const wrapper = mountConfig({ value: "https://rvs.example.com" });
    expect(wrapper.find('[data-test="rvs-path-warning"]').exists()).toBe(false);
  });

  it("锁定同时禁用域名与端口控件", () => {
    const wrapper = mountConfig({ disabled: true });

    expect(hostInput(wrapper).disabled).toBe(true);
    expect(portInput(wrapper).disabled).toBe(true);
  });

  it("RVS API Key 位于参考值服务地址下方且与推理 API Key 控件一致", () => {
    const wrapper = mountConfig({ apiKey: "adm-key" });

    // Position: the second form item, right below the reference value service address.
    const labels = wrapper.findAll(".ant-form-item-label label").map((item) => item.text());
    expect(labels).toEqual(["参考值服务地址", "RVS API Key"]);

    expect(wrapper.find('[data-test="rvs-api-key"]').exists()).toBe(true);
    const input = wrapper.get('input[type="password"]').element as HTMLInputElement;
    expect(input.type).toBe("password");
    expect(input.value).toBe("adm-key");
    expect(input.placeholder).toBe("请输入 RVS API Key");
    expect(input.getAttribute("autocapitalize")).toBe("off");
    expect(input.getAttribute("autocorrect")).toBe("off");
    expect(input.getAttribute("spellcheck")).toBe("false");
    // The leading credential icon matches the inference API Key control.
    expect(wrapper.find(".ant-input-password").find(".anticon").exists()).toBe(true);
  });

  it("格式非法的域名不 emit 并显示格式错误", async () => {
    const wrapper = mountConfig({ value: "https://rvs.example.com" });

    for (const invalid of ["ht tp://bad host!!", "capi.tsk.com", "https://"]) {
      await wrapper.get('[data-test="rvs-host"]').setValue(invalid);
      expect(wrapper.emitted("update:value")).toBeUndefined();
      expect(wrapper.find('[data-test="rvs-host-error"]').exists()).toBe(true);
    }

    await wrapper.get('[data-test="rvs-host"]').setValue("https://rvs.example.com");
    await flushPromises();
    expect(wrapper.find('[data-test="rvs-host-error"]').exists()).toBe(false);
    expect(wrapper.emitted("update:value")?.at(-1)).toEqual(["https://rvs.example.com"]);
  });

  it("非法输入时输入框标红，失焦后恢复已保存配置", async () => {
    const wrapper = mountConfig({ value: "https://rvs.example.com:8443" });
    const host = wrapper.get('[data-test="rvs-host"]');

    await host.setValue("capi.tsk.com");
    await flushPromises();
    expect(host.classes()).toContain("ant-input-status-error");
    expect(wrapper.find('[data-test="rvs-host-error"]').exists()).toBe(true);
    expect(wrapper.emitted("update:value")).toBeUndefined();

    await host.trigger("blur");
    await flushPromises();
    expect(hostInput(wrapper).value).toBe("https://rvs.example.com");
    expect(portInput(wrapper).value).toBe("8443");
    expect(hostInput(wrapper).classList.contains("ant-input-status-error")).toBe(false);
    expect(wrapper.find('[data-test="rvs-host-error"]').exists()).toBe(false);
  });

  it("地址错误与端口错误显示在字段覆盖层内且不改变表单结构", async () => {
    const wrapper = mountConfig({ value: "https://rvs.example.com:8443" });
    const host = wrapper.get('[data-test="rvs-host"]');

    await host.setValue("capi.tsk.com");
    await flushPromises();
    const hostError = wrapper.get('[data-test="rvs-host-error"]');
    expect(hostError.element.closest(".service-address-warnings")).not.toBeNull();
    expect(wrapper.findAll(".ant-form-item")).toHaveLength(2);

    await host.setValue("https://rvs.example.com");
    await flushPromises();
    expect(wrapper.find(".service-address-warnings").exists()).toBe(false);

    const port = wrapper.get('input[placeholder="端口（可留空）"]');
    await port.setValue("0");
    const portError = wrapper.get(".port-input-field .port-input-error");
    expect(portError.text()).toContain("端口范围");
    expect(wrapper.findAll(".ant-form-item")).toHaveLength(2);
  });

  it("userinfo 地址被拒绝且不改写主机", async () => {
    const wrapper = mountConfig({ value: "https://rvs.example.com:8443" });

    await wrapper.get('[data-test="rvs-host"]').setValue("https://capi.tsk.com@evil.com");

    expect(wrapper.emitted("update:value")).toBeUndefined();
    expect(wrapper.find('[data-test="rvs-host-error"]').exists()).toBe(true);
    expect(hostInput(wrapper).value).toBe("https://capi.tsk.com@evil.com");
  });

  it("域名输入带端口时拆分端口到端口控件且不丢端口", async () => {
    const wrapper = mountConfig({ value: "https://rvs.example.com" });

    await wrapper.get('[data-test="rvs-host"]').setValue("https://127.0.0.1:19443");
    await flushPromises();

    expect(wrapper.emitted("update:value")?.at(-1)).toEqual(["https://127.0.0.1:19443"]);
    expect(portInput(wrapper).value).toBe("19443");
    expect(wrapper.find('[data-test="rvs-host-error"]').exists()).toBe(false);

    await wrapper.get('[data-test="rvs-host"]').trigger("blur");
    expect(hostInput(wrapper).value).toBe("https://127.0.0.1");
  });

  it("逐键输入带端口的地址时保留原文草稿，失焦后才归一化", async () => {
    const wrapper = mountConfig({ value: "" });
    const target = "https://127.0.0.1:19443";

    for (let index = 1; index <= target.length; index += 1) {
      await wrapper.get('[data-test="rvs-host"]').setValue(target.slice(0, index));
      const emitted = wrapper.emitted("update:value")?.at(-1)?.[0];
      if (typeof emitted === "string") {
        await wrapper.setProps({ value: emitted });
      }
    }
    await flushPromises();

    expect(hostInput(wrapper).value).toBe(target);
    expect(portInput(wrapper).value).toBe("19443");
    expect(wrapper.emitted("update:value")?.at(-1)).toEqual([target]);
    expect(wrapper.find('[data-test="rvs-host-error"]').exists()).toBe(false);

    await wrapper.get('[data-test="rvs-host"]').trigger("blur");
    expect(hostInput(wrapper).value).toBe("https://127.0.0.1");
  });

  it("不校验 scheme 与回环语义，http 与回环地址可正常保存", async () => {
    const wrapper = mountConfig({ value: "https://rvs.example.com" });

    await wrapper.get('[data-test="rvs-host"]').setValue("http://capi.tsk.com:30524");
    await flushPromises();
    expect(wrapper.emitted("update:value")?.at(-1)).toEqual(["http://capi.tsk.com:30524"]);
    expect(wrapper.find('[data-test="rvs-host-error"]').exists()).toBe(false);

    await wrapper.get('[data-test="rvs-host"]').setValue("https://127.0.0.1:19443");
    await flushPromises();
    expect(wrapper.emitted("update:value")?.at(-1)).toEqual(["https://127.0.0.1:19443"]);
    expect(wrapper.find('[data-test="rvs-host-error"]').exists()).toBe(false);
  });

  it("RVS API Key 双向同步并跟随 disabled", async () => {
    const wrapper = mountConfig();
    const password = () => wrapper.get('input[type="password"]');

    await password().setValue("adm-new-key");
    expect(wrapper.emitted("update:apiKey")?.at(-1)).toEqual(["adm-new-key"]);

    await wrapper.setProps({ apiKey: "adm-restored" });
    expect((password().element as HTMLInputElement).value).toBe("adm-restored");

    await wrapper.setProps({ disabled: true });
    expect((password().element as HTMLInputElement).disabled).toBe(true);
  });
});
