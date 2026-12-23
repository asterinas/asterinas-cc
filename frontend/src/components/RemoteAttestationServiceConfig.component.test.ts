import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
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
