<script setup lang="ts">
import { ref, computed, watch, onMounted, onBeforeUnmount } from "vue";
import { message } from "ant-design-vue";
import {
  ApiOutlined,
  ExperimentOutlined,
  ImportOutlined,
  ExportOutlined,
} from "@ant-design/icons-vue";
import { parse } from "../configmodel";
import {
  pickLogPath,
  exportTngLog,
  pickImportPath,
  pickExportPath,
  importConfig,
  exportConfig,
  appInfo,
  openDataDirectory,
  getCallLogCleanupSettings,
  saveCallLogCleanupSettings,
  tngBinaryStatus,
  selectTngBinary,
  removeEntryCa,
  type CallLogCleanupSettings,
  type TngBinaryStatus,
} from "../tauri";
import EntryEditor from "../components/EntryEditor.vue";
import RemoteAttestationServiceConfig from "../components/RemoteAttestationServiceConfig.vue";
import IngressStateCard from "../components/IngressStateCard.vue";
import { useTngConfig } from "../composables/useTngConfig";
import { useIngressState } from "../composables/useIngressState";
import { deriveGatewayStateViews } from "../ingressStateViews";
import { useInferenceConfig } from "../composables/useInferenceConfig";
import { useCacheSaltConfig } from "../composables/useCacheSaltConfig";
import { flushSettingsCacheOnly } from "../settingsFlush";
import {
  MAX_COUNT_THRESHOLD,
  MAX_REFRESH_MINUTES,
  MIN_COUNT_THRESHOLD,
  MIN_REFRESH_MINUTES,
  normalizeCountThreshold,
  normalizeRefreshMinutes,
  randomSaltValue,
  type CacheSaltSettings,
} from "../cacheSaltConfig";

const { model, rvsApiKey, serializeCurrent } = useTngConfig();
const { apiKey } = useInferenceConfig();
const { cacheSalt, updateCacheSalt, applyCacheSaltValue, fetchCurrentSalt } = useCacheSaltConfig();
// 功能配置区的功能卡清单：已启用数量由实际卡片数量推导，避免硬编码。
const featureCards = ["inference"] as const;
const enabledFeatureCount = featureCards.length;

// 盐配置改动即时下发反代：不进 TNG dirty，不触发重启；策略字段随统一 commit 写入设置缓存
// tng.cacheSalt，改动只把定时与定量记录重置。
function commitCacheSalt(patch: Partial<CacheSaltSettings>) {
  void updateCacheSalt({ ...cacheSalt.value, ...patch });
}
function persistSettingsCacheOnly(): void {
  void flushSettingsCacheOnly();
}
const saltMode = computed({
  get: () => cacheSalt.value.mode,
  set: (mode: CacheSaltSettings["mode"]) => {
    commitCacheSalt({ mode });
    persistSettingsCacheOnly();
  },
});
const saltTimerEnabled = computed({
  get: () => cacheSalt.value.timerEnabled,
  set: (value: boolean) => {
    commitCacheSalt({ timerEnabled: value });
    persistSettingsCacheOnly();
  },
});
const saltRefreshMinutes = computed({
  get: () => cacheSalt.value.refreshMinutes,
  set: (value: number | null) =>
    commitCacheSalt({ refreshMinutes: normalizeRefreshMinutes(value) }),
});
const saltCountEnabled = computed({
  get: () => cacheSalt.value.countEnabled,
  set: (value: boolean) => {
    commitCacheSalt({ countEnabled: value });
    persistSettingsCacheOnly();
  },
});
const saltCountThreshold = computed({
  get: () => cacheSalt.value.countThreshold,
  set: (value: number | null) =>
    commitCacheSalt({ countThreshold: normalizeCountThreshold(value) }),
});

const MIN_CALL_LOG_RETENTION_DAYS = 7;
const MAX_CALL_LOG_RETENTION_DAYS = 3650;
const retentionDays = ref<number | null>(null);
const savedCleanup = ref<CallLogCleanupSettings | null>(null);
const pendingCleanup = ref<{ enabled: boolean; retentionDays: number | null } | null>(null);
const savingCleanup = ref(false);
const cleanupEnabled = computed(() => savedCleanup.value?.enabled ?? true);
const cleanupControlsDisabled = computed(
  () => !savedCleanup.value || pendingCleanup.value !== null,
);
const enablingCleanup = computed(
  () => savedCleanup.value?.enabled === false && pendingCleanup.value?.enabled === true,
);

function validRetentionDays(days: number | null): days is number {
  return (
    days !== null &&
    Number.isInteger(days) &&
    days >= MIN_CALL_LOG_RETENTION_DAYS &&
    days <= MAX_CALL_LOG_RETENTION_DAYS
  );
}

const cleanupConfirmation = computed(() => {
  const saved = savedCleanup.value;
  const pending = pendingCleanup.value;
  if (!saved || !pending) return "";
  if (!pending.enabled) return "确认后将停止自动清理，客户端会继续记录调用日志。";
  if (enablingCleanup.value) {
    const days = pending.retentionDays ?? saved.retentionDays;
    return `保留 ${days} 天。确认后，后台将按调用开始时间分批删除过期日志。`;
  }
  if (pending.retentionDays === null) return "";
  if (pending.retentionDays < saved.retentionDays) {
    return "确认后保留 " + pending.retentionDays + " 天，后台将按调用开始时间分批删除过期日志。";
  }
  return "保留期限将改为 " + pending.retentionDays + " 天，下次定期清理将按新的期限执行。";
});

async function loadCleanupSettings() {
  try {
    const settings = await getCallLogCleanupSettings();
    retentionDays.value = settings.retentionDays;
    savedCleanup.value = settings;
  } catch (error) {
    message.error("读取调用日志清理设置失败（" + String(error) + "）");
  }
}

function confirmCleanupToggle(enabled: boolean) {
  const saved = savedCleanup.value;
  if (!saved || pendingCleanup.value || enabled === saved.enabled) return;
  pendingCleanup.value = { ...saved, enabled };
}

function confirmRetentionChange() {
  const saved = savedCleanup.value;
  const days = retentionDays.value;
  if (!saved?.enabled || pendingCleanup.value || days === saved.retentionDays) return;
  if (!validRetentionDays(days)) {
    message.warning(
      `请输入 ${MIN_CALL_LOG_RETENTION_DAYS} 到 ${MAX_CALL_LOG_RETENTION_DAYS} 天的整数保留期限`,
    );
    retentionDays.value = saved.retentionDays;
    return;
  }
  pendingCleanup.value = { ...saved, retentionDays: days };
}

function dismissCleanupConfirmation() {
  if (savingCleanup.value) return;
  retentionDays.value = savedCleanup.value?.retentionDays ?? null;
  pendingCleanup.value = null;
}

async function applyCleanupSettings() {
  const pending = pendingCleanup.value;
  if (!pending || savingCleanup.value || !validRetentionDays(pending.retentionDays)) return;
  const settings = { enabled: pending.enabled, retentionDays: pending.retentionDays };
  savingCleanup.value = true;
  try {
    await saveCallLogCleanupSettings(settings);
    savedCleanup.value = settings;
    message.success("已更新调用日志清理设置");
  } catch (error) {
    message.error("更新调用日志清理设置失败（" + String(error) + "）");
  } finally {
    savingCleanup.value = false;
    dismissCleanupConfirmation();
  }
}

// 盐值输入框的草稿只活在这一会话里：不落盘、不持久化。
// 焦点只压住回填，压不住后台换盐——定时、定量渠道照常轮换并用新盐发请求。
const saltDraft = ref("");
const saltFocused = ref(false);
let saltPollTimer: number | undefined;

async function syncSaltDraft() {
  if (saltFocused.value) return;
  const current = await fetchCurrentSalt();
  if (current !== null) saltDraft.value = current;
}

function onSaltFocus() {
  saltFocused.value = true;
}

/** 失焦对账：内容有变且非空就当作一次直接刷新；为空或未变则回填当前盐。 */
async function onSaltBlur() {
  saltFocused.value = false;
  const current = await fetchCurrentSalt();
  if (current === null) return;
  if (saltDraft.value !== "" && saltDraft.value !== current) {
    await applyCacheSaltValue(saltDraft.value);
    message.success("已更新盐值");
    return;
  }
  saltDraft.value = current;
}

function generateSaltValue() {
  const value = randomSaltValue();
  saltDraft.value = value;
  void applyCacheSaltValue(value);
  message.success("已生成并应用新盐值");
}

onMounted(() => {
  void syncSaltDraft();
  void loadCleanupSettings();
  // 设置页可见期间轮询当前盐：后台轮换后回填；聚焦时 syncSaltDraft 自行跳过。
  saltPollTimer = window.setInterval(syncSaltDraft, 2000);
});
onBeforeUnmount(() => {
  if (saltPollTimer !== undefined) window.clearInterval(saltPollTimer);
});
watch(saltMode, () => void syncSaltDraft());
const { states, tngRunning } = useIngressState();
const gatewayViews = computed(() => deriveGatewayStateViews(states.value));
// 远程证明开关表示 "ra"（是否启用远程证明）：开=ra/`no_ra=false`；关=`no_ra=true`。
// 开关挂在「可信网关配置」子分区标题行，参考值服务配置子分区不受它影响。
const raEnabled = computed<boolean>({
  get: () => !model.value.ingress.no_ra,
  set: (value: boolean) => {
    model.value.ingress.no_ra = !value;
  },
});
const activeTab = ref<"form" | "raw">("form");
const rawEditing = ref(serializeCurrent());
const rawDraftDirty = ref(false);
const configLocked = ref(true);
const exportingLog = ref(false);
const openingDataDirectory = ref(false);

async function onOpenDataDirectory() {
  openingDataDirectory.value = true;
  try {
    await openDataDirectory();
  } catch (error) {
    message.error(`打开数据目录失败（${String(error)}）`);
  } finally {
    openingDataDirectory.value = false;
  }
}

// 客户端信息：版本/操作系统取自后端编译期变量（app_info），不写死
const clientVersion = ref("…");
const clientOs = ref("…");
async function fetchAppInfo() {
  try {
    const i = await appInfo();
    clientVersion.value = i.version;
    clientOs.value = i.os;
  } catch {
    clientVersion.value = "未知";
    clientOs.value = "未知";
  }
}
fetchAppInfo();

// TNG 二进制：状态由后端启动复验得出；选择新二进制并校验通过后由后端覆盖安装
const binaryStatus = ref<TngBinaryStatus | null>(null);
const selectingBinary = ref(false);
async function fetchBinaryStatus() {
  try {
    binaryStatus.value = await tngBinaryStatus();
  } catch (error) {
    message.error(`读取 TNG 二进制状态失败（${String(error)}）`);
  }
}
async function onSelectBinary() {
  selectingBinary.value = true;
  try {
    const status = await selectTngBinary();
    if (!status) return;
    binaryStatus.value = status;
    message.success("已更新 TNG 二进制");
  } catch (error) {
    message.error(`选择 TNG 二进制失败（${String(error)}）`);
  } finally {
    selectingBinary.value = false;
  }
}
fetchBinaryStatus();

// 二进制状态与运行状态互斥：没准备好二进制时不可能在运行，因此并入同一张卡。
// TNG 运行中或二进制可用时保持与概览完全同源。
const runtimeView = computed(() => {
  const base = gatewayViews.value.runtime;
  if (tngRunning.value) return base;
  const status = binaryStatus.value;
  if (!status || status.state === "ready") return base;
  if (status.state === "notInstalled") {
    return {
      ...base,
      state: "neutral" as const,
      stateText: "未安装 TNG 二进制",
      subtitle: "选择本平台的 TNG 二进制后才能启动",
    };
  }
  return {
    ...base,
    state: "err" as const,
    stateText: "二进制校验失败",
    subtitle: status.reason ?? "构建信息不可用",
  };
});

function syncRaw() {
  rawEditing.value = serializeCurrent();
  rawDraftDirty.value = false;
}
function onTabChange(key: string | number) {
  if (key === "raw" && !rawDraftDirty.value) syncRaw();
  activeTab.value = key as "form" | "raw";
}
function onRawInput(value: string) {
  rawEditing.value = value;
  rawDraftDirty.value = true;
}
function removeManagedEntryCa(id: string) {
  void Promise.resolve()
    .then(() => removeEntryCa(id))
    .catch((error) => console.error("清理入口 CA 文件失败", error));
}

function cleanupReplacedEntryCa(previousId: string | undefined) {
  if (!previousId) return;
  if (model.value.ingress.entryCa?.id === previousId) return;
  removeManagedEntryCa(previousId);
}

function applyRaw() {
  const previousCaId = model.value.ingress.entryCa?.id;
  const r = parse(rawEditing.value, model.value.rvsUrl);
  if (r.error) {
    message.error("JSON 错误，未回填: " + r.error);
    return;
  }
  model.value = r.model!;
  rawDraftDirty.value = false;
  cleanupReplacedEntryCa(previousCaId);
  if (r.warnings?.length)
    message.warning("已回填（部分条目被丢弃: " + r.warnings.join("; ") + "）");
  else message.success("已按原始 JSON 回填表单");
}
async function onExportLog() {
  exportingLog.value = true;
  try {
    const path = await pickLogPath();
    if (!path) return;
    await exportTngLog(path);
    message.success("已导出: " + path);
  } catch (e) {
    message.error("导出日志失败: " + String(e));
  } finally {
    exportingLog.value = false;
  }
}
async function onImport() {
  if (configLocked.value) return;
  try {
    const path = await pickImportPath();
    if (!path) return;
    const json = await importConfig(path);
    const previousCaId = model.value.ingress.entryCa?.id;
    const r = parse(json, model.value.rvsUrl);
    if (r.error) {
      message.error("导入失败: " + r.error);
      return;
    }
    model.value = r.model!;
    rawDraftDirty.value = false;
    cleanupReplacedEntryCa(previousCaId);
    syncRaw();
    if (r.warnings?.length)
      message.warning("已导入（部分条目被丢弃: " + r.warnings.join("; ") + "）");
    else message.success("已导入并回填");
  } catch (e) {
    message.error("导入出错: " + String(e));
  }
}
async function onExport() {
  try {
    const path = await pickExportPath();
    if (!path) return;
    await exportConfig(path, serializeCurrent());
    message.success("已导出: " + path);
  } catch (e) {
    message.error("导出失败: " + String(e));
  }
}

watch(
  () => model.value,
  () => {
    if (activeTab.value === "raw") syncRaw();
  },
  { deep: true },
);
</script>

<template>
  <div class="full-width" style="max-width: 1540px; margin: 0 auto">
    <div class="page-header" style="margin-bottom: 22px">
      <h3 style="margin: 0 0 4px; font-size: 24px; font-weight: 650">设置</h3>
      <span style="color: var(--text-secondary)"
        >管理 TNG Gateway 基础能力、功能配置与客户端信息。</span
      >
    </div>

    <!-- TNG Gateway Card -->
    <a-card class="gateway-settings-card" title="TNG Gateway">
      <template #extra>
        <a-button :loading="exportingLog" @click="onExportLog">导出日志</a-button>
      </template>
      <div class="gateway-status-strip">
        <IngressStateCard
          :key="runtimeView.key"
          :title="runtimeView.title"
          :state="runtimeView.state"
          :state-text="runtimeView.stateText"
          :subtitle="runtimeView.subtitle"
        >
          <template #actions>
            <a-button
              size="small"
              :loading="selectingBinary"
              data-test="select-tng-binary"
              @click="onSelectBinary"
              >选择二进制</a-button
            >
          </template>
        </IngressStateCard>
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
        />
      </div>
    </a-card>

    <!-- 功能配置 -->
    <div class="settings-section-heading">
      <div>
        <h4 style="margin: 0 0 3px; font-size: 16px; font-weight: 600">功能配置</h4>
        <span style="color: var(--text-secondary)">按需配置 TNG Gateway 承载的功能。</span>
      </div>
      <a-tag color="blue" data-test="enabled-feature-count"
        >已启用 {{ enabledFeatureCount }} 个功能</a-tag
      >
    </div>

    <!-- 密态推理功能配置 -->
    <a-card class="feature-card" data-test="inference-card">
      <template #title>
        <div style="display: flex; align-items: center; gap: 12px">
          <div class="feature-icon"><ExperimentOutlined /></div>
          <div>
            <div style="font-weight: 600">密态推理</div>
            <div class="small-text" style="color: var(--text-secondary)">
              通过可信网关访问密态大模型服务
            </div>
          </div>
        </div>
      </template>
      <a-form layout="vertical">
        <a-form-item label="API Key">
          <a-input-password
            v-model:value="apiKey"
            placeholder="请输入 API Key"
            autocapitalize="off"
            autocorrect="off"
            spellcheck="false"
            @blur="persistSettingsCacheOnly"
          >
            <template #prefix><ApiOutlined /></template>
          </a-input-password>
        </a-form-item>

        <a-form-item label="缓存盐模式">
          <a-radio-group v-model:value="saltMode" button-style="solid" data-test="salt-mode">
            <a-radio-button value="ignore">忽略</a-radio-button>
            <a-radio-button value="add">添加</a-radio-button>
            <a-radio-button value="overwrite">覆盖</a-radio-button>
          </a-radio-group>
          <div class="subblock-subtitle" data-test="salt-mode-hint">
            忽略：不介入请求体中的 cache_salt；添加：请求体缺少 cache_salt
            时补入当前盐；覆盖：把请求体原有 cache_salt 替换为当前盐。
          </div>
        </a-form-item>

        <template v-if="saltMode !== 'ignore'">
          <a-form-item label="盐值">
            <a-input-group compact>
              <a-input
                v-model:value="saltDraft"
                data-test="salt-value"
                placeholder="当前使用的盐值"
                style="width: 320px"
                autocapitalize="off"
                autocorrect="off"
                spellcheck="false"
                @focus="onSaltFocus"
                @blur="onSaltBlur"
              />
              <a-button data-test="salt-generate" @click="generateSaltValue">生成随机值</a-button>
            </a-input-group>
            <div class="subblock-subtitle" data-test="salt-blur-hint">
              修改盐值后失焦即生效，并重置定时与定量刷新记录。
            </div>
          </a-form-item>

          <a-form-item label="定时刷新">
            <div class="salt-refresh-row">
              <a-switch v-model:checked="saltTimerEnabled" data-test="salt-timer-enabled" />
              <a-input-number
                v-model:value="saltRefreshMinutes"
                data-test="salt-refresh-minutes"
                :min="MIN_REFRESH_MINUTES"
                :max="MAX_REFRESH_MINUTES"
                :step="1"
                :disabled="!saltTimerEnabled"
                style="width: 200px"
                @blur="persistSettingsCacheOnly"
              />
              <span class="salt-unit">分钟</span>
            </div>
          </a-form-item>

          <a-form-item label="定量刷新">
            <div class="salt-refresh-row">
              <a-switch v-model:checked="saltCountEnabled" data-test="salt-count-enabled" />
              <a-input-number
                v-model:value="saltCountThreshold"
                data-test="salt-count-threshold"
                :min="MIN_COUNT_THRESHOLD"
                :max="MAX_COUNT_THRESHOLD"
                :step="1"
                :disabled="!saltCountEnabled"
                style="width: 200px"
                @blur="persistSettingsCacheOnly"
              />
              <span class="salt-unit">个请求</span>
            </div>
          </a-form-item>
        </template>

        <a-form-item label="客户端调用日志清理">
          <div class="salt-refresh-row">
            <a-switch
              :checked="cleanupEnabled"
              aria-label="客户端调用日志清理"
              :disabled="cleanupControlsDisabled"
              @change="confirmCleanupToggle($event === true)"
            />
            <template v-if="cleanupEnabled">
              <span>保留</span>
              <a-input-number
                v-model:value="retentionDays"
                aria-label="客户端调用日志保存时间"
                :min="MIN_CALL_LOG_RETENTION_DAYS"
                :max="MAX_CALL_LOG_RETENTION_DAYS"
                :step="1"
                :disabled="cleanupControlsDisabled"
                style="width: 200px"
                @blur="confirmRetentionChange"
                @press-enter.prevent="confirmRetentionChange"
              />
              <span class="salt-unit">天</span>
            </template>
          </div>
        </a-form-item>
      </a-form>
    </a-card>

    <!-- 可信服务配置：外层分区承载配置锁定，内部是可信网关与参考值服务两个子分区。 -->
    <a-card class="settings-block" data-test="trusted-service-block">
      <template #title>
        <div>
          <div class="settings-block-title">可信服务配置</div>
          <span class="settings-block-subtitle">本机可信链路上的网关与参考值来源。</span>
        </div>
      </template>
      <template #extra>
        <span style="display: flex; gap: 8px; align-items: center">
          <a-switch v-model:checked="configLocked" aria-label="锁定可信服务配置" />
          <span style="color: var(--text-secondary); font-size: 14px; white-space: nowrap"
            >配置锁定</span
          >
        </span>
      </template>

      <div v-if="configLocked" class="settings-lock-hint" data-test="settings-lock-hint">
        配置已锁定，关闭标题行「配置锁定」开关后才能编辑可信网关与参考值服务配置。
      </div>

      <a-card size="small" class="settings-subblock" data-test="tng-config-block">
        <template #title>
          <div>
            <div class="subblock-title">可信网关配置</div>
            <span class="subblock-subtitle"
              >结构化编辑客户端 ingress（锁定 OHTTP 形态）；本机不承载 egress。</span
            >
          </div>
        </template>
        <template #extra>
          <span style="display: flex; gap: 12px; align-items: center">
            <span style="font-size: 13px; color: var(--text-secondary); white-space: nowrap"
              >远程证明</span
            >
            <a-switch v-model:checked="raEnabled" :disabled="configLocked" aria-label="远程证明" />
          </span>
        </template>

        <a-tabs v-model:activeKey="activeTab" @change="onTabChange">
          <a-tab-pane key="form" tab="结构化">
            <EntryEditor :entry="model.ingress" :disabled="configLocked" />
          </a-tab-pane>
          <a-tab-pane key="raw" tab="原始 JSON" force-render>
            <a-space style="margin-bottom: 8px">
              <a-button :disabled="configLocked" @click="onImport"
                ><ImportOutlined /> 导入 JSON</a-button
              >
              <a-button @click="onExport"><ExportOutlined /> 导出 JSON</a-button>
              <a-button type="primary" :disabled="configLocked" @click="applyRaw"
                >应用回填表单</a-button
              >
            </a-space>
            <div style="color: var(--text-secondary); margin-bottom: 8px" data-test="raw-json-hint">
              编辑后点“应用回填表单”回填；自定义 verify 字段会被丢弃并重置为默认值，add_egress 与
              ohttp 会被丢弃并由锁定值替代。导入/导出只涉及 TNG 配置，不含参考值服务地址。
            </div>
            <a-textarea
              :value="rawEditing"
              :disabled="configLocked"
              :rows="18"
              class="json-editor"
              autocapitalize="off"
              autocorrect="off"
              spellcheck="false"
              @update:value="onRawInput"
            />
          </a-tab-pane>
        </a-tabs>
      </a-card>

      <RemoteAttestationServiceConfig
        v-model:value="model.rvsUrl"
        v-model:api-key="rvsApiKey"
        :disabled="configLocked"
      />
    </a-card>

    <a-modal
      :open="pendingCleanup !== null"
      :get-container="false"
      :title="enablingCleanup ? '开启调用日志清理' : '确认修改调用日志清理设置'"
      ok-text="确认"
      cancel-text="取消"
      :confirm-loading="savingCleanup"
      :closable="!savingCleanup"
      :keyboard="!savingCleanup"
      :mask-closable="false"
      :cancel-button-props="{ disabled: savingCleanup }"
      :ok-button-props="{ disabled: !validRetentionDays(pendingCleanup?.retentionDays ?? null) }"
      @ok="applyCleanupSettings"
      @cancel="dismissCleanupConfirmation"
    >
      <div
        v-if="enablingCleanup && pendingCleanup"
        class="salt-refresh-row"
        style="margin-bottom: 8px"
      >
        <label for="cleanup-enable-days">保留</label>
        <a-input-number
          id="cleanup-enable-days"
          v-model:value="pendingCleanup.retentionDays"
          aria-label="日志保留天数"
          :min="MIN_CALL_LOG_RETENTION_DAYS"
          :max="MAX_CALL_LOG_RETENTION_DAYS"
          :step="1"
          :disabled="savingCleanup"
        />
        <span class="salt-unit">天</span>
      </div>
      {{ cleanupConfirmation }}
    </a-modal>

    <!-- 客户端信息 -->
    <a-card title="客户端信息" class="client-info-card">
      <template #extra>
        <a-button :loading="openingDataDirectory" @click="onOpenDataDirectory">
          打开数据目录
        </a-button>
      </template>
      <a-descriptions :column="2" bordered>
        <a-descriptions-item label="客户端版本">{{ clientVersion }}</a-descriptions-item>
        <a-descriptions-item label="操作系统">{{ clientOs }}</a-descriptions-item>
      </a-descriptions>
    </a-card>
  </div>
</template>
