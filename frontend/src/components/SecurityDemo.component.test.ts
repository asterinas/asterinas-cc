import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import SecurityDemo from "./SecurityDemo.vue";

describe("产品原型安全演示接入", () => {
  it("在隔离框架中加载原型，禁止访问同源和后端", () => {
    const wrapper = mount(SecurityDemo);
    const frame = wrapper.get('iframe[title="安全推理模拟演示"]');
    expect(frame.attributes("sandbox")).toBe("allow-scripts");
    expect(frame.attributes("src")).toContain("security-demo.html");
    wrapper.unmount();
  });

  it("原型保留主要图形、动作分页、播放控制和离线策略", () => {
    const source = readFileSync(resolve(process.cwd(), "public/security-demo.html"), "utf8");
    expect(source).toContain("connect-src 'none'");
    for (const id of [
      "c-world",
      "m-pcie-forward",
      "m-pcie-return",
      "v-client-rail",
      "c-tee-rail",
      "c-log",
      "c-play",
      "c-speed",
      "v-attack-run",
    ]) {
      expect(source).toContain(`id="${id}"`);
    }
    expect(source.includes('<h3 title="模拟演示')).toBe(true);
    expect(source).not.toContain('class="demo-disclaimer"');
  });

  it("只接受来自演示框架的专注模式消息", async () => {
    const wrapper = mount(SecurityDemo);
    window.dispatchEvent(
      new MessageEvent("message", {
        data: { type: "tng-security-demo-focus", focused: true },
        source: window,
      }),
    );
    await wrapper.vm.$nextTick();
    expect(wrapper.classes()).not.toContain("focused");
    const source = wrapper.get("iframe").element.contentWindow!;
    window.dispatchEvent(
      new MessageEvent("message", {
        data: { type: "tng-security-demo-focus", focused: true },
        source,
      }),
    );
    await wrapper.vm.$nextTick();
    expect(wrapper.classes()).toContain("focused");
    wrapper.unmount();
  });
});
