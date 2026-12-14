<script setup lang="ts">
import { ApiOutlined } from "@ant-design/icons-vue";
import { DEFAULT_RVS_URL } from "../formspec";
defineProps<{
  visible: boolean;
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
  <a-card v-if="visible" size="small" class="settings-block" data-test="rvs-config-block">
    <template #title>
      <div>
        <div style="font-size: 16px; font-weight: 600">参考值服务配置</div>
        <span style="color: var(--text-secondary)"
          >TNG 与远程证明报告页的在线参考值来源共用这份配置，改这里会同时影响两处。</span
        >
      </div>
    </template>
    <a-form layout="vertical">
      <a-form-item label="参考值服务地址">
        <a-input
          :value="value"
          :disabled="disabled"
          :placeholder="DEFAULT_RVS_URL"
          autocapitalize="off"
          autocorrect="off"
          spellcheck="false"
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
