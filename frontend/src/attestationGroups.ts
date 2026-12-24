// 远程证明对比结果的分组与聚合。
//
// 参考值按层给出逐条核验项，但「一项一行」对用户不可读：平台层与宿主层的
// 自然单位是核验语义，应用层的自然单位是容器，GPU 层的自然单位是型号。
// 这里把这些归并规则集中成纯函数，便于单独测试。

import type {
  TraceCheckRow,
  TraceCounts,
  TraceHopReport,
  TraceLayer,
  TraceLayerReport,
  TraceReport,
  TraceVerdict,
} from "./tauri";

export type GroupTone = "pass" | "fail" | "warn" | "neutral";

export interface CheckGroup {
  /** 分组稳定标识，用作渲染 key。 */
  id: string;
  /** 分组显示名。 */
  label: string;
  /** 组内成员摘要。 */
  members: string;
  /** 组内度量项来源的参考值文档标识；组内无来源时回退该层标识。 */
  corimIds: string[];
  rows: TraceCheckRow[];
  tone: GroupTone;
  /** 聚合结果文案。 */
  result: string;
  /** 结果旁的补充说明。 */
  note?: string;
}

export interface LayerGroups {
  layer: TraceLayer;
  label: string;
  corimIds: string[];
  summary: string;
  groups: CheckGroup[];
}

export interface HopView {
  attestationId: string;
  appName: string;
  createdAt: string;
  verdict: TraceVerdict;
  counts: TraceCounts;
  layers: LayerGroups[];
}

export interface OverviewView {
  hopText: string;
  hopNote: string;
  layerCoverage: { label: string; covered: number; total: number }[];
  referenceText: string;
  referenceNote: string;
  checkTotal: number;
  checkParts: string[];
}

export interface DiagnosticsView {
  /** 有核验项但无参考值的层说明。 */
  layersWithoutReference: string[];
  /** 是否发生了「按跳取参考值」的回退。 */
  referenceFallback: boolean;
}

const LAYER_LABELS: Record<TraceLayer, string> = {
  platform: "平台层",
  host: "宿主层",
  application: "应用层",
  gpu: "GPU 层",
};

/** 层在报告中的固定顺序。 */
export const LAYER_ORDER: readonly TraceLayer[] = ["platform", "host", "application", "gpu"];

export function layerLabel(layer: TraceLayer): string {
  return LAYER_LABELS[layer] ?? layer;
}

interface FamilyRule {
  id: string;
  label: string;
  names?: readonly string[];
  pattern?: RegExp;
}

// 顺序有意义：先匹配的规则优先。
const PLATFORM_FAMILIES: readonly FamilyRule[] = [
  {
    id: "vmm-measurements",
    label: "VMM 度量",
    names: ["mrtd", "mrconfig_id", "mrowner", "mrowner_config", "rtmr0", "rtmr1", "rtmr2", "rtmr3"],
  },
  { id: "vmm-version", label: "VMM 版本", names: ["hypercvm", "platform_svn"] },
];

// `pcr-baseline` 不匹配 PCR 值的正则，因此顺序只影响展示，不影响归属。
const HOST_FAMILIES: readonly FamilyRule[] = [
  { id: "tpm-pcr", label: "TPM PCR", pattern: /^pcr_?\d+$/i },
  { id: "pcr-baseline", label: "PCR 基线", names: ["pcr-baseline"] },
];

const FALLBACK_FAMILY = { id: "other", label: "其他度量" } as const;

const FAIL_VERDICTS = new Set([
  "claim_mismatch",
  "reference_mismatch",
  "self_inconsistent",
  "missing_reference",
]);

interface VerdictCounts {
  pass: number;
  fail: number;
  missing: number;
  unsupported: number;
}

function countVerdicts(rows: readonly TraceCheckRow[]): VerdictCounts {
  const counts: VerdictCounts = { pass: 0, fail: 0, missing: 0, unsupported: 0 };
  for (const row of rows) {
    if (FAIL_VERDICTS.has(row.verdict)) counts.fail += 1;
    else if (row.verdict === "pass") counts.pass += 1;
    else if (row.verdict === "missing_claim") counts.missing += 1;
    else counts.unsupported += 1;
  }
  return counts;
}

/** 聚合一组核验项的结果：不一致优先，其次缺失，最后才是中性。 */
export function aggregateGroup(rows: readonly TraceCheckRow[]): {
  tone: GroupTone;
  result: string;
  note?: string;
} {
  const counts = countVerdicts(rows);
  if (counts.fail > 0) return { tone: "fail", result: `不一致 ${counts.fail} 项` };
  if (counts.pass === 0 && counts.missing === 0 && counts.unsupported > 0) {
    return { tone: "neutral", result: "不参与离线复核" };
  }
  if (counts.missing > 0) return { tone: "warn", result: `缺失 ${counts.missing} 项` };
  if (counts.unsupported > 0) {
    return {
      tone: "pass",
      result: "一致",
      note: `另有 ${counts.unsupported} 项不参与离线复核`,
    };
  }
  return { tone: "pass", result: "一致" };
}

/** 层标题右侧的一句话摘要。 */
export function summariseRows(rows: readonly TraceCheckRow[]): string {
  const counts = countVerdicts(rows);
  const parts: string[] = [];
  if (counts.pass > 0) parts.push(`${counts.pass} 项一致`);
  if (counts.fail > 0) parts.push(`${counts.fail} 项不一致`);
  if (counts.missing > 0) parts.push(`${counts.missing} 项缺失核验项`);
  if (counts.unsupported > 0) parts.push(`${counts.unsupported} 项不参与离线复核`);
  return parts.join(" · ") || "无核验项";
}

function matchFamily(families: readonly FamilyRule[], name: string): FamilyRule {
  const lowered = name.toLowerCase();
  for (const family of families) {
    if (family.names?.some((candidate) => candidate === lowered)) return family;
    if (family.pattern?.test(name)) return family;
  }
  return FALLBACK_FAMILY;
}

/** 参考值文档里的类别标识形如 `app/registry/repo:tag//path`。 */
function containerKey(row: TraceCheckRow): string {
  const classId = row.source?.class_id ?? "";
  if (classId === "") return "未标注容器";
  const withoutApp = classId.includes("/") ? classId.slice(classId.indexOf("/") + 1) : classId;
  const image = withoutApp.split("//")[0] ?? withoutApp;
  return image === "" ? classId : image;
}

function shortImage(image: string): string {
  const parts = image.split("/");
  return parts[parts.length - 1] || image;
}

function gpuModel(row: TraceCheckRow): string {
  const candidate = row.cluster_expected ?? row.local_expected;
  if (typeof candidate === "string" && candidate.trim() !== "") return candidate;
  return "GPU";
}

function gpuDriver(row: TraceCheckRow): string | undefined {
  const observed = row.claim_value;
  if (typeof observed !== "string") return undefined;
  const [, driver] = observed.split(" · ");
  return driver?.trim() || undefined;
}

/** 组内度量项来源的参考值文档；组内没有逐项来源时回退该层文档。 */
function groupCorimIds(rows: readonly TraceCheckRow[], fallback: readonly string[]): string[] {
  const ids = new Set<string>();
  for (const row of rows) {
    const id = row.source?.corim_id;
    if (typeof id === "string" && id !== "") ids.add(id);
  }
  return ids.size > 0 ? [...ids].sort() : [...fallback];
}

function groupBy(
  rows: readonly TraceCheckRow[],
  keyOf: (row: TraceCheckRow) => string,
  labelOf: (key: string) => string,
  membersOf: (key: string, rows: TraceCheckRow[]) => string,
  fallbackCorimIds: readonly string[] = [],
): CheckGroup[] {
  const buckets = new Map<string, TraceCheckRow[]>();
  for (const row of rows) {
    const key = keyOf(row);
    const bucket = buckets.get(key) ?? [];
    bucket.push(row);
    buckets.set(key, bucket);
  }
  return [...buckets].map(([key, bucket]) => {
    const aggregate = aggregateGroup(bucket);
    return {
      id: key,
      label: labelOf(key),
      members: membersOf(key, bucket),
      corimIds: groupCorimIds(bucket, fallbackCorimIds),
      rows: bucket,
      tone: aggregate.tone,
      result: aggregate.result,
      note: aggregate.note,
    };
  });
}

function joinNames(rows: readonly TraceCheckRow[]): string {
  return rows.map((row) => row.name).join(" · ");
}

function groupLayer(layer: TraceLayerReport): LayerGroups {
  let groups: CheckGroup[];
  if (layer.layer === "application") {
    groups = groupBy(
      layer.checks,
      containerKey,
      shortImage,
      (_key, rows) => {
        const files = rows.filter((row) => row.name !== "image_digest").map((row) => row.name);
        return files.length === 0 ? "镜像摘要" : `镜像信息 · ${files.join(" · ")}`;
      },
      layer.corim_ids,
    );
  } else if (layer.layer === "gpu") {
    groups = groupBy(
      layer.checks,
      gpuModel,
      (key) => key,
      // 项数由成员摘要统一给出，这里只保留驱动版本，避免「8 项：8 张」这类重复。
      (_key, rows) => {
        const driver = gpuDriver(rows[0]);
        return driver === undefined ? "" : `驱动 ${driver}`;
      },
      layer.corim_ids,
    );
  } else {
    const families = layer.layer === "platform" ? PLATFORM_FAMILIES : HOST_FAMILIES;
    groups = groupBy(
      layer.checks,
      (row) => matchFamily(families, row.name).id,
      (key) =>
        [...families, FALLBACK_FAMILY].find((family) => family.id === key)?.label ??
        FALLBACK_FAMILY.label,
      (_key, rows) => joinNames(rows),
      layer.corim_ids,
    );
    // 按规则表顺序排列，避免分组顺序随数据变化。
    const order = [...families, FALLBACK_FAMILY].map((family) => family.id);
    groups.sort((left, right) => order.indexOf(left.id) - order.indexOf(right.id));
  }
  return {
    layer: layer.layer,
    label: layerLabel(layer.layer),
    corimIds: layer.corim_ids,
    summary: summariseRows(layer.checks),
    groups,
  };
}

function orderLayers(layers: readonly TraceLayerReport[]): TraceLayerReport[] {
  return [...layers].sort(
    (left, right) => LAYER_ORDER.indexOf(left.layer) - LAYER_ORDER.indexOf(right.layer),
  );
}

/** 把一跳的层结构转成可直接渲染的分组视图。 */
export function buildHopView(hop: TraceHopReport): HopView {
  return {
    attestationId: hop.attestation_id,
    appName: hop.app_name,
    createdAt: hop.created_at,
    verdict: hop.verdict,
    counts: hop.counts,
    layers: orderLayers(hop.layers).map(groupLayer),
  };
}

export function buildHopViews(report: TraceReport | undefined): HopView[] {
  return (report?.hops ?? []).map(buildHopView);
}

/** 观测值、集群期望值与本地期望值的归一化比较口径。 */
export function normaliseValue(value: unknown): string {
  if (value === undefined || value === null) return "";
  const text = typeof value === "string" ? value : JSON.stringify(value);
  return text
    .trim()
    .toLowerCase()
    .replace(/^[a-z][a-z0-9-]*:/, "");
}

export interface RowValues {
  /** 三者一致时合并为一列。 */
  merged: boolean;
  mergedText: string;
  observed: string;
  cluster: string;
  local: string;
  diff?: {
    prefix: string;
    clusterTail: string;
    localTail: string;
    suffix: string;
  };
}

function formatValue(value: unknown): string {
  if (value === undefined || value === null) return "—";
  return typeof value === "string" ? value : JSON.stringify(value);
}

function diffOf(left: string, right: string): RowValues["diff"] {
  if (left === "—" || right === "—" || left === "" || right === "") return undefined;
  let start = 0;
  while (start < left.length && start < right.length && left[start] === right[start]) start += 1;
  let end = 0;
  while (
    end < left.length - start &&
    end < right.length - start &&
    left[left.length - 1 - end] === right[right.length - 1 - end]
  ) {
    end += 1;
  }
  return {
    prefix: left.slice(0, start),
    clusterTail: left.slice(start, left.length - end),
    localTail: right.slice(start, right.length - end),
    suffix: end === 0 ? "" : left.slice(left.length - end),
  };
}

/** 一致时合并三列，不一致时拆开并给出差异片段。 */
export function rowValues(row: TraceCheckRow): RowValues {
  const observed = formatValue(row.claim_value);
  const cluster = formatValue(row.cluster_expected);
  const local = formatValue(row.local_expected);
  const present = [row.claim_value, row.cluster_expected, row.local_expected].every(
    (value) => value !== undefined && value !== null,
  );
  const normalised = [
    normaliseValue(row.claim_value),
    normaliseValue(row.cluster_expected),
    normaliseValue(row.local_expected),
  ];
  const merged = present && normalised[0] === normalised[1] && normalised[1] === normalised[2];
  if (merged) return { merged, mergedText: observed, observed, cluster, local };
  return { merged, mergedText: observed, observed, cluster, local, diff: diffOf(cluster, local) };
}

/** 概览区的四组指标。 */
export function overviewOf(report: TraceReport | undefined): OverviewView {
  if (!report) {
    return {
      hopText: "—",
      hopNote: "尚未发起对比",
      layerCoverage: LAYER_ORDER.map((layer) => ({
        label: layerLabel(layer),
        covered: 0,
        total: 0,
      })),
      referenceText: "—",
      referenceNote: "尚未加载参考值",
      checkTotal: 0,
      checkParts: [],
    };
  }

  const observed = report.coverage.observed;
  const expected = report.coverage.expected;
  let hopText = `${observed} 跳`;
  let hopNote = "未声明期望跳数";
  if (expected !== undefined) {
    hopText = `${observed} / ${expected}`;
    hopNote = report.coverage.complete === false ? "链路不完整" : "链路完整";
  }

  const total = report.hops.length;
  const layerCoverage = LAYER_ORDER.map((layer) => ({
    label: layerLabel(layer),
    covered: report.hops.filter((hop) => hop.layers.some((item) => item.layer === layer)).length,
    total,
  }));

  const entries = report.references.corims.reduce((sum, corim) => sum + corim.entries, 0);
  const counts = report.overall.counts;
  const checkParts: string[] = [];
  if (counts.passed > 0) checkParts.push(`${counts.passed} 一致`);
  if (counts.failed > 0) checkParts.push(`${counts.failed} 度量不一致`);
  if (counts.reference_mismatch > 0) checkParts.push(`${counts.reference_mismatch} 参考值不一致`);
  if (counts.self_inconsistent > 0) checkParts.push(`${counts.self_inconsistent} 自检不一致`);
  if (counts.missing_claim > 0) checkParts.push(`${counts.missing_claim} 缺失核验项`);
  const missingReference = counts.missing_reference ?? 0;
  if (missingReference > 0) checkParts.push(`${missingReference} 非授权项`);
  if (counts.unsupported > 0) checkParts.push(`${counts.unsupported} 不参与离线复核`);

  return {
    hopText,
    hopNote,
    layerCoverage,
    referenceText: `${report.references.corims.length} 个文档`,
    referenceNote: `共 ${entries} 个条目 · 全部参考值`,
    checkTotal: counts.total,
    checkParts,
  };
}

/** 概览需要提示的诊断信息。 */
export function diagnosticsOf(report: TraceReport | undefined): DiagnosticsView {
  const items = report?.diagnostics ?? [];
  return {
    layersWithoutReference: items
      .filter((item) => item.code === "layer_without_reference")
      .map((item) => item.message),
    referenceFallback: items.some((item) => item.code === "reference_metadata_missing"),
  };
}
