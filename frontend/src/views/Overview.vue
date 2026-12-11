<script setup lang="ts">
import { ref, computed, inject } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { message } from "ant-design-vue";
import { launchTng, tngBinaryStatus, type TngBinaryStatus } from "../tauri";
import { useTngConfig } from "../composables/useTngConfig";
import { useIngressState } from "../composables/useIngressState";
import { isRemoteConfigured } from "../formspec";
import { deriveIngressInfo } from "../ingressState";
import { deriveGatewayStateViews } from "../ingressStateViews";
import IngressStateCard from "../components/IngressStateCard.vue";
import RemoteReportExportAction from "../components/RemoteReportExportAction.vue";
import IngressInfoCard from "../components/IngressInfoCard.vue";

const { serializeCurrent, model, rvsApiKey } = useTngConfig();
const { statusReport, outputLines, states, tngRunning, pollError, ingressKeys } = useIngressState();
const gatewayViews = computed(() => deriveGatewayStateViews(states.value));
const launching = ref(false);

const ingressInfo = computed(() => deriveIngressInfo(model.value.ingress));

// tng 本地监听对用户隐藏（客户端 启动时注入）；概览入口信息以反代对外绑定为"本机入口"。
const entryOutward = computed(() => model.value.ingress.outward);

const statusJsonText = computed(() => {
  const r = statusReport.value;
  if (!r) return pollError.value ? `查询失败: ${pollError.value}` : "（暂无数据）";
  let txt = r.status_json ? JSON.stringify(r.status_json, null, 2) : "（暂无数据）";
  if (r.ingress_keys) txt += "\n// ingress ohttp keys\n" + JSON.stringify(r.ingress_keys, null, 2);
  if (r.ingress_keys_error) txt += "\n// keys 采集: " + r.ingress_keys_error;
  if (r.error) txt += "\n// " + r.error;
  return txt;
});

const navigate = inject<(target: "overview" | "inference" | "settings") => void>("navigate", () =>
  message.info("请点击左侧导航「设置」"),
);
const remoteConfigured = computed(() => isRemoteConfigured(model.value));

// TNG 二进制状态：不可用时禁用启动。与后端拒绝启动的判定同源（同一命令结果）。
const binaryStatus = ref<TngBinaryStatus | null>(null);
const binaryBlocked = computed(
  () => binaryStatus.value !== null && binaryStatus.value.state !== "ready",
);
const binaryMessage = computed(() => {
  switch (binaryStatus.value?.state) {
    case "notInstalled":
      return "尚未提供 TNG 二进制，启动已禁用";
    case "invalid":
      return "TNG 二进制校验失败，启动已禁用";
    default:
      return "";
  }
});
const binaryDescription = computed(() => {
  switch (binaryStatus.value?.state) {
    case "notInstalled":
      return "客户端不再随包提供 TNG。请在「设置 → TNG Gateway」的「运行状态」卡中选择本平台的 TNG 二进制。";
    case "invalid":
      return `当前二进制与期望构建不一致：${binaryStatus.value.reason ?? "构建信息不可用"}。请重新选择匹配的二进制。`;
    default:
      return "";
  }
});

async function fetchBinaryStatus() {
  try {
    binaryStatus.value = await tngBinaryStatus();
  } catch {
    // 读取失败不额外拦截启动：后端在拉起前仍会复验并给出明确错误。
    binaryStatus.value = null;
  }
}
fetchBinaryStatus();

const startDisabled = computed(
  () => !tngRunning.value && (!remoteConfigured.value || binaryBlocked.value),
);
const startDisabledHint = computed(() => {
  if (binaryBlocked.value) return binaryMessage.value;
  if (!remoteConfigured.value) return "远端网关地址（out.host）未配置，请先在「设置」填写网关 IPv4";
  return undefined;
});

async function onToggle() {
  launching.value = true;
  if (tngRunning.value) {
    try {
      await invoke("stop_tng");
      message.success("已停止 tng");
    } catch (e) {
      message.error("停止失败: " + String(e));
    }
  } else {
    try {
      await launchTng(serializeCurrent(), model.value.rvsUrl, rvsApiKey.value);
      message.success("已启动 tng");
    } catch (e) {
      message.error("启动失败: " + String(e));
    }
  }
  launching.value = false;
}
</script>

<template>
  <div class="full-width overview-shell" style="max-width: 1540px; margin: 0 auto">
    <div
      class="page-header"
      style="
        display: flex;
        justify-content: space-between;
        align-items: flex-start;
        margin-bottom: 22px;
      "
    >
      <div>
        <h3 style="margin: 0 0 4px; font-size: 24px; font-weight: 650">概览</h3>
        <span style="color: var(--text-secondary)"
          >查看本机可信网关的运行状态、入口配置和远端链路状态。</span
        >
      </div>
      <a-tooltip :title="startDisabled ? startDisabledHint : undefined">
        <a-button
          :type="tngRunning ? 'primary' : 'default'"
          :danger="tngRunning"
          :loading="launching"
          :disabled="startDisabled"
          @click="onToggle"
          >{{ tngRunning ? "停止" : "启动" }}</a-button
        >
      </a-tooltip>
    </div>

    <a-alert
      v-if="binaryBlocked && !tngRunning"
      :type="binaryStatus?.state === 'invalid' ? 'error' : 'warning'"
      showIcon
      :message="binaryMessage"
      style="margin-bottom: 16px"
    >
      <template #description>
        {{ binaryDescription }}
        <a-button type="link" size="small" @click="navigate('settings')">前往设置 →</a-button>
      </template>
    </a-alert>

    <a-alert
      v-else-if="startDisabled"
      type="warning"
      showIcon
      message="尚未配置远端网关地址，启动已禁用"
      style="margin-bottom: 16px"
    >
      <template #description>
        请在「设置 → 入口」的「远端地址端口」填入集群网关 IPv4 地址（out），保存后返回此处启动。
        <a-button type="link" size="small" @click="navigate('settings')">前往设置 →</a-button>
      </template>
    </a-alert>

    <div class="ingress-top-strip">
      <IngressStateCard
        :key="gatewayViews.runtime.key"
        :title="gatewayViews.runtime.title"
        :state="gatewayViews.runtime.state"
        :state-text="gatewayViews.runtime.stateText"
        :subtitle="gatewayViews.runtime.subtitle"
      />
      <IngressInfoCard title="入口信息">
        <template #rows>
          <div class="ingress-info-row">
            <b>入口模式</b><span>{{ ingressInfo.modeLabel }}</span>
          </div>
          <div class="ingress-info-row">
            <b>绑定地址</b><span>{{ entryOutward ? entryOutward.host : "——" }}</span>
          </div>
          <div class="ingress-info-row">
            <b>本机端口</b><span>{{ entryOutward ? entryOutward.port : "——" }}</span>
          </div>
        </template>
      </IngressInfoCard>
      <IngressStateCard
        :key="gatewayViews.remoteLink.key"
        :title="gatewayViews.remoteLink.title"
        :state="gatewayViews.remoteLink.state"
        :state-text="gatewayViews.remoteLink.stateText"
        :subtitle="gatewayViews.remoteLink.subtitle"
      />
      <IngressStateCard
        :key="gatewayViews.remoteProof.key"
        :title="gatewayViews.remoteProof.title"
        :state="gatewayViews.remoteProof.state"
        :state-text="gatewayViews.remoteProof.stateText"
        :subtitle="gatewayViews.remoteProof.subtitle"
      >
        <template #actions>
          <RemoteReportExportAction :report="ingressKeys" />
        </template>
      </IngressStateCard>
    </div>

    <div class="ingress-debug-grid">
      <a-card size="small" title="原始状态数据">
        <pre
          class="mono overview-log"
          style="
            font-size: 12px;
            white-space: pre-wrap;
            word-break: break-all;
            min-height: 64px;
            overflow: auto;
          "
          >{{ statusJsonText }}</pre>
      </a-card>
      <a-card size="small" title="进程日志">
        <pre
          class="mono overview-log"
          style="
            color: #6abf6a;
            font-size: 12px;
            white-space: pre-wrap;
            word-break: break-all;
            min-height: 64px;
            overflow: auto;
          "
          >{{ outputLines.length ? outputLines.join("\n") : "（暂无输出）" }}</pre>
      </a-card>
    </div>
  </div>
</template>
