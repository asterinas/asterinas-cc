<script setup lang="ts">
import { computed } from "vue";
import {
  DOMAIN_PLACEHOLDER,
  isValidIpv4,
  LOCALHOST,
  OPTIONAL_PORT_PLACEHOLDER,
  PORT_MAX,
  PORT_MIN,
  REQUIRED_PORT_PLACEHOLDER,
  type FieldSpec,
} from "../formspec";
import { joinRvsUrl, splitRvsUrl } from "../rvsAddress";
import PortInput from "./PortInput.vue";
import ServiceAddressInput from "./ServiceAddressInput.vue";
const props = withDefaults(
  defineProps<{ fields: Record<string, any>; spec: FieldSpec; disabled?: boolean }>(),
  { disabled: false },
);

const hostInvalid = computed(() => {
  if (props.spec.type !== "outHostPort") return false;
  const host = String(props.fields.host ?? "").trim();
  return host !== "" && !isValidIpv4(host);
});

const domainHostValue = computed(() => {
  if (props.spec.type !== "domainHostPort") return "";
  const domain = String(props.fields.domain ?? "");
  if (domain.trim() === "") return "";
  const port = typeof props.fields.port === "number" ? props.fields.port : null;
  return joinRvsUrl(domain, port);
});

function updateDomainHost(value: string): void {
  if (props.spec.type !== "domainHostPort") return;
  if (value.trim() === "") {
    props.fields.domain = "";
    props.fields.port = null;
    return;
  }
  const split = splitRvsUrl(value);
  props.fields.domain = split.host;
  props.fields.port = split.hasPath ? null : split.port;
}
</script>

<template>
  <a-form-item class="field-renderer-item" :label="spec.label" :required="spec.required">
    <!-- 本地监听：host 只读 127.0.0.1 + port 可编辑 -->
    <a-input-group v-if="spec.type === 'listenHostPort'" compact>
      <a-input
        :value="LOCALHOST"
        disabled
        style="width: calc(100% - 112px); color: var(--text-secondary)"
        autocapitalize="off"
        autocorrect="off"
        spellcheck="false"
      />
      <a-input-number
        v-model:value="fields.port"
        :disabled="disabled"
        :min="PORT_MIN"
        :max="PORT_MAX"
        :precision="0"
        style="width: 112px"
        placeholder="端口"
      />
    </a-input-group>

    <!-- 远端地址端口：host(IP) + port -->
    <a-input-group v-else-if="spec.type === 'outHostPort'" compact>
      <a-input
        v-model:value="fields.host"
        :disabled="disabled"
        style="width: calc(100% - 112px)"
        placeholder="远端 IP（按 TNG 约束须为 IP）"
        autocapitalize="off"
        autocorrect="off"
        spellcheck="false"
      />
      <PortInput
        v-model="fields.port"
        required
        :disabled="disabled"
        width="112px"
        :placeholder="REQUIRED_PORT_PLACEHOLDER"
      />
    </a-input-group>
    <div
      v-if="hostInvalid"
      class="subblock-warning field-error-overlay"
      data-test="out-host-error"
    >
      远端 IP 须为合法 IPv4 地址（如 10.0.0.1）
    </div>

    <!-- 远端域名端口：与参考值/证明服务地址共用同一控件与校验规则 -->
    <ServiceAddressInput
      v-else-if="spec.type === 'domainHostPort'"
      :value="domainHostValue"
      :disabled="disabled"
      :placeholder="DOMAIN_PLACEHOLDER"
      :port-placeholder="OPTIONAL_PORT_PLACEHOLDER"
      host-test-id="domain-host"
      port-test-id="domain-port"
      error-test-id="domain-host-error"
      warning-test-id="domain-path-warning"
      error-message="域名格式非法，请输入合法域名（例如 https://example.com）"
      @update:value="updateDomainHost"
    />
  </a-form-item>
</template>

<style scoped>
.field-renderer-item :deep(.ant-form-item-control-input) {
  position: relative;
}
.field-error-overlay {
  position: absolute;
  top: 100%;
  left: 0;
  right: 0;
  margin-top: 2px;
  pointer-events: none;
}
</style>
