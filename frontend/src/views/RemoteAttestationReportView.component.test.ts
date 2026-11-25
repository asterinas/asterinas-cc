import { flushPromises, mount } from "@vue/test-utils";
import { Button, Tooltip } from "ant-design-vue";
import { beforeEach, describe, expect, it, vi } from "vitest";
import RemoteAttestationReportView from "./RemoteAttestationReportView.vue";

const api = vi.hoisted(() => ({
  getStatus: vi.fn(),
  pickRemoteAttestationReportPath: vi.fn(),
  exportRemoteAttestationReport: vi.fn(),
}));
vi.mock("../tauri", () => api);

const global = { components: { "a-button": Button, "a-tooltip": Tooltip } };

describe("远程证明报告", () => {
  beforeEach(() => vi.resetAllMocks());

  it("固定展示七项基线，且在快照缺失时显示真实空态", async () => {
    api.getStatus.mockResolvedValue({ reachable: false });
    const view = mount(RemoteAttestationReportView, { global });
    await flushPromises();
    expect(view.findAll("[data-test=baseline-field]")).toHaveLength(7);
    expect(view.text()).toContain("尚未获取 TNG 证明快照");
    expect(view.get("[data-test=compare-now]").attributes("disabled")).toBeDefined();
    await view.get("[data-test=report-history]").trigger("click");
    expect(view.text()).toContain("暂无对比记录");
    expect(view.findAll("[data-test=baseline-field]")).toHaveLength(7);
    view.unmount();
  });

  it("原样查看并导出当前快照，不将其显示为对比通过", async () => {
    const snapshot = { servers: [{ server_attestation: "<script>fixture</script>" }] };
    api.getStatus.mockResolvedValue({ reachable: true, ingress_keys: snapshot });
    api.pickRemoteAttestationReportPath.mockResolvedValue("user-selected.json");
    api.exportRemoteAttestationReport.mockResolvedValue(undefined);
    const view = mount(RemoteAttestationReportView, { global });
    await flushPromises();
    expect(view.text()).toContain("已获取 TNG 证明快照");
    expect(view.text()).toContain("未完成");
    expect(view.text()).not.toContain("背调通过");
    await view.get("[data-test=view-snapshot]").trigger("click");
    const raw = view.get("[data-test=snapshot-text]");
    expect(raw.text()).toContain("<script>fixture</script>");
    expect(raw.find("script").exists()).toBe(false);
    await view.get("button[aria-label=导出快照]").trigger("click");
    await flushPromises();
    expect(api.exportRemoteAttestationReport).toHaveBeenCalledWith("user-selected.json", snapshot);
    view.unmount();
  });
});
