// 仅写设置缓存：构造完整设置快照并 flushSettingsCache。
// 不调用 committer.commit()、不改变 TNG dirty 基线、不重启 TNG。
import { buildSettingsCacheSnapshot } from "./settingsCache";
import { flushSettingsCache } from "./tauri";
import { useInferenceConfig } from "./composables/useInferenceConfig";
import { useTngConfig } from "./composables/useTngConfig";
import { useCacheSaltConfig } from "./composables/useCacheSaltConfig";
import { useTraceRecheckConfig } from "./composables/useTraceRecheckConfig";
import { useAttestationSchedule } from "./composables/useAttestationSchedule";

export async function flushSettingsCacheOnly(): Promise<void> {
  const { serializeCurrent, currentRvsUrl, currentRvsApiKey } = useTngConfig();
  const { apiKey } = useInferenceConfig();
  const { cacheSaltSnapshot } = useCacheSaltConfig();
  const { traceRecheckSnapshot } = useTraceRecheckConfig();
  const { schedule } = useAttestationSchedule();
  await flushSettingsCache(
    buildSettingsCacheSnapshot(
      serializeCurrent(),
      apiKey.value,
      currentRvsUrl(),
      currentRvsApiKey(),
      cacheSaltSnapshot(),
      traceRecheckSnapshot(),
      schedule.value,
    ),
  );
}
