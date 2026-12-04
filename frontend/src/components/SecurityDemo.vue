<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";

const frame = ref<HTMLIFrameElement | null>(null);
const focused = ref(false);
const demoUrl = `${import.meta.env.BASE_URL}security-demo.html`;
function onMessage(event: MessageEvent) {
  if (event.source !== frame.value?.contentWindow || event.data?.type !== "tng-security-demo-focus")
    return;
  focused.value = event.data.focused === true;
}
onMounted(() => window.addEventListener("message", onMessage));
onBeforeUnmount(() => window.removeEventListener("message", onMessage));
</script>

<template>
  <div class="security-demo-frame" :class="{ focused }">
    <iframe
      ref="frame"
      title="安全推理模拟演示"
      :src="demoUrl"
      sandbox="allow-scripts"
      referrerpolicy="no-referrer"
    />
  </div>
</template>

<style scoped>
.security-demo-frame {
  width: 100%;
}
iframe {
  display: block;
  width: 100%;
  height: max(730px, calc(100vh - 205px));
  border: 0;
  background: #fff;
}
.security-demo-frame.focused {
  position: fixed;
  inset: 0;
  z-index: 1000;
  background: #fff;
}
.security-demo-frame.focused iframe {
  height: 100vh;
}
</style>
