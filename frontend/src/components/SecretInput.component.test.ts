import { mount } from "@vue/test-utils";
import { describe, expect, it } from "vitest";
import SecretInput from "./SecretInput.vue";

function mountSecret(value = "sk-secret") {
  return mount(SecretInput, { props: { value, testid: "secret" } });
}

describe("SecretInput", () => {
  it("默认以密文呈现", () => {
    const view = mountSecret();
    const input = view.get("[data-test=secret]");
    expect(input.attributes("type")).toBe("password");
    expect((input.element as HTMLInputElement).value).toBe("sk-secret");
    expect(view.get("[data-test=secret-toggle]").attributes("aria-label")).toBe("显示明文");
    view.unmount();
  });

  it("点击按钮切换明文，再点恢复密文", async () => {
    const view = mountSecret();
    const input = view.get("[data-test=secret]");
    const toggle = view.get("[data-test=secret-toggle]");

    await toggle.trigger("click");
    expect(input.attributes("type")).toBe("text");
    expect(toggle.attributes("aria-pressed")).toBe("true");
    expect(toggle.attributes("aria-label")).toBe("隐藏明文");

    await toggle.trigger("click");
    expect(input.attributes("type")).toBe("password");
    expect(toggle.attributes("aria-pressed")).toBe("false");
    view.unmount();
  });

  it("输入时抛出 update:value", async () => {
    const view = mountSecret("");
    await view.get("[data-test=secret]").setValue("new-key");
    expect(view.emitted("update:value")).toEqual([["new-key"]]);
    view.unmount();
  });

  it("重新挂载后回到密文，明文状态不持久化", async () => {
    const view = mountSecret();
    await view.get("[data-test=secret-toggle]").trigger("click");
    expect(view.get("[data-test=secret]").attributes("type")).toBe("text");
    view.unmount();

    const remounted = mountSecret();
    expect(remounted.get("[data-test=secret]").attributes("type")).toBe("password");
    remounted.unmount();
  });

  it("禁用时按钮不可用", () => {
    const view = mount(SecretInput, { props: { value: "k", disabled: true, testid: "secret" } });
    expect(view.get("[data-test=secret]").attributes("disabled")).toBeDefined();
    expect(view.get("[data-test=secret-toggle]").attributes("disabled")).toBeDefined();
    view.unmount();
  });
});
