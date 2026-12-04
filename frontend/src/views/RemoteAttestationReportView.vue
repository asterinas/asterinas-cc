<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { Button as AButton, Modal as AModal } from "ant-design-vue";
import {
  ArrowRightOutlined,
  ClockCircleOutlined,
  ExclamationCircleOutlined,
  ReloadOutlined,
} from "@ant-design/icons-vue";
import RemoteReportExportAction from "../components/RemoteReportExportAction.vue";
import { hasServerAttestation } from "../ingressState";
import { getStatus } from "../tauri";

const baselineFields = [
  "BIOS 版本",
  "OS 版本",
  "GPU 驱动版本",
  "CUDA 版本",
  "推理引擎版本",
  "模型版本",
  "GPU 型号",
];

type Panel = "schedule" | "baseline" | "import" | "snapshot";
const activeTab = ref<"latest" | "history">("latest");
const panel = ref<Panel>();
const snapshot = ref<unknown>();
const openedSnapshot = ref<unknown>();
const scheduleMode = ref<"interval" | "daily">("interval");
const scheduleInterval = ref("30");
const importMode = ref<"file" | "url">("file");
const loading = ref(false);
const snapshotError = ref(false);

const snapshotText = computed(() => JSON.stringify(openedSnapshot.value, null, 2));
const panelTitle = computed(() => {
  if (panel.value === "schedule") return "对比设置";
  if (panel.value === "baseline") return "基线管理";
  if (panel.value === "import") return "导入新基线";
  return "TNG 证明快照";
});
const snapshotStatus = computed(() => {
  if (loading.value) return "正在读取 TNG 证明快照…";
  if (snapshotError.value) return "无法读取 TNG 证明快照";
  if (snapshot.value !== undefined) return "已获取 TNG 证明快照";
  return "尚未获取 TNG 证明快照";
});

async function refreshSnapshot() {
  if (loading.value) return;
  loading.value = true;
  snapshotError.value = false;
  try {
    const status = await getStatus();
    snapshot.value = hasServerAttestation(status.ingress_keys) ? status.ingress_keys : undefined;
    snapshotError.value = snapshot.value === undefined && Boolean(status.ingress_keys_error);
  } catch {
    snapshot.value = undefined;
    snapshotError.value = true;
  } finally {
    loading.value = false;
  }
}

function viewSnapshot() {
  openedSnapshot.value = snapshot.value;
  panel.value = "snapshot";
}

function closePanel() {
  panel.value = undefined;
  openedSnapshot.value = undefined;
  scheduleMode.value = "interval";
  scheduleInterval.value = "30";
  importMode.value = "file";
}

onMounted(refreshSnapshot);
</script>

<template>
  <div class="report-view">
    <header class="page-heading">
      <div>
        <h1>远程证明报告</h1>
        <p>查看远程证明结果、基线与历史记录。</p>
      </div>
      <a-button type="primary" disabled data-test="compare-now">
        <template #icon><ReloadOutlined aria-hidden="true" /></template>
        立即对比
      </a-button>
    </header>

    <section class="report-workspace" aria-label="远程证明报告工作区">
      <section class="settings-row" aria-label="执行设置">
        <span class="schedule-status"
          ><ClockCircleOutlined aria-hidden="true" /> 定期对比未开启</span
        >
        <span>执行频率 —</span>
        <span>下次执行 —</span>
        <span class="schedule-divider" aria-hidden="true"></span>
        <span>目标环境 —</span>
        <div class="report-actions">
          <button class="report-link" type="button" @click="panel = 'schedule'">对比设置</button>
          <button class="report-link" type="button" @click="panel = 'baseline'">基线管理</button>
        </div>
      </section>

      <section class="baseline-card" aria-labelledby="active-baseline-title">
        <div class="baseline-heading">
          <h2 id="active-baseline-title">当前启用基线</h2>
          <span>尚未启用基线</span>
        </div>
        <dl class="baseline-fields">
          <div v-for="field in baselineFields" :key="field" data-test="baseline-field">
            <dt>{{ field }}</dt>
            <dd>—</dd>
          </div>
        </dl>
      </section>

      <div class="report-tabs" role="group" aria-label="对比记录">
        <button type="button" :aria-pressed="activeTab === 'latest'" @click="activeTab = 'latest'">
          最新对比
        </button>
        <button
          type="button"
          data-test="report-history"
          :aria-pressed="activeTab === 'history'"
          @click="activeTab = 'history'"
        >
          历史记录
        </button>
      </div>

      <section v-if="activeTab === 'latest'" aria-label="最新对比">
        <div class="result-summary">
          <span class="result-symbol"><ExclamationCircleOutlined aria-hidden="true" /></span>
          <div>
            <h2>本次对比未完成</h2>
            <p>展示版本和 GPU 型号的基线值与报告值，共七项。</p>
          </div>
          <dl class="result-meta">
            <div>
              <dt>核验模式</dt>
              <dd>—</dd>
            </div>
            <div>
              <dt>对比时间</dt>
              <dd>—</dd>
            </div>
            <div>
              <dt>触发方式</dt>
              <dd>—</dd>
            </div>
            <div>
              <dt>记录标识</dt>
              <dd>—</dd>
            </div>
          </dl>
        </div>
        <p class="result-note">基线导入和 EAR 核验待接入。</p>

        <div class="report-sources">
          <div class="report-source">
            <h3>本次使用基线</h3>
            <p>尚无对比结果</p>
            <small>当次基线版本 —</small>
          </div>
          <ArrowRightOutlined class="source-arrow" aria-hidden="true" />
          <div class="report-source report-source-ear">
            <div class="report-source-heading">
              <h3>远程证明报告</h3>
              <button type="button" class="report-link" disabled>查看 EAR 报告</button>
            </div>
            <p>尚无 EAR 报告</p>
            <small>报告对象 — · 报告签发时间 — · 报告引用 —</small>
          </div>
          <div class="snapshot-row">
            <div>
              <h3>本机 TNG 证明快照</h3>
              <p role="status">{{ snapshotStatus }}</p>
            </div>
            <div class="report-actions">
              <a-button :loading="loading" @click="refreshSnapshot">刷新快照</a-button>
              <a-button
                :disabled="snapshot === undefined"
                data-test="view-snapshot"
                @click="viewSnapshot"
                >查看快照</a-button
              >
            </div>
          </div>
        </div>

        <table class="report-table comparison-table" aria-label="基线比较明细">
          <thead>
            <tr>
              <th scope="col">对比项</th>
              <th scope="col">基线值</th>
              <th scope="col">指标值</th>
              <th scope="col">结果</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="field in baselineFields" :key="field">
              <th scope="row">{{ field }}</th>
              <td>—</td>
              <td>未获取</td>
              <td><span class="neutral-status">待对比</span></td>
            </tr>
          </tbody>
        </table>
      </section>

      <section v-else class="report-history" aria-label="历史记录">
        <h2>对比记录</h2>
        <table class="report-table" aria-label="历史记录">
          <thead>
            <tr>
              <th scope="col">对比时间</th>
              <th scope="col">核验模式</th>
              <th scope="col">触发方式</th>
              <th scope="col">基线版本</th>
              <th scope="col">结果</th>
              <th scope="col">操作</th>
            </tr>
          </thead>
          <tbody>
            <tr>
              <td colspan="6" class="history-empty">暂无对比记录</td>
            </tr>
          </tbody>
        </table>
      </section>
    </section>

    <a-modal
      :open="panel !== undefined"
      :title="panelTitle"
      :get-container="false"
      :width="panel === 'snapshot' ? 940 : 570"
      wrap-class-name="report-modal"
      @cancel="closePanel"
    >
      <template v-if="panel === 'snapshot'">
        <p class="panel-note">本机 TNG 缓存的原始 JSON。</p>
        <pre class="snapshot-text" data-test="snapshot-text" tabindex="0">{{ snapshotText }}</pre>
      </template>
      <template v-else-if="panel === 'schedule'">
        <label class="form-check"><input type="checkbox" disabled /> 启用定期对比</label>
        <label class="form-field">
          执行方式
          <select v-model="scheduleMode">
            <option value="interval">按时间间隔</option>
            <option value="daily">每天固定时间一次</option>
          </select>
        </label>
        <template v-if="scheduleMode === 'interval'">
          <label class="form-field">
            对比频率
            <select v-model="scheduleInterval">
              <option value="15">每 15 分钟</option>
              <option value="30">每 30 分钟</option>
              <option value="60">每 1 小时</option>
              <option value="custom">自定义</option>
            </select>
          </label>
          <label v-if="scheduleInterval === 'custom'" class="form-field">
            间隔（分钟）
            <input type="number" min="1" disabled />
          </label>
        </template>
        <label v-else class="form-field">
          每天执行时间
          <input type="time" disabled />
        </label>
        <dl class="schedule-context">
          <div>
            <dt>核验模式</dt>
            <dd>—</dd>
          </div>
          <div>
            <dt>启用基线</dt>
            <dd>尚未启用基线</dd>
          </div>
        </dl>
        <p class="panel-note">定期对比待接入。</p>
      </template>
      <template v-else-if="panel === 'baseline'">
        <div class="baseline-management">
          <h3>当前启用基线</h3>
          <p>尚未启用基线</p>
        </div>
        <table class="report-table" aria-label="基线版本">
          <thead>
            <tr>
              <th scope="col">基线名称</th>
              <th scope="col">版本</th>
              <th scope="col">导入时间</th>
            </tr>
          </thead>
          <tbody>
            <tr>
              <td colspan="3" class="history-empty">暂无基线版本</td>
            </tr>
          </tbody>
        </table>
        <p class="panel-note">CoRIM 文件与链接导入待接入。</p>
      </template>
      <template v-else-if="panel === 'import'">
        <label class="form-field">基线名称<input type="text" disabled /></label>
        <div class="import-tabs" role="group" aria-label="基线导入方式">
          <button type="button" :aria-pressed="importMode === 'file'" @click="importMode = 'file'">
            手动上传
          </button>
          <button type="button" :aria-pressed="importMode === 'url'" @click="importMode = 'url'">
            通过链接获取
          </button>
        </div>
        <label v-if="importMode === 'file'" class="form-field">
          CoRIM 文件
          <input type="file" disabled />
        </label>
        <label v-else class="form-field">
          CoRIM 链接
          <input type="url" disabled />
        </label>
        <p class="panel-note">CoRIM 获取和解析待接入。</p>
      </template>
      <template #footer>
        <div class="panel-footer">
          <template v-if="panel === 'snapshot'">
            <remote-report-export-action :report="openedSnapshot" label="导出快照" />
            <a-button @click="closePanel">关闭</a-button>
          </template>
          <template v-else-if="panel === 'schedule'">
            <a-button @click="closePanel">取消</a-button>
            <a-button disabled type="primary">保存设置</a-button>
          </template>
          <template v-else-if="panel === 'baseline'">
            <a-button @click="closePanel">关闭</a-button>
            <a-button type="primary" @click="panel = 'import'">导入新基线</a-button>
          </template>
          <template v-else-if="panel === 'import'">
            <a-button @click="panel = 'baseline'">返回</a-button>
            <a-button disabled type="primary">{{
              importMode === "file" ? "解析预览" : "获取并预览"
            }}</a-button>
          </template>
        </div>
      </template>
    </a-modal>
  </div>
</template>

<style scoped>
.report-view {
  --report-ink: #263c56;
  --report-muted: #667e9d;
  --report-border: #e6edf6;
  --report-blue: #1677ff;
  min-width: 0;
  padding: 12px 14px 14px;
  border: 1px solid #dae6f3;
  border-radius: 13px;
  background: #f5f8fc;
  color: var(--report-ink);
  font:
    13px/1.55 -apple-system,
    BlinkMacSystemFont,
    "Segoe UI",
    "PingFang SC",
    "Microsoft YaHei",
    sans-serif;
}

.page-heading,
.baseline-heading,
.snapshot-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px 15px;
  flex-wrap: wrap;
}

.page-heading {
  margin-bottom: 14px;
}

.page-heading h1 {
  margin: 0;
  font-size: 23px;
  font-weight: 600;
  letter-spacing: 0.5px;
  color: #1e334d;
}

.page-heading p {
  margin: 4px 0 0;
  color: var(--report-muted);
  font-size: 12px;
}

.report-workspace {
  min-width: 0;
  padding: 0 18px 16px;
  border: 1px solid var(--report-border);
  border-radius: 10px;
  background: #fff;
}

.settings-row {
  display: flex;
  align-items: center;
  gap: 9px;
  flex-wrap: wrap;
  padding: 12px 0;
  border-bottom: 1px solid var(--report-border);
  color: var(--report-muted);
  font-size: 11px;
}

.schedule-status {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: #786b54;
}

.schedule-divider {
  width: 1px;
  height: 12px;
  margin: 0 3px;
  background: #dfe7f2;
}

.report-actions {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}

.settings-row .report-actions {
  gap: 13px;
  margin-left: auto;
}

.report-link {
  padding: 2px 0;
  border: 0;
  border-radius: 0;
  background: transparent;
  color: var(--report-blue);
  font: inherit;
  cursor: pointer;
}

.report-link:hover:enabled {
  text-decoration: underline;
}

.report-link:disabled {
  opacity: 0.5;
  cursor: not-allowed;
}

.baseline-card {
  margin-top: 15px;
  padding: 15px 16px;
  border: 1px solid #dce7f4;
  border-radius: 8px;
  background: #f8fbff;
}

.baseline-heading {
  margin-bottom: 13px;
  color: var(--report-muted);
  font-size: 11px;
}

.baseline-heading h2 {
  margin: 0;
  color: #3c5d80;
  font-size: 13px;
  font-weight: 600;
}

.baseline-fields {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 16px;
  margin: 0;
}

.baseline-fields dt,
.result-meta,
.report-source small,
.snapshot-row p {
  color: var(--report-muted);
  font-size: 11px;
}

.baseline-fields dd {
  margin: 3px 0 0;
  color: #335777;
  font-size: 12px;
  font-weight: 500;
  line-height: 1.6;
}

.report-tabs {
  display: flex;
  gap: 18px;
  flex-wrap: wrap;
  margin-top: 15px;
  border-bottom: 1px solid var(--report-border);
}

.report-tabs button {
  padding: 8px 0 10px;
  border: 0;
  border-bottom: 2px solid transparent;
  background: transparent;
  color: var(--report-muted);
  font-weight: 500;
  cursor: pointer;
}

.report-tabs button[aria-pressed="true"] {
  border-bottom-color: var(--report-blue);
  color: var(--report-blue);
}

.result-summary {
  display: flex;
  align-items: center;
  gap: 13px;
  padding: 20px 0 16px;
}

.result-symbol {
  display: grid;
  place-items: center;
  width: 45px;
  height: 45px;
  flex-shrink: 0;
  border-radius: 12px;
  background: #f5f2ec;
  color: #877a62;
  font-size: 23px;
}

.result-summary h2 {
  margin: 0;
  font-size: 20px;
  line-height: 1.4;
  font-weight: 600;
}

.result-summary p {
  margin: 3px 0 0;
  color: var(--report-muted);
  font-size: 12px;
}

.result-meta {
  margin: 0 0 0 auto;
  text-align: right;
  white-space: nowrap;
}

.result-meta div {
  display: flex;
  justify-content: flex-end;
  gap: 6px;
}

.result-meta dd {
  margin: 0;
}

.result-note {
  margin: 0 0 12px;
  padding: 9px 11px;
  border: 1px solid #f1e3c7;
  border-radius: 6px;
  background: #fff8ea;
  color: #845d29;
  font-size: 11px;
}

.report-sources {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 30px minmax(0, 1fr);
  margin-bottom: 17px;
  padding: 12px 14px;
  border: 1px solid #dce9f9;
  border-radius: 8px;
  background: linear-gradient(125deg, #f6faff, #fff);
}

.report-source-heading {
  display: flex;
  align-items: baseline;
  gap: 6px;
  flex-wrap: wrap;
  font-size: 11px;
}

.report-source h3,
.baseline-management h3 {
  margin: 0;
  color: #567ca7;
  font-size: 11px;
  font-weight: 400;
}

.report-source p,
.baseline-management p {
  margin: 5px 0;
  color: #3f648f;
  font-weight: 500;
}

.source-arrow {
  place-self: center;
  color: #9cb8d7;
}

.snapshot-row {
  grid-column: 1 / -1;
  margin-top: 12px;
  padding-top: 10px;
  border-top: 1px solid var(--report-border);
}

.snapshot-row h3 {
  margin: 0;
  color: #3f648f;
  font-size: 12px;
  font-weight: 500;
}

.snapshot-row p {
  margin: 3px 0 0;
}

.neutral-status {
  display: inline-block;
  padding: 1px 6px;
  border-radius: 4px;
  background: #f4f1ea;
  color: #75684f;
  font-size: 10px;
  line-height: 17px;
}

.report-history {
  padding-top: 16px;
}

.report-history h2 {
  margin: 0 0 9px;
  font-size: 12px;
  font-weight: 500;
}

.report-table {
  width: 100%;
  border-collapse: collapse;
  table-layout: fixed;
  font-size: 12px;
}

.report-table th,
.report-table td {
  padding: 12px 11px;
  border-bottom: 1px solid #edf1f7;
  text-align: left;
  overflow-wrap: anywhere;
}

.report-table thead th {
  padding: 10px 11px;
  border-block: 1px solid var(--report-border);
  background: #f6f8fc;
  color: var(--report-muted);
  font-size: 11px;
  font-weight: 500;
}

.comparison-table thead th:first-child {
  width: 23%;
}
.comparison-table thead th:nth-child(2),
.comparison-table thead th:nth-child(3) {
  width: 29%;
}

.report-table tbody th {
  color: #506d90;
  font-weight: 500;
}

.report-table td {
  color: var(--report-muted);
}

.report-table .history-empty {
  padding: 35px 15px;
  text-align: center;
}

.report-view :deep(.ant-btn),
.import-tabs button {
  padding: 6px 11px;
  height: auto;
  border: 1px solid #d7e3f1;
  border-radius: 6px;
  color: #526d8e;
  background: #fff;
  font: inherit;
  line-height: 20px;
  box-shadow: none;
}

.snapshot-row :deep(.ant-btn) {
  padding: 3px 9px;
  font-size: 11px;
}

.report-view :deep(.ant-btn:not(.ant-btn-primary):enabled:hover) {
  border-color: #91bbf5;
  background: #f7fbff;
  color: var(--report-blue);
}

.report-view :deep(.ant-btn-primary) {
  border-color: var(--report-blue);
  background: var(--report-blue);
  color: #fff;
  box-shadow: 0 3px 7px #1677ff18;
}

.report-view :deep(.ant-btn-primary:enabled:hover) {
  border-color: #4096ff;
  background: #4096ff;
  color: #fff;
}

.report-view :deep(.ant-btn:disabled) {
  opacity: 0.4;
}

.report-view :deep(.ant-modal-mask) {
  background: #29435b42;
  backdrop-filter: blur(2px);
}

.report-view :deep(.report-modal .ant-modal) {
  top: 35px;
}

.report-view :deep(.report-modal .ant-modal-content) {
  padding: 0;
  border: 1px solid #dce7f4;
  border-radius: 11px;
  box-shadow: 0 20px 70px #27476632;
  overflow: hidden;
  color: var(--report-ink);
  font: inherit;
}

.report-view :deep(.report-modal .ant-modal-header) {
  margin: 0;
  padding: 16px 58px 16px 21px;
  border-bottom: 1px solid var(--report-border);
}

.report-view :deep(.report-modal .ant-modal-title) {
  color: var(--report-ink);
  font-size: 17px;
  font-weight: 600;
  line-height: 29px;
}

.report-view :deep(.report-modal .ant-modal-close) {
  top: 16px;
  inset-inline-end: 21px;
  width: 29px;
  height: 29px;
  border: 1px solid #d7e3f1;
  border-radius: 6px;
  color: #526d8e;
}

.report-view :deep(.report-modal .ant-modal-body) {
  padding: 18px 21px;
}

.report-view :deep(.report-modal .ant-modal-footer) {
  margin: 0;
  padding: 13px 21px;
  border-top: 1px solid var(--report-border);
  background: #fcfdff;
}

.panel-footer {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  flex-wrap: wrap;
}

.report-view :deep(.report-modal .ant-modal-footer .ant-btn + .ant-btn) {
  margin-inline-start: 0;
}

.panel-note {
  margin: 14px 0 0;
  padding: 10px 12px;
  border-radius: 6px;
  background: #f5f9ff;
  color: var(--report-muted);
  font-size: 11px;
}

.panel-note:first-child {
  margin: 0 0 12px;
}

.snapshot-text {
  min-height: 180px;
  max-height: min(56vh, 520px);
  margin: 0;
  padding: 14px;
  overflow: auto;
  white-space: pre;
  border: 1px solid #d6e2f0;
  border-radius: 6px;
  background: #f8fbff;
  color: #334f6e;
  font:
    12px/1.65 ui-monospace,
    SFMono-Regular,
    Consolas,
    monospace;
}

.snapshot-text:focus-visible {
  outline: 2px solid #a7cbff;
  outline-offset: 1px;
}

.form-check,
.form-field {
  display: flex;
  gap: 6px;
  margin-bottom: 17px;
  color: #4b6687;
  font-size: 12px;
  font-weight: 500;
}

.form-check {
  align-items: center;
}

.form-field {
  flex-direction: column;
}

.form-field select,
.form-field input {
  min-width: 0;
  min-height: 34px;
  padding: 4px 8px;
  border: 1px solid #d7e3f1;
  border-radius: 5px;
  background: #fff;
  color: #4b6687;
  font: inherit;
}

.form-field input:disabled {
  background: #f6f9fd;
}

.schedule-context {
  margin: 0;
  font-size: 12px;
}

.schedule-context div {
  display: grid;
  grid-template-columns: 110px minmax(0, 1fr);
  gap: 12px;
  padding: 9px 0;
  border-bottom: 1px solid #edf2f8;
}

.schedule-context dt {
  color: var(--report-muted);
}

.schedule-context dd {
  margin: 0;
}

.baseline-management {
  margin-bottom: 16px;
}

.import-tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
  margin-bottom: 10px;
  padding: 0 0 10px;
  border-bottom: 1px solid #e0eaf6;
}

.import-tabs button {
  border-color: transparent;
  background: transparent;
  cursor: pointer;
}

.import-tabs button[aria-pressed="true"] {
  border-color: #cfe2ff;
  background: #edf5ff;
  color: var(--report-blue);
}

@media (max-width: 900px) {
  .baseline-fields {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}

@media (max-width: 650px) {
  .report-view {
    padding: 9px;
  }
  .report-workspace {
    padding: 0 11px 13px;
  }
  .result-summary {
    flex-wrap: wrap;
  }
  .result-meta {
    display: flex;
    width: 100%;
    margin-left: 0;
    gap: 9px;
    flex-wrap: wrap;
  }
}

@media (max-width: 540px) {
  .report-sources {
    grid-template-columns: minmax(0, 1fr);
  }
  .source-arrow {
    display: none;
  }
  .report-source-ear {
    margin-top: 8px;
    padding-top: 9px;
    border-top: 1px solid var(--report-border);
  }
}
</style>
