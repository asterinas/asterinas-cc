<script setup lang="ts">
// 参考值服务配置子分区：域名与端口两个控件共同对应一个地址字符串，格式与
// 「可信网关配置」的远端域名端口保持一致。卡片边界与锁定状态由宿主统一提供。
import { ApiOutlined } from "@ant-design/icons-vue";
import { DOMAIN_PLACEHOLDER, OPTIONAL_PORT_PLACEHOLDER } from "../formspec";
import ServiceAddressInput from "./ServiceAddressInput.vue";

defineProps<{
  value: string;
  apiKey: string;
  disabled?: boolean;
}>();

const emit = defineEmits<{
  "update:value": [value: string];
  "update:apiKey": [value: string];
}>();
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
        <ServiceAddressInput
          :value="value"
          :disabled="disabled"
          :placeholder="DOMAIN_PLACEHOLDER"
          :port-placeholder="OPTIONAL_PORT_PLACEHOLDER"
          host-test-id="rvs-host"
          port-test-id="rvs-port"
          error-test-id="rvs-host-error"
          warning-test-id="rvs-path-warning"
          @update:value="emit('update:value', $event)"
        />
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
