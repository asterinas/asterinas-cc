<script setup lang="ts">
import { ref } from "vue";
import { EyeInvisibleOutlined, EyeOutlined } from "@ant-design/icons-vue";

// 凭据输入：默认密文，右侧按钮临时切换明文。
// 明文状态只存在于组件内部，不落盘、不进日志，组件卸载即恢复密文。
defineProps<{
  value: string;
  disabled?: boolean;
  placeholder?: string;
  testid?: string;
}>();

const emit = defineEmits<{
  "update:value": [value: string];
  change: [];
}>();

const revealed = ref(false);
</script>

<template>
  <span class="secret-input">
    <input
      :type="revealed ? 'text' : 'password'"
      :value="value"
      :disabled="disabled"
      :placeholder="placeholder"
      :data-test="testid"
      autocomplete="off"
      autocapitalize="off"
      autocorrect="off"
      spellcheck="false"
      @input="emit('update:value', ($event.target as HTMLInputElement).value)"
      @change="emit('change')"
    />
    <button
      type="button"
      class="secret-toggle"
      :aria-label="revealed ? '隐藏明文' : '显示明文'"
      :aria-pressed="revealed"
      :disabled="disabled"
      :data-test="testid ? `${testid}-toggle` : undefined"
      @click="revealed = !revealed"
    >
      <EyeInvisibleOutlined v-if="revealed" aria-hidden="true" />
      <EyeOutlined v-else aria-hidden="true" />
    </button>
  </span>
</template>

<style scoped>
.secret-input {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  min-width: 0;
}

.secret-input input {
  flex: 1;
  box-sizing: border-box;
  min-width: 0;
  height: 32px;
  padding: 4px 10px;
  border: 1px solid #d7e3f1;
  border-radius: 6px;
  background: #fff;
  color: #4b6687;
  font: inherit;
}

.secret-input input:disabled {
  background: #f6f9fd;
}

.secret-toggle {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  padding: 0;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: #667e9d;
  cursor: pointer;
}

.secret-toggle:hover:enabled {
  background: #f0f5fc;
  color: #1677ff;
}

.secret-toggle:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}
</style>
