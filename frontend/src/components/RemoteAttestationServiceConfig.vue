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
  <a-card v-if="visible" size="small" title="远程证明服务配置" style="margin-top: 12px">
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
