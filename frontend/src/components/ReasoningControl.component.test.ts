import { describe, expect, it } from "vitest";
import { mount } from "@vue/test-utils";
import ReasoningControl from "./ReasoningControl.vue";
import type { ReasoningControl as Control, ReasoningUiSelection } from "../reasoning";

function mountControl(
  control: Control,
  selection: ReasoningUiSelection = { kind: "default" },
  open = false,
) {
  return mount(ReasoningControl, {
    props: { control, selection, open },
    global: {
      stubs: {},
    },
  });
}

function lastSelection(wrapper: ReturnType<typeof mountControl>): ReasoningUiSelection | undefined {
  const events = wrapper.emitted("update:selection");
  return events?.[events.length - 1]?.[0] as ReasoningUiSelection | undefined;
}

describe("ReasoningControl", () => {
  it("renders a trigger button with default label and emits toggle on click", async () => {
    const wrapper = mountControl({
      kind: "discrete",
      options: [
        { value: "low", label: "low" },
        { value: "high", label: "high" },
      ],
    });

    const trigger = wrapper.get("button.reasoning-trigger");
    expect(trigger.attributes("aria-expanded")).toBe("false");
    expect(trigger.attributes("disabled")).toBeUndefined();
    expect(wrapper.get(".reasoning-trigger-label").text()).toBe("默认");
    expect(wrapper.find(".reasoning-default-row").classes()).toContain("selected");

    await trigger.trigger("click");
    expect(wrapper.emitted("toggle")).toHaveLength(1);
  });

  it("disables the trigger and omits the drawer when reasoning is unavailable", () => {
    const wrapper = mountControl({ kind: "unavailable" });
    const trigger = wrapper.get("button.reasoning-trigger");
    expect(trigger.attributes("disabled")).toBeDefined();
    expect(wrapper.get(".reasoning-unavailable").text()).toBe("思考强度不可调");
    expect(wrapper.find(".reasoning-drawer").exists()).toBe(false);
  });

  it("keeps a discrete selection when clicking the active option and clears it via 默认", async () => {
    const control: Control = {
      kind: "discrete",
      options: [
        { value: "low", label: "low" },
        { value: "high", label: "high" },
      ],
    };
    const wrapper = mountControl(control, { kind: "discrete", value: "high" }, true);

    expect(wrapper.get(".reasoning-trigger-label").text()).toBe("high");
    expect(wrapper.get(".reasoning-drawer").classes()).toContain("open");
    expect(wrapper.get('.reasoning-option[data-value="high"]').classes()).toContain(
      "reasoning-option-active",
    );

    await wrapper.get('.reasoning-option[data-value="high"]').trigger("click");
    expect(wrapper.emitted("update:selection")).toBeUndefined();

    await wrapper.get(".reasoning-default-row").trigger("click");
    expect(lastSelection(wrapper)).toEqual({ kind: "default" });
  });

  it("renders a vertical slider with a default item for continuous capability", async () => {
    const wrapper = mountControl({ kind: "continuous", key: "reasoning_effort" });
    expect(wrapper.get(".reasoning-trigger-label").text()).toBe("默认");

    const slider = wrapper.get("input.reasoning-slider-input");
    expect(slider.attributes("type")).toBe("range");
    expect(slider.attributes("min")).toBe("0");
    expect(slider.attributes("max")).toBe("100");
    expect(slider.attributes("step")).toBe("5");
    expect(slider.attributes("value")).toBe("50");
    expect(wrapper.get(".reasoning-slider-value").text()).toBe("50%");
    expect(wrapper.find(".reasoning-default-row").classes()).toContain("selected");

    await slider.setValue("75");
    expect(lastSelection(wrapper)).toEqual({ kind: "float", percent: 75 });

    await wrapper.get(".reasoning-default-row").trigger("click");
    expect(lastSelection(wrapper)).toEqual({ kind: "default" });
  });

  it("shows the current float percentage and default state distinction", () => {
    const control: Control = { kind: "continuous", key: "reasoning_effort" };
    const explicit = mountControl(control, { kind: "float", percent: 50 }, true);
    expect(explicit.get(".reasoning-trigger-label").text()).toBe("50%");
    expect(explicit.find(".reasoning-default-row").classes()).not.toContain("selected");

    const defaulted = mountControl(control, { kind: "default" }, true);
    expect(defaulted.get(".reasoning-trigger-label").text()).toBe("默认");
    expect(defaulted.find(".reasoning-default-row").classes()).toContain("selected");
  });

  it("renders toggle options with default item and keeps click-to-cancel semantics", async () => {
    const control: Control = { kind: "toggle", key: "enable_thinking" };
    const wrapper = mountControl(control, { kind: "default" }, true);
    expect(wrapper.findAll(".reasoning-option").map((option) => option.text().trim())).toEqual([
      "on",
      "off",
    ]);

    await wrapper.get('.reasoning-option[data-value="true"]').trigger("click");
    expect(lastSelection(wrapper)).toEqual({ kind: "toggle", enabled: true });

    const selected = mountControl(control, { kind: "toggle", enabled: true }, true);
    await selected.get('.reasoning-option[data-value="true"]').trigger("click");
    expect(lastSelection(selected)).toEqual({ kind: "default" });
  });
});
