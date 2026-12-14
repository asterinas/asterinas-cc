import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import { Card, Form, Input } from "ant-design-vue";
import RemoteAttestationServiceConfig from "./RemoteAttestationServiceConfig.vue";

const globalComponents = {
  components: {
    "a-card": Card,
    "a-form": Form,
    "a-form-item": Form.Item,
    "a-input": Input,
    "a-input-password": Input.Password,
  },
};

const baseProps = { visible: true, value: "https://rvs.cloud.misuan.com:9443", apiKey: "" };

describe("RemoteAttestationServiceConfig", () => {
  it("仅在 RA 开启时显示标题与输入框", () => {
    const visible = mount(RemoteAttestationServiceConfig, {
      props: { ...baseProps, value: "https://private-rvs.example.com:8443" },
      global: globalComponents,
    });
    expect(visible.text()).toContain("参考值服务配置");
    // 说明这份配置同时被 TNG 与远程证明报告页使用。
    expect(visible.text()).toContain("远程证明报告页");
    expect(visible.text()).toContain("参考值服务地址");
    expect(visible.text()).not.toContain("RVS 地址");
    expect(visible.text()).not.toContain("RATS_TEE_VERIFIER_URL");
    expect(visible.text()).not.toContain("RVS_API_KEY");
    expect((visible.find("input").element as HTMLInputElement).placeholder).toBe(
      "https://rvs.cloud.misuan.com",
    );
    expect((visible.find("input").element as HTMLInputElement).value).toBe(
      "https://private-rvs.example.com:8443",
    );

    const hidden = mount(RemoteAttestationServiceConfig, {
      props: { ...baseProps, visible: false, value: "https://private-rvs.example.com:8443" },
      global: globalComponents,
    });
    expect(hidden.text()).not.toContain("参考值服务配置");
    expect(hidden.find("input").exists()).toBe(false);
  });

  it("输入值与配置模型保持双向同步", async () => {
    const wrapper = mount(RemoteAttestationServiceConfig, {
      props: baseProps,
      global: globalComponents,
    });
    await wrapper.find("input").setValue("https://private-rvs.example.com:8443");
    expect(wrapper.emitted("update:value")?.at(-1)).toEqual([
      "https://private-rvs.example.com:8443",
    ]);
    await wrapper.setProps({ value: "https://another-rvs.example.com:9443" });
    expect((wrapper.find("input").element as HTMLInputElement).value).toBe(
      "https://another-rvs.example.com:9443",
    );
  });

  it("RVS API Key 位于参考值服务地址下方且与推理 API Key 控件一致", () => {
    const wrapper = mount(RemoteAttestationServiceConfig, {
      props: { ...baseProps, apiKey: "adm-key" },
      global: globalComponents,
    });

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
    const wrapper = mount(RemoteAttestationServiceConfig, {
      props: baseProps,
      global: globalComponents,
    });
    const password = () => wrapper.get('input[type="password"]');

    await password().setValue("adm-new-key");
    expect(wrapper.emitted("update:apiKey")?.at(-1)).toEqual(["adm-new-key"]);

    await wrapper.setProps({ apiKey: "adm-restored" });
    expect((password().element as HTMLInputElement).value).toBe("adm-restored");

    await wrapper.setProps({ disabled: true });
    expect((password().element as HTMLInputElement).disabled).toBe(true);
  });
});
