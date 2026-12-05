<script setup lang="ts">
import { computed } from "vue";
import { LeftOutlined, RightOutlined } from "@ant-design/icons-vue";
import type { CallRecord } from "../tauri";
import {
  callErrorSummary,
  callResult,
  labels,
  recordTime,
  time,
  token,
  totalDuration,
} from "../callLogFormat";

const props = defineProps<{
  visible: boolean;
  items: CallRecord[];
  total: number;
  page: number;
  pageSize: number;
  pages: number;
  loading: boolean;
  error: string;
  listQuery: string;
  status: string;
}>();

const emit = defineEmits<{
  "update:listQuery": [value: string];
  "update:status": [value: string];
  "search-records": [];
  "schedule-search": [];
  move: [delta: number];
  "open-detail": [id: string, event: MouseEvent];
}>();

const query = computed({
  get: () => props.listQuery,
  set: (value: string) => emit("update:listQuery", value),
});
const statusModel = computed({
  get: () => props.status,
  set: (value: string) => emit("update:status", value),
});
</script>

<template>
  <section
    v-show="visible"
    id="call-records"
    role="tabpanel"
    class="table-card"
    aria-labelledby="call-records-tab"
  >
    <form class="list-tools" @submit.prevent="emit('search-records')">
      <input
        v-model="query"
        type="search"
        placeholder="搜索请求 ID / 调用模型"
        aria-label="搜索请求 ID 或调用模型"
        @input="emit('schedule-search')"
      />
      <select v-model="statusModel" aria-label="调用结果" @change="emit('search-records')">
        <option value="">全部调用结果</option>
        <option value="success">成功</option>
        <option value="failure">失败</option>
        <option value="cancelled">主动取消</option>
        <option value="running">进行中</option>
      </select>
      <span>此处筛选仅影响记录列表</span>
    </form>
    <div class="table-scroll">
      <table aria-label="TNG 客户端模型调用日志">
        <thead>
          <tr>
            <th>请求时间 / 请求 ID</th>
            <th>调用模型</th>
            <th>输入 Token 数</th>
            <th>输出 Token 数</th>
            <th>调用结果</th>
            <th>总耗时</th>
            <th>操作</th>
          </tr>
        </thead>
        <tbody v-if="!error">
          <tr v-for="item in items" :key="item.id">
            <td>
              <code>{{ item.id }}</code><small :title="time(item.started_at_ms)">{{
                recordTime(item.started_at_ms)
              }}</small>
            </td>
            <td>
              {{ item.model ?? "未知模型" }}<small>{{ item.stream ? "流式" : "非流式" }}</small>
            </td>
            <td>{{ token(item.input_tokens) }}</td>
            <td>{{ token(item.output_tokens) }}</td>
            <td>
              <span class="badge" :class="callResult(item)">{{
                labels[callResult(item)] ?? item.status
              }}</span>
              <small
                v-if="
                  callResult(item) === 'failure' ||
                  (callResult(item) === 'unknown' && item.error_message)
                "
              >
                {{ callErrorSummary(item, "list") }}
              </small>
            </td>
            <td>{{ totalDuration(item) }}</td>
            <td>
              <button
                data-test="call-detail"
                class="link"
                type="button"
                @click="emit('open-detail', item.id, $event)"
              >
                详情
              </button>
            </td>
          </tr>
        </tbody>
      </table>
      <p v-if="error" class="state error" role="alert">
        {{ error }} <button type="button" class="link" @click="emit('search-records')">重试</button>
      </p>
      <p v-else-if="loading && !items.length" class="state" role="status">正在加载调用记录…</p>
      <p v-else-if="!items.length" class="state">暂无调用记录</p>
    </div>
    <footer class="pagination">
      <span
        >{{ token(total) }} 条记录 · 第 {{ total ? (page - 1) * pageSize + 1 : 0 }}–{{
          Math.min(page * pageSize, total)
        }}
        条</span
      >
      <div>
        <button
          type="button"
          aria-label="上一页调用记录"
          :disabled="loading || !!error || page <= 1"
          @click="emit('move', -1)"
        >
          <LeftOutlined aria-hidden="true" />
        </button>
        <span>{{ page }} / {{ pages }}</span>
        <button
          type="button"
          aria-label="下一页调用记录"
          :disabled="loading || !!error || page >= pages"
          @click="emit('move', 1)"
        >
          <RightOutlined aria-hidden="true" />
        </button>
      </div>
    </footer>
    <p class="metric-note">Token 数来自上游 usage，缺失时显示未知。仅记录调用元数据。</p>
  </section>
</template>

<style scoped>
.list-tools {
  display: flex;
  gap: 9px;
  align-items: center;
  margin: 15px 0 11px;
  flex-wrap: wrap;
}

.list-tools input {
  width: 245px;
}

.list-tools > span {
  margin-left: auto;
  color: #94aac3;
  font-size: 10px;
}

.table-scroll {
  overflow: auto;
}

table {
  border-collapse: collapse;
  width: 100%;
  table-layout: fixed;
  text-align: left;
  white-space: normal;
  font-size: 11px;
}

th {
  padding: 10px 8px;
  border-top: 1px solid #e6edf7;
  background: #f6f9fd;
  color: #86a0bf;
  font-size: 10px;
  font-weight: 500;
}

th,
td {
  border-bottom: 1px solid #e6edf7;
  overflow-wrap: anywhere;
}

td {
  padding: 11px 8px;
  color: #5e7fa4;
  border-bottom-color: #edf2f8;
}

td .link {
  padding-block: 2px;
  color: #3984e7;
}

th:nth-child(1) {
  width: 24%;
}
th:nth-child(2) {
  width: 18%;
}
th:nth-child(3),
th:nth-child(4) {
  width: 12%;
}
th:nth-child(5) {
  width: 15%;
}
th:nth-child(6) {
  width: 11%;
}
th:nth-child(7) {
  width: 8%;
}

td small {
  display: block;
  margin-top: 3px;
  color: #a0b1c8;
  font-size: 10px;
}

td .badge + small {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

td code {
  font:
    11px/1.5 ui-monospace,
    SFMono-Regular,
    Consolas,
    monospace;
  color: #4d7cb4;
}

.badge {
  display: inline-block;
  border-radius: 4px;
  padding: 2px 6px;
  background: #eef2f6;
  color: #62778a;
  font-size: 10px;
  line-height: 17px;
}

.badge.success {
  background: #eaf8f1;
  color: #398d72;
}

.badge.failure {
  background: #fff0f3;
  color: #b35364;
}

.badge.running {
  background: #edf4ff;
  color: #4078bf;
}

.badge.cancelled {
  background: #f5f1eb;
  color: #806b53;
}

.link {
  border: 0;
  background: none;
  color: #1677ff;
  padding: 0;
}

.state {
  margin: 0;
  padding: 35px 15px;
  border-bottom: 1px solid #e8eff8;
  color: #788faa;
  font-size: 12px;
  text-align: center;
}

.state.error {
  color: #c7473d;
}

.pagination {
  display: flex;
  justify-content: space-between;
  align-items: center;
  margin-top: 12px;
  color: #91a9c6;
  font-size: 10px;
}

.pagination div {
  display: flex;
  align-items: center;
  gap: 8px;
}

.pagination button {
  width: 23px;
  height: 23px;
  padding: 2px;
  line-height: 17px;
}

.notice {
  padding: 10px 14px;
  border-radius: 6px;
  background: #fff9e6;
  color: #8d6915;
  margin-bottom: 12px;
}

.mono {
  font-family: ui-monospace, monospace;
}

@media (max-width: 900px) {
  .list-tools {
    flex-wrap: wrap;
  }
}
</style>
