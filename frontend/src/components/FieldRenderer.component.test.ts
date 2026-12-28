import { describe, expect, it } from "vitest";
import { reactive } from "vue";
import { mount } from "@vue/test-utils";
import { Form, Input, InputGroup, InputNumber } from "ant-design-vue";
import FieldRenderer from "./FieldRenderer.vue";
import { type FieldSpec } from "../formspec";

const globalComponents = {
  components: {
    "a-form": Form,
    "a-form-item": Form.Item,
    "a-input": Input,
    "a-input-group": InputGroup,
    "a-input-number": InputNumber,
  },
};

function mountField(spec: FieldSpec, fields: Record<string, unknown>) {
  return mount(FieldRenderer, {
    props: { spec, fields: reactive(fields) },
    global: globalComponents,
  });
}

describe("FieldRenderer", () => {
  it("trims leading and trailing whitespace from the http_proxy domain input", async () => {
    const fields: Record<string, unknown> = {
      domain: "https://old.example.com",
      port: 443,
    };
    const wrapper = mountField(
      { key: "remote", label: "远端域名端口", type: "domainHostPort", required: true },
      fields,
    );
    const domain = wrapper.find('input[placeholder^="如 https://"]');
    expect(domain.exists()).toBe(true);

    await domain.setValue("  https://Example.com  ");

    expect(fields.domain).toBe("https://example.com");
    expect(fields.port).toBe(443);
    expect(wrapper.find('[data-test="domain-host-error"]').exists()).toBe(false);
  });

  it("splits a port embedded in the http_proxy domain input into the port control", async () => {
    const fields: Record<string, unknown> = {
      domain: "https://old.example.com",
      port: null,
    };
    const wrapper = mountField(
      { key: "remote", label: "远端域名端口", type: "domainHostPort", required: true },
      fields,
    );
    const domain = wrapper.get('input[placeholder^="如 https://"]');
    const port = wrapper.get('input[placeholder="端口（可留空）"]');

    await domain.setValue("https://capi.tsk.com:30733");

    expect(fields.domain).toBe("https://capi.tsk.com");
    expect(fields.port).toBe(30733);
    expect((port.element as HTMLInputElement).value).toBe("30733");
  });

  it("marks an invalid http_proxy domain red, does not save it, and restores on blur", async () => {
    const fields: Record<string, unknown> = {
      domain: "https://capi.tsk.com",
      port: 30733,
    };
    const wrapper = mountField(
      { key: "remote", label: "远端域名端口", type: "domainHostPort", required: true },
      fields,
    );
    const domain = wrapper.get('input[placeholder^="如 https://"]');

    await domain.setValue("https://capi.tsk.co m");

    expect(fields.domain).toBe("https://capi.tsk.com");
    expect(domain.classes()).toContain("ant-input-status-error");
    const error = wrapper.get('[data-test="domain-host-error"]');
    expect(error.text()).toContain("域名格式非法");
    expect(error.element.closest(".service-address-warnings")).not.toBeNull();

    await domain.trigger("blur");
    expect((domain.element as HTMLInputElement).value).toBe("https://capi.tsk.com");
    expect(domain.classes()).not.toContain("ant-input-status-error");
    expect(wrapper.find('[data-test="domain-host-error"]').exists()).toBe(false);
  });

  it("rejects scheme-only and port-bearing values in the http_proxy domain field", async () => {
    const fields: Record<string, unknown> = {
      domain: "https://capi.tsk.com",
      port: 30733,
    };
    const wrapper = mountField(
      { key: "remote", label: "远端域名端口", type: "domainHostPort", required: true },
      fields,
    );
    const domain = wrapper.get('input[placeholder^="如 https://"]');

    for (const invalid of [
      "https://",
      "capi.tsk.com",
      "capi.tsk.com:30733",
      "ftp://capi.tsk.com",
    ]) {
      await domain.setValue(invalid);
      expect(fields.domain).toBe("https://capi.tsk.com");
      expect(domain.classes()).toContain("ant-input-status-error");
    }
  });

  it("does not apply domain trimming to the mapping out host input", async () => {
    const fields: Record<string, unknown> = { host: "", port: 80 };
    const wrapper = mountField(
      { key: "remote", label: "远端地址端口", type: "outHostPort", required: true },
      fields,
    );
    const host = wrapper.find('input[placeholder="远端 IP（按 TNG 约束须为 IP）"]');
    expect(host.exists()).toBe(true);

    await host.setValue(" 10.0.0.1 ");

    expect(fields.host).toBe(" 10.0.0.1 ");
  });

  it("shows an immediate IPv4 hint for an invalid mapping host", async () => {
    const fields: Record<string, unknown> = { host: "", port: 80 };
    const wrapper = mountField(
      { key: "remote", label: "远端地址端口", type: "outHostPort", required: true },
      fields,
    );
    const host = wrapper.find('input[placeholder="远端 IP（按 TNG 约束须为 IP）"]');

    await host.setValue("cluster.example.com");
    const error = wrapper.find('[data-test="out-host-error"]');
    expect(error.text()).toContain("IPv4");
    expect(error.classes()).toContain("field-error-overlay");

    await host.setValue("10.0.0.1");
    expect(wrapper.find('[data-test="out-host-error"]').exists()).toBe(false);
  });
});
