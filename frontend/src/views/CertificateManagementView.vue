<script setup lang="ts">
import { computed, nextTick, onMounted, ref, shallowRef } from "vue";

import {
  getCertificateContent,
  listCertificates,
  prepareCertificate,
  removeCertificate,
  saveCertificate,
  type CertificateDraft,
  type CertificateSummary,
} from "../certificates";

defineProps<{ tngRunning?: boolean }>();

const records = ref<CertificateSummary[]>([]);
const loading = ref(true);
const listError = ref("");
const notice = ref("");
const damaged = ref("");
const dialog = ref<HTMLDialogElement>();
const fileInput = ref<HTMLInputElement>();
const panel = ref<"import" | "detail" | "remove">();
const draft = shallowRef<CertificateDraft>();
const selected = ref<CertificateSummary>();
const content = shallowRef<Awaited<ReturnType<typeof getCertificateContent>>>();
const reading = ref(false);
const saving = ref(false);
const error = ref("");
const canImport = computed(
  () => !loading.value && !listError.value && !saving.value && records.value.length === 0,
);
let operation = 0;

onMounted(async () => {
  try {
    records.value = await listCertificates();
  } catch (cause) {
    const message = describeError(cause, "无法读取本地证书，请重新打开页面。");
    if (cause && typeof cause === "object" && "code" in cause && cause.code === "damaged") {
      damaged.value = message;
    } else {
      listError.value = message;
    }
  } finally {
    loading.value = false;
  }
});

function describeError(cause: unknown, fallback: string) {
  if (cause instanceof DOMException) {
    if (cause.name === "QuotaExceededError") return "本地存储空间不足，请释放空间后重试。";
    if (cause.name === "NotReadableError") return "无法读取所选文件，请检查文件权限后重试。";
    return fallback;
  }
  return cause instanceof Error ? cause.message : fallback;
}

function formatDate(value: number) {
  return new Date(value).toLocaleString("zh-CN", { hour12: false });
}

function formatSize(bytes: number) {
  return bytes < 1024 ? bytes + " B" : (bytes / 1024).toFixed(1) + " KiB";
}

async function openDialog(kind: "import" | "detail" | "remove") {
  if (kind === "import" && !canImport.value) return;
  notice.value = "";
  panel.value = kind;
  await nextTick();
  dialog.value?.showModal();
}

function closeDialog() {
  if (saving.value) return;
  operation++;
  dialog.value?.close();
  panel.value = undefined;
  draft.value = undefined;
  selected.value = undefined;
  content.value = undefined;
  reading.value = false;
  error.value = "";
}

async function selectFile(event: Event) {
  const input = event.currentTarget as HTMLInputElement;
  const file = input.files?.[0];
  input.value = "";
  if (file) await prepareFile(file);
}

async function dropFile(event: DragEvent) {
  if (panel.value !== "import" || !canImport.value || reading.value) return;
  const files = event.dataTransfer?.files;
  if (!files?.length) return;
  if (files.length !== 1) {
    draft.value = undefined;
    error.value = "请一次拖入一个文件。";
    return;
  }
  await prepareFile(files[0]!);
}

async function prepareFile(file: File) {
  if (!canImport.value || reading.value) return;
  const current = ++operation;
  draft.value = undefined;
  error.value = "";
  if (!file.name.toLowerCase().endsWith(".pem")) {
    error.value = "仅支持 .pem 格式的证书文件。";
    return;
  }
  reading.value = true;
  try {
    const prepared = await prepareCertificate(file);
    if (current === operation) draft.value = prepared;
  } catch (cause) {
    if (current === operation) error.value = describeError(cause, "读取失败，请重新选择证书文件。");
  } finally {
    if (current === operation) reading.value = false;
  }
}

async function importCertificate() {
  if (!canImport.value || !draft.value || reading.value) return;
  saving.value = true;
  error.value = "";
  try {
    const saved = await saveCertificate(draft.value);
    records.value = [saved, ...records.value.filter((record) => record.id !== saved.id)];
  } catch (cause) {
    error.value = describeError(cause, "证书保存失败，请检查本地存储后重试。");
    return;
  } finally {
    saving.value = false;
  }
  closeDialog();
  damaged.value = "";
  notice.value = "证书已导入。";
}

async function openDetail(record: CertificateSummary) {
  const current = ++operation;
  selected.value = record;
  void openDialog("detail");
  try {
    const loaded = await getCertificateContent(record.id);
    if (current === operation) content.value = loaded;
  } catch (cause) {
    if (current === operation)
      error.value = describeError(cause, "无法读取证书内容，请重新打开详情。");
  }
}

function openRemove(record: CertificateSummary) {
  selected.value = record;
  void openDialog("remove");
}

async function confirmRemove() {
  if (saving.value || !selected.value) return;
  const { id } = selected.value;
  saving.value = true;
  error.value = "";
  try {
    await removeCertificate(id);
    records.value = records.value.filter((record) => record.id !== id);
  } catch (cause) {
    error.value = describeError(cause, "移除证书失败，请重试。");
    return;
  } finally {
    saving.value = false;
  }
  closeDialog();
  notice.value = "证书已移除。";
}

function copyContent(event: ClipboardEvent) {
  const field = event.currentTarget as HTMLTextAreaElement;
  // Textarea display normalizes line endings. Preserve the original when copying the full text.
  if (
    content.value &&
    event.clipboardData &&
    field.selectionStart === 0 &&
    field.selectionEnd === field.value.length
  ) {
    event.clipboardData.setData("text/plain", content.value.text);
    event.preventDefault();
  }
}
</script>

<template>
  <article class="certificate-page">
    <!-- Lucide icon paths (ISC). -->
    <svg class="icon-definitions" aria-hidden="true">
      <defs>
        <symbol id="certificate-icon-file" viewBox="0 0 24 24">
          <path
            d="M14 2v5a1 1 0 0 0 1 1h5M4 12v6m0-4h2M9.65 22H18a2 2 0 0 0 2-2V8a2.4 2.4 0 0 0-.706-1.706l-3.588-3.588A2.4 2.4 0 0 0 14 2H6a2 2 0 0 0-2 2v4"
          />
          <circle cx="4" cy="20" r="2" />
        </symbol>
        <symbol id="certificate-icon-upload" viewBox="0 0 24 24">
          <path d="M12 3v12m5-7-5-5-5 5M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4" />
        </symbol>
      </defs>
    </svg>
    <header class="page-heading">
      <div>
        <h1>证书管理</h1>
        <p>每个客户端可导入一份证书文件。</p>
      </div>
      <button
        class="primary"
        type="button"
        data-test="import-certificate"
        :disabled="!canImport"
        @click="openDialog('import')"
      >
        <svg class="icon" aria-hidden="true"><use href="#certificate-icon-upload" /></svg>导入证书
      </button>
    </header>

    <p v-if="damaged" class="notice error" role="alert">{{ damaged }}</p>
    <p v-if="notice" class="notice" role="status">
      {{ notice }}{{ tngRunning ? "请手动重启 TNG 使变更生效。" : "变更将在下次启动 TNG 时生效。" }}
    </p>
    <section class="certificate-list" aria-label="证书列表">
      <div class="list-heading">
        <strong
          >证书列表 <span class="count">{{ records.length }}</span></strong
        >
        <small>点击“详情”查看证书全文</small>
      </div>
      <div class="table-wrap">
        <table aria-label="已导入的证书">
          <thead>
            <tr>
              <th scope="col">证书文件</th>
              <th scope="col">文件格式</th>
              <th scope="col">导入时间</th>
              <th scope="col">状态</th>
              <th scope="col">操作</th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="record in records" :key="record.id">
              <td>
                <span class="file-name">
                  <svg class="icon" aria-hidden="true"><use href="#certificate-icon-file" /></svg>
                  <strong>{{ record.name }}</strong>
                </span>
              </td>
              <td>{{ record.format }}</td>
              <td>{{ formatDate(record.importedAt) }}</td>
              <td><span class="imported">已导入</span></td>
              <td>
                <div class="certificate-actions">
                  <button
                    class="text-button"
                    type="button"
                    data-test="certificate-detail"
                    :aria-label="'详情：' + record.name"
                    @click="openDetail(record)"
                  >
                    详情
                  </button>
                  <button
                    class="text-button"
                    type="button"
                    data-test="remove-certificate"
                    :aria-label="'移除：' + record.name"
                    @click="openRemove(record)"
                  >
                    移除
                  </button>
                </div>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
      <div v-if="loading" class="empty" role="status">正在读取证书列表…</div>
      <div v-else-if="listError" class="empty error" role="alert">{{ listError }}</div>
      <div v-else-if="records.length === 0" class="empty">
        <span class="empty-icon">
          <svg class="icon" aria-hidden="true"><use href="#certificate-icon-file" /></svg>
        </span>
        <strong>{{ damaged ? "证书待修复" : "暂无证书" }}</strong>
        <p>点击右上角“导入证书”，选择本地证书文件。</p>
      </div>
    </section>
    <p class="storage-note">
      证书仅保存在此设备。开启远程证明时，导入或移除证书在下次启动 TNG 后生效。
    </p>

    <dialog
      v-if="panel"
      ref="dialog"
      aria-labelledby="certificate-dialog-title"
      @cancel.prevent="closeDialog"
    >
      <header class="dialog-heading">
        <h2 id="certificate-dialog-title">
          {{ panel === "import" ? "导入证书" : panel === "remove" ? "移除证书" : "证书详情" }}
        </h2>
        <button
          class="close-button"
          type="button"
          aria-label="关闭证书窗口"
          :disabled="saving"
          @click="closeDialog"
        >
          <svg class="icon" viewBox="0 0 24 24" aria-hidden="true">
            <path d="m18 6-12 12M6 6l12 12" />
          </svg>
        </button>
      </header>
      <form
        v-if="panel === 'import'"
        data-test="save-certificate"
        @submit.prevent="importCertificate"
      >
        <div class="dialog-body">
          <label class="form-label" for="certificate-file">证书文件</label>
          <input
            id="certificate-file"
            ref="fileInput"
            type="file"
            accept=".pem"
            hidden
            @change="selectFile"
          />
          <button
            class="file-picker"
            type="button"
            :disabled="reading || saving"
            @click="fileInput?.click()"
            @dragover.prevent
            @drop.prevent="dropFile"
          >
            <svg class="icon" aria-hidden="true"><use href="#certificate-icon-upload" /></svg>
            <strong>{{
              reading
                ? "正在读取证书文件…"
                : draft
                  ? "重新选择或拖入证书文件"
                  : "点击选择或拖入证书文件"
            }}</strong>
            <small>仅支持 PEM 文件，单个文件不超过 1 MiB</small>
          </button>
          <div v-if="draft" class="selected-file">
            <svg class="icon" aria-hidden="true"><use href="#certificate-icon-file" /></svg>
            <div>
              <strong>{{ draft.name }}</strong>
              <small>{{ draft.format }} · {{ formatSize(draft.size) }}</small>
            </div>
          </div>
          <p v-if="error" class="error" role="alert">{{ error }}</p>
        </div>
        <footer class="dialog-footer">
          <button type="button" data-test="cancel-import" :disabled="saving" @click="closeDialog">
            取消
          </button>
          <button class="primary" type="submit" :disabled="!draft || reading || saving">
            {{ saving ? "正在导入…" : "导入" }}
          </button>
        </footer>
      </form>
      <form
        v-else-if="panel === 'remove' && selected"
        data-test="confirm-remove-certificate"
        @submit.prevent="confirmRemove"
      >
        <div class="dialog-body">
          <p>移除「{{ selected.name }}」？这会删除客户端保存的副本。移除后可重新导入。</p>
          <p v-if="error" class="error" role="alert">{{ error }}</p>
        </div>
        <footer class="dialog-footer">
          <button type="button" :disabled="saving" @click="closeDialog">取消</button>
          <button class="primary" type="submit" :disabled="saving">
            {{ saving ? "正在移除…" : "移除" }}
          </button>
        </footer>
      </form>
      <template v-else-if="selected">
        <div class="dialog-body">
          <dl class="detail-meta">
            <div>
              <dt>证书文件</dt>
              <dd>{{ selected.name }}</dd>
            </div>
            <div>
              <dt>文件格式</dt>
              <dd>{{ selected.format }}</dd>
            </div>
            <div>
              <dt>导入时间</dt>
              <dd>{{ formatDate(selected.importedAt) }}</dd>
            </div>
          </dl>
          <template v-if="content">
            <label class="form-label" for="certificate-text">证书内容</label>
            <textarea
              id="certificate-text"
              :value="content.text"
              readonly
              spellcheck="false"
              wrap="off"
              @copy="copyContent"
            ></textarea>
            <p v-if="content.encoding === 'pem'" class="encoding-note">
              DER 文件以 PEM 文本形式展示证书内容。
            </p>
            <p v-if="content.encoding === 'base64'" class="encoding-note">
              二进制文件以 Base64 文本展示原始内容。
            </p>
          </template>
          <p v-else-if="error" class="error" role="alert">{{ error }}</p>
          <p v-else role="status">正在读取证书内容…</p>
        </div>
        <footer class="dialog-footer">
          <button type="button" @click="closeDialog">关闭</button>
        </footer>
      </template>
    </dialog>
  </article>
</template>

<style scoped>
.certificate-page {
  --cert-blue: #287cf5;
  --cert-text: #355578;
  --cert-muted: #8b9fb8;
  --cert-border: #e1eaf5;
  --cert-soft: #f6f9fe;
  min-height: 650px;
  padding: 19px;
  border: 1px solid #dfe9f5;
  border-radius: 10px;
  background: #fff;
  box-shadow: 0 4px 12px #38629806;
  color: var(--cert-text);
  font:
    13px/1.6 -apple-system,
    BlinkMacSystemFont,
    "Segoe UI",
    "PingFang SC",
    "Microsoft YaHei",
    sans-serif;
}

h1,
h2,
p,
dl,
dd {
  margin: 0;
}

.icon-definitions {
  position: absolute;
  width: 0;
  height: 0;
  overflow: hidden;
}
.icon {
  width: 16px;
  height: 16px;
  flex: none;
  fill: none;
  stroke: currentColor;
  stroke-width: 2;
  stroke-linecap: round;
  stroke-linejoin: round;
}

button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  padding: 6px 12px;
  border: 1px solid #d6e3f4;
  border-radius: 6px;
  background: #fff;
  color: #507baa;
  font: inherit;
  line-height: 20px;
  white-space: nowrap;
  cursor: pointer;
}

button:hover:not(:disabled) {
  border-color: #82b6f6;
  color: var(--cert-blue);
  background: #f7fbff;
}
button:focus-visible,
textarea:focus-visible {
  outline: 2px solid #79aff6;
  outline-offset: 3px;
}
button:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}
.primary:disabled {
  color: #77818d;
  background: #f2f3f5;
  border-color: #dbe0e6;
  opacity: 1;
}
button.primary {
  background: var(--cert-blue);
  border-color: var(--cert-blue);
  color: #fff;
  box-shadow: 0 3px 8px #287cf51c;
}
button.primary:hover:not(:disabled) {
  background: #4591fa;
  color: #fff;
}

.page-heading,
.list-heading,
.dialog-heading {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}
.page-heading {
  gap: 15px;
  margin-bottom: 19px;
}
.page-heading h1 {
  color: #29435f;
  font-size: 22px;
  font-weight: 600;
}
.page-heading p {
  margin-top: 4px;
  color: var(--cert-muted);
  font-size: 13px;
}
.notice {
  margin-bottom: 14px;
  padding: 9px 13px;
  border: 1px solid #cbe7da;
  border-radius: 6px;
  background: #f2fbf6;
  color: #398568;
  font-size: 13px;
}
.notice.error {
  border-color: #f0d5d9;
  background: #fff5f5;
  color: #b85966;
}

.certificate-list {
  border: 1px solid var(--cert-border);
  border-radius: 8px;
  overflow: hidden;
}
.list-heading {
  padding: 15px 16px;
  border-bottom: 1px solid var(--cert-border);
}
.list-heading strong {
  font-size: 14px;
  font-weight: 600;
}
.count {
  margin-left: 6px;
  padding: 1px 7px;
  border-radius: 8px;
  color: #7195c2;
  background: #eef5ff;
  font-size: 12px;
  font-weight: 500;
}
.list-heading small {
  color: var(--cert-muted);
  font-size: 12px;
}
.table-wrap {
  overflow-x: auto;
}
table {
  width: 100%;
  table-layout: fixed;
  border-collapse: collapse;
  text-align: left;
  font-size: 13px;
  white-space: normal;
}
th {
  border-bottom: 1px solid var(--cert-border);
  padding: 12px 16px;
  background: var(--cert-soft);
  color: #829ab8;
  font-size: 12px;
  font-weight: 500;
}
th:nth-child(2) {
  width: 15%;
}
th:nth-child(3) {
  width: 28%;
}
th:nth-child(4) {
  width: 14%;
}
th:last-child {
  width: 104px;
}
td {
  border-bottom: 1px solid #edf2f8;
  padding: 15px 16px;
  color: #5b7da3;
  overflow-wrap: anywhere;
}
tr:last-child td {
  border-bottom: 0;
}
.file-name {
  display: flex;
  gap: 8px;
  align-items: center;
  min-width: 0;
}
.file-name .icon {
  color: #6a9eda;
}
.file-name strong {
  color: #4d76a5;
  font-size: 13px;
  font-weight: 500;
  overflow-wrap: anywhere;
}
.imported {
  display: inline-block;
  padding: 2px 7px;
  border-radius: 4px;
  background: #edf8f3;
  color: #37896c;
  font-size: 12px;
  white-space: nowrap;
}
.certificate-actions {
  display: flex;
  align-items: center;
  gap: 12px;
}
.text-button {
  border: 0;
  padding: 2px 0;
  color: var(--cert-blue);
  background: none;
  font-size: 13px;
}

.empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 9px;
  padding: 64px 16px 69px;
  text-align: center;
}
.empty strong {
  color: #708dac;
  font-size: 14px;
  font-weight: 500;
}
.empty p {
  color: #96a9bf;
  font-size: 13px;
}
.empty-icon {
  display: grid;
  place-items: center;
  width: 55px;
  height: 59px;
  margin-bottom: 5px;
  border: 1px solid #e3edfb;
  border-radius: 13px;
  background: #f1f7ff;
  color: #8cb7ef;
}
.empty-icon .icon {
  width: 29px;
  height: 29px;
}
p.storage-note {
  margin-top: 13px;
  color: #98abc2;
  font-size: 12px;
}

dialog {
  position: fixed;
  inset: 0;
  width: min(650px, calc(100vw - 36px));
  max-height: calc(100vh - 60px);
  margin: auto;
  padding: 0;
  overflow: hidden;
  border: 1px solid #d9e5f4;
  border-radius: 10px;
  background: #fff;
  box-shadow: 0 20px 65px #263e6240;
  color: var(--cert-text);
}
dialog[open],
dialog form {
  display: flex;
  flex-direction: column;
}
dialog form {
  min-height: 0;
}
dialog::backdrop {
  background: #2943604d;
  backdrop-filter: blur(2px);
}
.dialog-heading {
  flex: none;
  padding: 16px 21px;
  border-bottom: 1px solid var(--cert-border);
}
.dialog-heading h2 {
  font-size: 17px;
  font-weight: 600;
}
.close-button {
  width: 27px;
  height: 27px;
  padding: 4px;
  border: 0;
  color: #819bb8;
}
.dialog-body {
  min-height: 0;
  padding: 20px 21px;
  overflow: auto;
}
.dialog-footer {
  display: flex;
  flex: none;
  align-items: center;
  justify-content: flex-end;
  gap: 9px;
  padding: 13px 21px;
  border-top: 1px solid var(--cert-border);
  background: #fcfdff;
}
.file-picker {
  width: 100%;
  flex-direction: column;
  padding: 26px 14px;
  border: 1px dashed #b7d0f2;
  border-radius: 7px;
  background: #fbfdff;
  color: #5f8fc8;
  white-space: normal;
}
.file-picker .icon {
  width: 28px;
  height: 28px;
  margin-bottom: 4px;
  color: #79a8e8;
}
.file-picker small {
  color: #97acc6;
  font-size: 12px;
  font-weight: 400;
}
.selected-file {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-top: 13px;
  padding: 11px 13px;
  border: 1px solid #e0ebf8;
  border-radius: 6px;
  background: #f6faff;
  overflow-wrap: anywhere;
}
.selected-file .icon {
  color: #5796e6;
}
.selected-file > div {
  min-width: 0;
}
.selected-file strong {
  display: block;
  font-size: 13px;
  font-weight: 500;
}
.selected-file small {
  display: block;
  margin-top: 2px;
  color: #8da4bf;
  font-size: 12px;
}
.dialog-body .error {
  margin-top: 10px;
  color: #bd5d6a;
  font-size: 13px;
}
.empty.error {
  color: #ab4351;
}

.detail-meta {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 13px 22px;
  margin-bottom: 18px;
}
.detail-meta div {
  min-width: 0;
}
dt {
  margin-bottom: 3px;
  color: #91a5be;
  font-size: 12px;
}
dd {
  color: #5c7fa7;
  font-size: 13px;
  font-weight: 500;
  overflow-wrap: anywhere;
}
.form-label {
  display: block;
  margin-bottom: 8px;
  color: #6d89a8;
  font-size: 13px;
  font-weight: 500;
}
textarea {
  display: block;
  width: 100%;
  height: clamp(180px, 38vh, 340px);
  min-height: 120px;
  resize: vertical;
  padding: 13px 14px;
  border: 1px solid #dce7f5;
  border-radius: 6px;
  background: #f8fbff;
  color: #4b6c92;
  font:
    12px/1.8 ui-monospace,
    SFMono-Regular,
    Consolas,
    monospace;
  white-space: pre;
  overflow: auto;
}
.encoding-note {
  margin-top: 7px;
  color: #91a5bf;
  font-size: 12px;
}

@media (max-width: 900px) {
  .certificate-page {
    padding: 14px;
  }
  th,
  td {
    padding: 12px 9px;
  }
}

@media (max-width: 650px) {
  .certificate-page {
    min-height: 570px;
    padding: 12px;
  }
  .page-heading {
    align-items: flex-start;
    gap: 9px;
  }
  .page-heading h1 {
    font-size: 20px;
  }
  .page-heading p {
    font-size: 12px;
  }
  .list-heading small {
    display: none;
  }
  table {
    min-width: 660px;
  }
  dialog {
    width: calc(100vw - 20px);
    max-height: calc(100dvh - 36px);
  }
  .dialog-body {
    padding: 16px;
  }
  .detail-meta {
    gap: 12px;
  }
  .empty {
    padding: 48px 12px;
  }
}
</style>
