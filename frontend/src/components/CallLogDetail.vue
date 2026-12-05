<script setup lang="ts">
import { computed, ref } from "vue";
import { CloseOutlined } from "@ant-design/icons-vue";
import type { CallRecord } from "../tauri";
import {
  callErrorSummary,
  callResult,
  callSourceLabels,
  clockWithSeconds,
  duration,
  labels,
  metricValue,
  rateFor,
  time,
  token,
  totalDuration,
} from "../callLogFormat";

const props = defineProps<{
  record: CallRecord;
  error: string;
}>();

const emit = defineEmits<{ close: [] }>();

const dialogClose = ref<HTMLButtonElement | null>(null);
const selectedRate = computed(() => rateFor(props.record));

defineExpose({ focusClose: () => dialogClose.value?.focus({ preventScroll: true }) });
</script>

<template>
  <div class="modal-backdrop" @click.self="emit('close')">
    <section
      class="detail-card"
      role="dialog"
      aria-modal="true"
      aria-labelledby="detail-title"
      @keydown.esc="emit('close')"
    >
      <header>
        <h2 id="detail-title">TNG 客户端调用详情</h2>
        <button ref="dialogClose" type="button" aria-label="关闭调用详情" @click="emit('close')">
          <CloseOutlined aria-hidden="true" />
        </button>
      </header>
      <div class="detail-body">
        <div class="detail-grid">
          <div class="wide">
            <small>请求 ID</small><strong class="mono">{{ record.id }}</strong>
          </div>
          <div>
            <small>调用模型</small><strong>{{ record.model ?? "未知" }}</strong>
          </div>
          <div>
            <small>调用方式</small><strong>{{ record.stream ? "流式" : "非流式" }}</strong>
          </div>
          <div>
            <small>输入 Token 数</small><strong>{{ token(record.input_tokens) }}</strong>
          </div>
          <div>
            <small>输出 Token 数</small><strong>{{ token(record.output_tokens) }}</strong>
          </div>
          <div>
            <small>调用结果</small
            ><strong
              ><span class="badge" :class="callResult(record)">{{
                labels[callResult(record)] ?? record.status
              }}</span></strong
            >
          </div>
          <div>
            <small>总耗时</small><strong>{{ totalDuration(record) }}</strong>
          </div>
          <div>
            <small>HTTP 状态</small><strong>{{ record.http_status ?? "未取得" }}</strong>
          </div>
          <div>
            <small>错误码</small><strong>{{ record.error_code ?? "—" }}</strong>
          </div>
          <div>
            <small>API 路径</small><strong class="mono">{{ record.api_path }}</strong>
          </div>
          <div>
            <small>来源应用</small>
            <strong>{{ callSourceLabels[record.source ?? ""] ?? "未知" }}</strong>
          </div>
        </div>
        <div class="detail-metrics">
          <div>
            <small>TTFT</small
            ><strong>{{ record.stream ? duration(record.ttft_ms) : "不适用" }}</strong>
          </div>
          <div>
            <small>TPS</small
            ><strong>{{
              !record.stream
                ? "不适用"
                : selectedRate.tps == null
                  ? "—"
                  : metricValue(selectedRate.tps, "tps")
            }}</strong>
          </div>
          <div>
            <small>ITL（均摊）</small
            ><strong>{{
              !record.stream
                ? "不适用"
                : selectedRate.itl == null
                  ? "—"
                  : metricValue(selectedRate.itl, "itl")
            }}</strong>
          </div>
        </div>
        <dl class="detail-timestamps">
          <div>
            <dt>本地代理接收时间</dt>
            <dd :title="time(record.started_at_ms)">
              {{ clockWithSeconds.format(record.started_at_ms) }}
            </dd>
          </div>
          <div>
            <dt>调用结束／终止时间</dt>
            <dd :title="time(record.finished_at_ms)">
              {{
                record.finished_at_ms == null
                  ? record.status === "running"
                    ? "尚未结束"
                    : "未知"
                  : clockWithSeconds.format(record.finished_at_ms)
              }}
            </dd>
          </div>
        </dl>
        <template v-if="record.stream">
          <dl v-if="record.ttft_ms == null || selectedRate.reason" class="metric-reasons">
            <div v-if="record.ttft_ms == null">
              <dt>TTFT 不可计算原因</dt>
              <dd>未采集到首段有效输出的时间</dd>
            </div>
            <div v-if="selectedRate.reason">
              <dt>TPS／ITL 不可计算原因</dt>
              <dd>{{ selectedRate.reason }}</dd>
            </div>
          </dl>
          <p v-if="selectedRate.estimated" class="metric-note">首块按 1 Token 估算。</p>
        </template>
        <p v-if="record.error_message || callResult(record) === 'failure'" class="metric-note">
          错误摘要 · {{ callErrorSummary(record, "detail") }}
        </p>
      </div>
      <footer>
        <button class="secondary" type="button" @click="emit('close')">关闭</button>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.modal-backdrop {
  position: absolute;
  inset: 8px;
  border-radius: 10px;
  background: #2b466640;
  backdrop-filter: blur(2px);
  display: flex;
  align-items: flex-start;
  justify-content: center;
  padding: 28px 14px 15px;
  z-index: 1000;
}

.detail-card {
  background: #fff;
  border: 1px solid #d5e2f1;
  border-radius: 10px;
  width: min(600px, 100%);
  max-height: calc(100vh - 59px);
  display: flex;
  flex-direction: column;
  overflow: hidden;
  box-shadow: 0 16px 60px #2c4a6e2e;
}

.detail-card header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 12px;
  flex: none;
  border-bottom: 1px solid #e6edf7;
  padding: 14px 19px;
}

.detail-card h2 {
  font-size: 16px;
  font-weight: 600;
  color: #375b84;
  margin: 0;
}

.detail-card header button {
  width: 27px;
  height: 27px;
  background: none;
  border: 1px solid #dfe9f6;
  border-radius: 5px;
  display: grid;
  place-items: center;
  color: #5980ad;
  font-size: 13px;
}

.detail-body {
  min-height: 0;
  overflow: auto;
  padding: 15px 19px;
}

.metric-reasons {
  margin: 12px 0 0;
  display: grid;
  gap: 7px;
  color: #455f78;
}

.metric-reasons > div {
  display: grid;
  grid-template-columns: 11.5em minmax(0, 1fr);
  gap: 2px 12px;
}

@media (max-width: 480px) {
  .metric-reasons > div {
    grid-template-columns: 1fr;
  }
}

.metric-reasons dt {
  font-weight: 600;
}

.metric-reasons dd {
  margin: 0;
}

.detail-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 0 18px;
}

.detail-grid > div {
  border-bottom: 1px solid #eaf0f7;
  padding: 8px 0;
  min-width: 0;
}

.detail-grid .wide {
  grid-column: 1/-1;
}

.detail-timestamps {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 0 18px;
  margin: 0;
  padding: 8px 0;
  border-bottom: 1px solid #eaf0f7;
}

.detail-timestamps dd {
  margin: 0;
  font-variant-numeric: tabular-nums;
}

.detail-grid small,
.detail-metrics small,
.detail-timestamps dt {
  display: block;
  margin-bottom: 3px;
  color: #91a9c6;
  font-size: 10px;
}

.detail-grid strong,
.detail-metrics strong,
.detail-timestamps dd {
  display: block;
  font-size: 12px;
  font-weight: 500;
  color: #527ead;
  overflow-wrap: anywhere;
}

.detail-metrics {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 10px;
  background: #f4f9ff;
  border-radius: 6px;
  padding: 12px;
  margin: 13px 0;
}

.detail-metrics strong {
  font-size: 16px;
  color: #4884d0;
}

.detail-card footer {
  display: flex;
  justify-content: flex-end;
  flex: none;
  padding: 11px 19px;
  border-top: 1px solid #e6edf7;
}

@media (max-width: 600px) {
  .detail-grid {
    grid-template-columns: 1fr;
  }

  .detail-grid .wide {
    grid-column: auto;
  }
}
</style>
