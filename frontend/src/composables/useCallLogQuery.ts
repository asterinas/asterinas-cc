import { computed, onBeforeUnmount, onMounted, ref } from "vue";
import {
  getCall,
  getCallPerformance,
  listCallModels,
  listCalls,
  type CallFilter,
  type CallRecord,
  type PerformanceSummary,
} from "../tauri";

const PAGE_SIZE = 10;

/**
 * Owns the call-log window, filters, pagination and the two data sources
 * (call records and the performance summary). Chart state stays with the
 * overview component, and dialog focus management stays with the view.
 */
export function useCallLogQuery() {
  const items = ref<CallRecord[]>([]);
  const total = ref(0);
  const windowTotal = ref(0);
  const windowSuccess = ref(0);
  const windowFailure = ref(0);
  const performance = ref<PerformanceSummary | null>(null);
  const performanceError = ref("");
  const activeTab = ref<"overview" | "records">("overview");
  const windowStart = ref(0);
  const windowEnd = ref(0);
  const appliedBucketMs = ref(60 * 60_000);
  const appliedStream = ref<boolean | undefined>(undefined);
  const loading = ref(false);
  const error = ref("");
  const selected = ref<CallRecord | null>(null);
  const detailError = ref("");
  const rangeHours = ref("1");
  const model = ref("");
  const historicalModels = ref<string[]>([]);
  const modelsError = ref("");
  const listQuery = ref("");
  const status = ref("");
  const mode = ref("");
  const page = ref(1);
  const pageSize = PAGE_SIZE;

  let searchTimer: number | undefined;
  let sequence = 0;
  let listSequence = 0;
  let activeListFilter: CallFilter | undefined;
  let previousWindowTotal: number | null = null;

  const pages = computed(() => Math.max(1, Math.ceil(total.value / pageSize)));
  const bucketMs = computed(() =>
    rangeHours.value === "1"
      ? 5 * 60_000
      : rangeHours.value === "24"
        ? 60 * 60_000
        : 6 * 60 * 60_000,
  );
  const aggregation = computed(() =>
    rangeHours.value === "1" ? "5 分钟" : rangeHours.value === "24" ? "1 小时" : "6 小时",
  );

  function filter(end: number): CallFilter {
    return {
      from_ms: end - Number(rangeHours.value) * 60 * 60 * 1000,
      to_ms: end,
      model: model.value.trim() || undefined,
      model_exact: model.value ? true : undefined,
      stream: mode.value === "" ? undefined : mode.value === "stream",
    };
  }

  function withListFilters(currentFilter: CallFilter): CallFilter {
    return {
      ...currentFilter,
      list_query: listQuery.value.trim() || undefined,
      status: status.value || undefined,
      offset: 0,
      limit: pageSize,
    };
  }

  async function loadList(currentFilter: CallFilter, targetPage: number) {
    const current = ++listSequence;
    loading.value = true;
    try {
      let result = await listCalls(currentFilter);
      if (current !== listSequence) return;
      if (targetPage > 1 && result.total <= (currentFilter.offset ?? 0)) {
        result = await listCalls({ ...currentFilter, offset: 0 });
        if (current !== listSequence) return;
        targetPage = 1;
      }
      items.value = result.items;
      total.value = result.total;
      page.value = targetPage;
      error.value = "";
      return result;
    } catch (e) {
      if (current !== listSequence) return;
      error.value = `加载失败：${String(e)}`;
    } finally {
      if (current === listSequence) loading.value = false;
    }
  }

  async function refresh() {
    const current = ++sequence;
    const end = Date.now();
    const currentFilter = filter(end);
    const currentBucketMs = bucketMs.value;
    activeListFilter = withListFilters(currentFilter);
    const result = await loadList(activeListFilter, 1);
    if (current !== sequence) return;
    if (result) {
      if (previousWindowTotal !== null && previousWindowTotal !== result.window_total)
        void refreshModels();
      previousWindowTotal = result.window_total;
      windowTotal.value = result.window_total;
      windowSuccess.value = result.window_success;
      windowFailure.value = result.window_failure;
    }
    try {
      const value = await getCallPerformance(currentFilter, currentBucketMs);
      if (current !== sequence) return;
      windowStart.value = currentFilter.from_ms ?? end;
      windowEnd.value = end;
      appliedBucketMs.value = currentBucketMs;
      appliedStream.value = currentFilter.stream;
      performance.value = value;
      windowSuccess.value = value.success;
      windowFailure.value = value.failure;
      windowTotal.value =
        value.success + value.failure + value.cancelled + value.running + value.unknown;
      performanceError.value = "";
    } catch (e) {
      if (current !== sequence) return;
      performance.value = null;
      performanceError.value = `性能统计加载失败：${String(e)}`;
    }
  }

  function search() {
    if (searchTimer) window.clearTimeout(searchTimer);
    void refresh();
  }

  function changeRange() {
    search();
  }

  function searchRecords() {
    if (searchTimer) window.clearTimeout(searchTimer);
    if (!activeListFilter) return;
    activeListFilter = withListFilters(activeListFilter);
    void loadList(activeListFilter, 1);
  }

  function scheduleSearch() {
    if (searchTimer) window.clearTimeout(searchTimer);
    searchTimer = window.setTimeout(searchRecords, 250);
  }

  async function refreshModels() {
    try {
      historicalModels.value = await listCallModels();
      modelsError.value = "";
    } catch {
      modelsError.value = "历史模型加载失败";
    }
  }

  async function move(delta: number) {
    if (loading.value || error.value || !activeListFilter) return;
    const targetPage = Math.min(pages.value, Math.max(1, page.value + delta));
    if (targetPage === page.value) return;
    const offset = (targetPage - 1) * pageSize;
    await loadList({ ...activeListFilter, offset }, targetPage);
  }

  function switchTab(tab: typeof activeTab.value) {
    if (activeTab.value === tab) return;
    activeTab.value = tab;
    search();
  }

  /** Loads one record; the caller decides where focus goes on success. */
  async function openDetail(id: string): Promise<boolean> {
    detailError.value = "";
    try {
      selected.value = await getCall(id);
      if (!selected.value) {
        detailError.value = "该记录已不存在";
        return false;
      }
      return true;
    } catch (e) {
      detailError.value = `详情加载失败：${String(e)}`;
      return false;
    }
  }

  function closeDetail() {
    selected.value = null;
  }

  onMounted(() => {
    void refresh();
    void refreshModels();
  });

  onBeforeUnmount(() => {
    if (searchTimer) window.clearTimeout(searchTimer);
    sequence++;
    listSequence++;
  });

  return {
    items,
    total,
    windowTotal,
    windowSuccess,
    windowFailure,
    performance,
    performanceError,
    activeTab,
    windowStart,
    windowEnd,
    appliedBucketMs,
    appliedStream,
    loading,
    error,
    selected,
    detailError,
    rangeHours,
    model,
    historicalModels,
    modelsError,
    listQuery,
    status,
    mode,
    page,
    pageSize,
    pages,
    aggregation,
    refresh,
    search,
    changeRange,
    searchRecords,
    scheduleSearch,
    move,
    switchTab,
    openDetail,
    closeDetail,
  };
}
