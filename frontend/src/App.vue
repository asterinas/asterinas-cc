<script setup lang="ts">
import { computed, ref, provide, onMounted, onBeforeUnmount } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { message } from "ant-design-vue";
import {
  SafetyCertificateOutlined,
  DashboardOutlined,
  ExperimentOutlined,
  SettingOutlined,
  FileTextOutlined,
  BranchesOutlined,
  FileProtectOutlined,
} from "@ant-design/icons-vue";
import Overview from "./views/Overview.vue";
import InferenceView from "./views/InferenceView.vue";
import SettingsView from "./views/SettingsView.vue";
import CallLogView from "./views/CallLogView.vue";
import RemoteAttestationReportView from "./views/RemoteAttestationReportView.vue";
import CertificateManagementView from "./views/CertificateManagementView.vue";
import { useTngConfig } from "./composables/useTngConfig";
import { useInferenceConfig } from "./composables/useInferenceConfig";
import { useCacheSaltConfig } from "./composables/useCacheSaltConfig";
import { useTraceRecheckConfig } from "./composables/useTraceRecheckConfig";
import { useAttestationSchedule } from "./composables/useAttestationSchedule";
import { buildSettingsCacheSnapshot, flushSettingsAndClose } from "./settingsCache";
import { httpsEntryOrigin } from "./configmodel";
import { bootstrapSettings, createSettingsCommitter } from "./settingsLifecycle";
import { flushSettingsCache, loadSettingsCache, removeEntryCa } from "./tauri";

type View =
  "overview" | "inference" | "remote-attestation" | "call-log" | "certificates" | "settings";
const view = ref<View>("overview");
const settingsReady = ref(false);
let unlistenClose: (() => void) | undefined;
let unlistenFocus: (() => void) | undefined;
const themeConfig = {
  token: {
    colorPrimary: "#1677ff",
    colorInfo: "#1677ff",
    colorSuccess: "#52c41a",
    colorWarning: "#faad14",
    colorError: "#ff4d4f",
    borderRadius: 8,
    fontFamily: '"PingFang SC", "Microsoft YaHei", Arial, sans-serif',
  },
};

const menuItems = [
  { key: "overview", icon: DashboardOutlined, label: "概览" },
  { key: "inference", icon: ExperimentOutlined, label: "密态推理调试" },
  { key: "remote-attestation", icon: BranchesOutlined, label: "远程证明报告" },
  { key: "call-log", icon: FileTextOutlined, label: "调用日志" },
  { key: "certificates", icon: FileProtectOutlined, label: "证书管理" },
  { key: "settings", icon: SettingOutlined, label: "设置" },
];

const runtimeStatus = ref({ running: false, statusLabel: "检测中…" });
let runtimeTimer: number | undefined;

const views = {
  overview: Overview,
  inference: InferenceView,
  "remote-attestation": RemoteAttestationReportView,
  "call-log": CallLogView,
  certificates: CertificateManagementView,
  settings: SettingsView,
} as const;
const activeView = computed(() => views[view.value]);

async function pollRuntime() {
  try {
    const s = await invoke<{ reachable: boolean; livez_ok: boolean; ready: boolean }>("get_status");
    runtimeStatus.value.running = s.ready;
    runtimeStatus.value.statusLabel = !s.reachable
      ? "关停"
      : s.ready
        ? "运行"
        : s.livez_ok
          ? "关停"
          : "错误";
  } catch {
    runtimeStatus.value.running = false;
    runtimeStatus.value.statusLabel = "关停";
  }
}

/** 统一 commit 成功落盘后清理已不再匹配当前入口 origin 的入口 CA 引用与受管文件。 */
function cleanupUnreferencedEntryCa(): void {
  const { model } = useTngConfig();
  const ca = model.value.ingress.entryCa;
  if (!ca || ca.origin === httpsEntryOrigin(model.value.ingress)) return;
  delete model.value.ingress.entryCa;
  void Promise.resolve()
    .then(() => removeEntryCa(ca.id))
    .catch((error) => console.error("清理入口 CA 文件失败", error));
}

async function flushSettingsCacheAndCleanupEntryCa(
  payload: Parameters<typeof flushSettingsCache>[0],
): Promise<void> {
  await flushSettingsCache(payload);
  cleanupUnreferencedEntryCa();
}

// The single commit entry point: flush the settings cache and, when needed, restart
// tng inside the same commit.
const committer = createSettingsCommitter({
  isDirty: () => useTngConfig().isDirty(),
  serializeCurrent: () => useTngConfig().serializeCurrent(),
  currentRvsUrl: () => useTngConfig().currentRvsUrl(),
  currentRvsApiKey: () => useTngConfig().currentRvsApiKey(),
  apiKey: () => useInferenceConfig().apiKey.value,
  cacheSaltSnapshot: () => useCacheSaltConfig().cacheSaltSnapshot(),
  traceRecheckSnapshot: () => useTraceRecheckConfig().traceRecheckSnapshot(),
  attestationScheduleSnapshot: () => useAttestationSchedule().schedule.value,
  markSaved: () => useTngConfig().markSaved(),
  flushCache: (payload) => flushSettingsCacheAndCleanupEntryCa(payload),
  getStatus: () => invoke<{ reachable: boolean }>("get_status"),
  launchTng: (configJson: string, rvsUrl: string, rvsApiKey: string) =>
    invoke("launch_tng", { configJson, rvsUrl, rvsApiKey }),
  showError: (text: string) => message.error(text),
});

async function goTo(target: View) {
  if (view.value === "settings" || view.value === "remote-attestation") {
    await committer.commit();
  }
  view.value = target;
}

provide("navigate", goTo);

onMounted(async () => {
  // 关闭监听先注册：设置 bootstrap 未完成时也能 flush 当前默认/已恢复状态。
  unlistenClose = await getCurrentWindow().onCloseRequested(async (event) => {
    // 阻止默认关闭，等后端原子写入完成；失败也继续关闭。
    event.preventDefault();
    // A blur-triggered commit may still be running: wait for it so two writes cannot
    // interleave.
    await committer.waitForIdle();
    const { serializeCurrent, currentRvsUrl, currentRvsApiKey } = useTngConfig();
    const { apiKey } = useInferenceConfig();
    const { cacheSaltSnapshot } = useCacheSaltConfig();
    const { traceRecheckSnapshot } = useTraceRecheckConfig();
    const { schedule } = useAttestationSchedule();
    await flushSettingsAndClose(
      buildSettingsCacheSnapshot(
        serializeCurrent(),
        apiKey.value,
        currentRvsUrl(),
        currentRvsApiKey(),
        cacheSaltSnapshot(),
        traceRecheckSnapshot(),
        schedule.value,
      ),
      flushSettingsCacheAndCleanupEntryCa,
      async () => {
        try {
          await invoke("flush_call_log");
        } catch {
          /* 日志不可用时仍允许关闭。 */
        }
        await getCurrentWindow().destroy();
      },
    );
  });

  // Commit on window blur as well: switching to another app must not leave the settings
  // unflushed.
  // Skip it before settings restore completes: memory still holds defaults and flushing
  // would overwrite the user's settings.
  unlistenFocus = await getCurrentWindow().onFocusChanged(({ payload: focused }) => {
    if (!focused && settingsReady.value) void committer.commit();
  });

  // 所有视图都必须等待设置初始化完成，避免用户先进入设置看到默认值。
  await bootstrapSettings(loadSettingsCache, {
    initialize: useTngConfig().initialize,
    initializeRvsApiKey: useTngConfig().initializeRvsApiKey,
    initializeApiKey: useInferenceConfig().initializeApiKey,
    initializeCacheSalt: useCacheSaltConfig().initializeCacheSalt,
    initializeTraceRecheck: useTraceRecheckConfig().initializeTraceRecheck,
    initializeAttestationSchedule: useAttestationSchedule().apply,
  });
  settingsReady.value = true;
  // 定期对比在设置恢复后启动：只按已恢复的配置排期，不补跑错过的时点。
  useAttestationSchedule().start();

  pollRuntime();
  runtimeTimer = window.setInterval(pollRuntime, 2000);
});
onBeforeUnmount(() => {
  unlistenClose?.();
  unlistenFocus?.();
  useAttestationSchedule().stop();
  if (runtimeTimer) window.clearInterval(runtimeTimer);
});
</script>

<template>
  <a-config-provider :theme="themeConfig">
    <div
      v-if="!settingsReady"
      class="h-screen flex items-center justify-center"
      style="color: var(--text-secondary)"
      @dragover.prevent
      @drop.prevent
    >
      正在初始化设置…
    </div>
    <a-layout
      v-else
      class="h-screen"
      style="background: var(--bg-layout)"
      @dragover.prevent
      @drop.prevent
    >
      <a-layout-sider :width="196" theme="light" class="sidebar">
        <div class="brand">
          <div class="brand-row">
            <div class="brand-mark"><SafetyCertificateOutlined /></div>
            <div class="brand-title">密态推理客户端</div>
          </div>
          <div class="brand-subtitle">Trusted Network Gateway</div>
        </div>
        <div class="sidebar-menu">
          <a-button
            v-for="item in menuItems"
            :key="item.key"
            :type="view === item.key ? 'primary' : 'text'"
            @click="goTo(item.key as View)"
          >
            <component :is="item.icon" aria-hidden="true" />
            <span class="sidebar-menu-label">{{ item.label }}</span>
          </a-button>
        </div>
        <div class="sidebar-bottom">
          <div class="runtime-mini">
            <a-badge :status="runtimeStatus.running ? 'success' : 'default'" />
            <div>
              <strong>{{ runtimeStatus.statusLabel }}</strong>
              <div style="color: var(--text-secondary); font-size: 12px">本地进程状态</div>
            </div>
          </div>
        </div>
      </a-layout-sider>
      <a-layout style="background: var(--bg-layout)">
        <a-layout-content class="workspace-content overflow-auto">
          <KeepAlive include="InferenceView">
            <component
              :is="activeView"
              v-bind="view === 'certificates' ? { tngRunning: runtimeStatus.running } : {}"
            />
          </KeepAlive>
        </a-layout-content>
      </a-layout>
    </a-layout>
  </a-config-provider>
</template>
