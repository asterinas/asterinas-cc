<script setup lang="ts">
// 无外壳的 ingress 字段组：本组件只渲染字段控件，标题、远程证明开关与卡片边界
// 由宿主（设置页「可信网关配置」子分区）提供，避免出现三层嵌套卡片。
import { computed, ref } from "vue";
import { message } from "ant-design-vue";
import { entryCaDisabledReason, entryCaMatchesOrigin, httpsEntryOrigin } from "../configmodel";
import { pickAndImportEntryCa, removeEntryCa } from "../tauri";
import {
  INGRESS_FIELDS,
  defaultFields,
  DEFAULT_MAPPING_OUT_PORT,
  DEFAULT_LISTEN_PORT,
  LOCALHOST,
  REQUIRED_PORT_PLACEHOLDER,
  type EntryModel,
  type IngressMode,
} from "../formspec";
import FieldRenderer from "./FieldRenderer.vue";
import PortInput from "./PortInput.vue";

const props = withDefaults(defineProps<{ entry: EntryModel; disabled?: boolean }>(), {
  disabled: false,
});
const remoteTypeOptions = [
  { value: "mapping", label: "端点映射" },
  { value: "http_proxy", label: "域名代理" },
];

const remoteSpec = computed(() => INGRESS_FIELDS[props.entry.mode][1]);
const caOrigin = computed(() => httpsEntryOrigin(props.entry));
const caDisabledReason = computed(() => entryCaDisabledReason(props.entry));
const caAvailable = computed(() => caOrigin.value !== undefined);
const selectedCa = computed(() =>
  entryCaMatchesOrigin(props.entry.entryCa, caOrigin.value) ? props.entry.entryCa : undefined,
);
const mismatchedCa = computed(() =>
  props.entry.entryCa && !selectedCa.value ? props.entry.entryCa : undefined,
);
const selectingCa = ref(false);

function removeManagedEntryCa(id: string) {
  void Promise.resolve()
    .then(() => removeEntryCa(id))
    .catch((error) => console.error("清理入口 CA 文件失败", error));
}

function clearEntryCa() {
  const id = props.entry.entryCa?.id;
  delete props.entry.entryCa;
  if (id) removeManagedEntryCa(id);
}

async function selectEntryCa() {
  const entry = props.entry;
  const origin = caOrigin.value;
  if (props.disabled || !origin || selectingCa.value) return;
  selectingCa.value = true;
  try {
    const certificate = await pickAndImportEntryCa();
    if (certificate && props.entry === entry && caOrigin.value === origin && !props.disabled) {
      entry.entryCa = { ...certificate, origin };
    }
  } catch (error) {
    message.error("导入入口 CA 失败: " + String(error));
  } finally {
    selectingCa.value = false;
  }
}

function ensureMappingRule() {
  const rules = Array.isArray(props.entry.fields.rules) ? props.entry.fields.rules : [];
  const ok = rules.some((r) => r && typeof r.in === "object" && typeof r.out === "object");
  if (!ok) {
    props.entry.fields.rules = [
      {
        in: { host: LOCALHOST, port: DEFAULT_LISTEN_PORT },
        out: { host: "", port: DEFAULT_MAPPING_OUT_PORT },
      },
    ];
  }
}
function ensureDstFilters() {
  const df = props.entry.fields.dst_filters;
  if (Array.isArray(df)) {
    const d0 = typeof df[0] === "object" && df[0] !== null ? (df[0] as Record<string, any>) : {};
    props.entry.fields.dst_filters = {
      domain: typeof d0.domain === "string" ? d0.domain : "",
      port: typeof d0.port === "number" ? d0.port : null,
    };
    return;
  }
  if (typeof df !== "object" || df === null)
    props.entry.fields.dst_filters = { domain: "https://", port: null };
}

// 锁定形态的嵌套子对象（供 FieldRenderer 绑定 remote 字段）。
const remoteFields = computed<Record<string, any>>(() => {
  if (props.entry.mode === "mapping") {
    ensureMappingRule();
    return (props.entry.fields.rules as Record<string, any>[])[0].out;
  }
  ensureDstFilters();
  return props.entry.fields.dst_filters as Record<string, any>;
});
// 行1：反代对外绑定——host 在 127.0.0.1/0.0.0.0 间 toggle（off=仅本机、on=对外网卡）+ 对外 port。
const outwardExternal = computed<boolean>({
  get: () => props.entry.outward.host === "0.0.0.0",
  set: (v: boolean) => {
    props.entry.outward.host = v ? "0.0.0.0" : "127.0.0.1";
  },
});

function onRemTypeChange(val: string | number) {
  const next = String(val) as IngressMode;
  if (next === props.entry.mode) return;
  props.entry.mode = next;
  props.entry.fields = defaultFields(next);
}
</script>

<template>
  <a-form layout="vertical">
    <!-- 行1：本机端口 / 反代对外绑定（host toggle + 对外 port）独立成行 -->
    <a-form-item label="本机端口（反代对外绑定）">
      <div
        class="entry-port-row"
        style="display: flex; gap: 8px; align-items: flex-start; flex-wrap: wrap"
      >
        <a-switch
          v-model:checked="outwardExternal"
          :disabled="disabled"
          aria-label="反代对外绑定"
          checked-children="0.0.0.0"
          un-checked-children="127.0.0.1"
        />
        <PortInput
          v-model="entry.outward.port"
          required
          :disabled="disabled"
          width="112px"
          :placeholder="REQUIRED_PORT_PLACEHOLDER"
        />
        <span style="color: var(--text-secondary); font-size: 13px">{{
          outwardExternal ? "对外网卡（0.0.0.0，须在受信网络下使用）" : "仅本机访问（127.0.0.1）"
        }}</span>
      </div>
    </a-form-item>

    <!-- 行2：远端类型独占一行，当前远端字段独占一行占满内容宽度 -->
    <a-form-item label="远端类型">
      <a-select
        :value="entry.mode"
        style="width: 200px"
        :options="remoteTypeOptions"
        :disabled="disabled"
        @update:value="onRemTypeChange"
      />
    </a-form-item>
    <FieldRenderer :fields="remoteFields" :spec="remoteSpec" :disabled="disabled" />

    <a-form-item v-if="entry.mode === 'http_proxy'" label="自定义入口 CA">
      <a-space wrap>
        <span>{{ selectedCa?.name ?? "默认信任库" }}</span>
        <a-button
          size="small"
          :disabled="disabled || !caAvailable"
          :loading="selectingCa"
          @click="selectEntryCa"
        >
          {{ selectedCa ? "更换证书" : "选择证书" }}
        </a-button>
        <a-button
          v-if="selectedCa || mismatchedCa"
          size="small"
          :disabled="disabled || selectingCa"
          @click="clearEntryCa"
        >
          清除配置
        </a-button>
      </a-space>
      <div
        v-if="!caAvailable && caDisabledReason"
        class="subblock-warning"
        data-test="entry-ca-disabled-reason"
      >
        {{ caDisabledReason }}
      </div>
      <div v-if="mismatchedCa" class="subblock-warning" data-test="entry-ca-mismatch">
        原证书 {{ mismatchedCa.name }} 绑定 {{ mismatchedCa.origin }}，当前入口已变化，请重新选择。
      </div>
    </a-form-item>
  </a-form>
</template>
