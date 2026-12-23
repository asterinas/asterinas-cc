<script setup lang="ts">
// 参考值服务配置子分区：域名与端口两个控件共同对应一个地址字符串，格式与
// 「可信网关配置」的远端域名端口保持一致。卡片边界与锁定状态由宿主统一提供。
import { computed } from "vue";
import { ApiOutlined } from "@ant-design/icons-vue";
import { DOMAIN_PLACEHOLDER, OPTIONAL_PORT_PLACEHOLDER } from "../formspec";
import { joinRvsUrl, splitRvsUrl } from "../rvsAddress";
import PortInput from "./PortInput.vue";

const props = defineProps<{
  value: string;
  apiKey: string;
  disabled?: boolean;
}>();

const emit = defineEmits<{
  "update:value": [value: string];
  "update:apiKey": [value: string];
}>();

const parts = computed(() => splitRvsUrl(props.value));

// 域名框与 ingress 域名一样扣除首尾空白；端口已独立成控件，不再承载空白。
function updateHost(raw: string): void {
  emit("update:value", joinRvsUrl(raw.trim(), parts.value.port));
}

function updatePort(port: number | null): void {
  emit("update:value", joinRvsUrl(parts.value.host, port));
}
</script>

<template>
  <a-card size="small" class="settings-subblock" data-test="rvs-config-block">
    <template #title>
      <div>
        <div class="subblock-title">参考值服务配置</div>
        <span class="subblock-subtitle"
          >TNG 与远程证明报告页的在线参考值来源共用这份配置，改这里会同时影响两处。</span
        >
      </div>
    </template>
    <a-form layout="vertical">
      <a-form-item label="参考值服务地址">
        <a-input-group compact>
          <a-input
            :value="parts.host"
            :disabled="disabled"
            :placeholder="DOMAIN_PLACEHOLDER"
            data-test="rvs-host"
            style="width: calc(100% - 112px)"
            autocapitalize="off"
            autocorrect="off"
            spellcheck="false"
            @update:value="updateHost"
          />
          <PortInput
            :model-value="parts.port"
            :disabled="disabled || parts.hasPath"
            width="112px"
            :placeholder="OPTIONAL_PORT_PLACEHOLDER"
            data-test="rvs-port"
            @update:model-value="updatePort"
          />
        </a-input-group>
        <div v-if="parts.hasPath" class="subblock-warning" data-test="rvs-path-warning">
          当前地址含路径或非标准格式，界面不支持编辑这部分，已按原值保留。
        </div>
      </a-form-item>
      <a-form-item label="RVS API Key">
        <a-input-password
          :value="apiKey"
          :disabled="disabled"
          placeholder="请输入 RVS API Key"
          data-test="rvs-api-key"
          autocapitalize="off"
          autocorrect="off"
          spellcheck="false"
          @update:value="emit('update:apiKey', $event)"
        >
          <template #prefix><ApiOutlined /></template>
        </a-input-password>
      </a-form-item>
    </a-form>
  </a-card>
</template>
