//! TNG 二进制的期望构建记录、构建探测与运行时位置解析。

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 仓库根 `TNG_BUILD.json` 的编译期副本：声明本客户端接受的 TNG 构建身份。
/// `branch` / `commit` 可选——未声明则不参与校验，声明后须与 `--version` 输出一致。
const TNG_BUILD_RECORD: &str = include_str!("../TNG_BUILD.json");

/// 期望的 TNG 构建身份。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct BuildExpectation {
    pub(crate) version: String,
    pub(crate) branch: Option<String>,
    pub(crate) commit: Option<String>,
}

#[derive(serde::Deserialize)]
struct RawBuildExpectation {
    version: Option<String>,
    branch: Option<String>,
    commit: Option<String>,
}

impl BuildExpectation {
    /// 解析期望构建记录；`version` 必填且非空，`branch` / `commit` 缺省即不校验。
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let raw: RawBuildExpectation =
            serde_json::from_str(raw).map_err(|e| format!("期望构建记录不是合法 JSON: {e}"))?;
        let normalized = |value: Option<String>| {
            value
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let version =
            normalized(raw.version).ok_or_else(|| "期望构建记录缺少 version".to_string())?;
        Ok(Self {
            version,
            branch: normalized(raw.branch),
            commit: normalized(raw.commit),
        })
    }

    /// 编译期嵌入的期望构建记录。内容由 `tng_build_record_parses` 单测守护，
    /// 因此这里的不合法记录属于构建期错误，直接以明确信息失败。
    pub(crate) fn embedded() -> Self {
        Self::parse(TNG_BUILD_RECORD).expect("TNG_BUILD.json 须为合法的期望构建记录")
    }
}

/// `--version` 探测超时；超时归为"不可用"但不是确定性失败（文件保留、下次启动重试）。
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// stdout/stderr 采集上限；超出部分继续读出但丢弃，避免子进程因管道写满而阻塞。
const PROBE_OUTPUT_CAP: usize = 64 * 1024;

/// 二进制自报的构建身份。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub(crate) struct BuildReport {
    pub(crate) version: String,
    pub(crate) branch: Option<String>,
    pub(crate) commit: Option<String>,
}

/// 探测失败原因：区分"无法执行"、"超时"与"输出无法解析"，供上层生成可解释文案。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ProbeError {
    Spawn(String),
    Timeout,
    Unparseable(String),
}

impl ProbeError {
    pub(crate) fn message(&self) -> String {
        match self {
            Self::Spawn(error) => format!("无法执行该文件（{error}）"),
            Self::Timeout => "读取构建信息超时".to_string(),
            Self::Unparseable(detail) => {
                format!("无法从 --version 输出解析构建信息（{detail}）")
            }
        }
    }
}

/// 对二进制执行 `--version` 并解析构建身份。参数固定、不经 shell、清空继承环境。
pub(crate) fn probe_build(path: &Path) -> Result<BuildReport, ProbeError> {
    probe_build_with_timeout(path, PROBE_TIMEOUT)
}

pub(crate) fn probe_build_with_timeout(
    path: &Path,
    timeout: Duration,
) -> Result<BuildReport, ProbeError> {
    let deadline = Instant::now() + timeout;
    let mut child = loop {
        match Command::new(path)
            .arg("--version")
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(child) => break child,
            // A concurrent fork may inherit a write fd for the binary until it execs.
            Err(error) if is_text_file_busy(&error) => {
                if Instant::now() >= deadline {
                    return Err(ProbeError::Timeout);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(ProbeError::Spawn(error.to_string())),
        }
    };

    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let stdout_reader = drain_capped(stdout);
    let stderr_reader = drain_capped(stderr);

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(ProbeError::Spawn(error.to_string()));
            }
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ProbeError::Timeout);
        }
        std::thread::sleep(Duration::from_millis(10));
    };

    let text = stdout_reader.join().unwrap_or_default();
    let stderr_text = stderr_reader.join().unwrap_or_default();
    if let Some(report) = parse_version_output(&text) {
        return Ok(report);
    }
    let detail = if text.trim().is_empty() {
        format!("进程退出状态 {status}，stderr: {}", excerpt(&stderr_text))
    } else {
        format!("输出片段: {}", excerpt(&text))
    };
    Err(ProbeError::Unparseable(detail))
}

/// 判断错误是否为 `ETXTBSY`（Linux/macOS 上均为 26）。
fn is_text_file_busy(error: &std::io::Error) -> bool {
    #[cfg(unix)]
    {
        error.raw_os_error() == Some(26)
    }
    #[cfg(not(unix))]
    {
        let _ = error;
        false
    }
}

/// 持续读出子进程输出，只保留前 `PROBE_OUTPUT_CAP` 字节，其余丢弃。
fn drain_capped<R: Read + Send + 'static>(mut reader: R) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    if kept.len() < PROBE_OUTPUT_CAP {
                        let room = PROBE_OUTPUT_CAP - kept.len();
                        kept.extend_from_slice(&buffer[..read.min(room)]);
                    }
                }
            }
        }
        String::from_utf8_lossy(&kept).into_owned()
    })
}

/// 解析 `--version` 输出：首行为 `tng <version>`，其余 `key:value` 行只关心
/// `branch` 与 `commit_hash`；未知行、缺失行一律忽略。
pub(crate) fn parse_version_output(output: &str) -> Option<BuildReport> {
    let mut lines = output
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let mut head = lines.next()?.split_whitespace();
    if head.next()? != "tng" {
        return None;
    }
    let version = head.next()?;
    if version.is_empty() {
        return None;
    }

    let mut branch = None;
    let mut commit = None;
    for line in lines {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match key.trim() {
            "branch" => branch = Some(value.to_string()),
            "commit_hash" | "commit" => commit = Some(value.to_string()),
            _ => {}
        }
    }
    Some(BuildReport {
        version: version.to_string(),
        branch,
        commit,
    })
}

/// 校验结论：匹配 / 不匹配（逐字段差异）/ 无法解析（探测失败）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BuildVerdict {
    Match,
    Mismatch { differences: Vec<String> },
    Unparseable { reason: String },
}

/// 一次校验的完整结果：结论 + 二进制自报的构建身份（探测失败时为 `None`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BuildCheck {
    pub(crate) verdict: BuildVerdict,
    pub(crate) actual: Option<BuildReport>,
}

impl BuildCheck {
    pub(crate) fn is_match(&self) -> bool {
        matches!(self.verdict, BuildVerdict::Match)
    }

    /// 供界面展示的失败原因；匹配时为 `None`。
    pub(crate) fn reason(&self) -> Option<String> {
        match &self.verdict {
            BuildVerdict::Match => None,
            BuildVerdict::Mismatch { differences } => Some(differences.join("；")),
            BuildVerdict::Unparseable { reason } => Some(reason.clone()),
        }
    }
}

impl BuildExpectation {
    /// 与自报构建比对：`version` 字符串全等；`branch` / `commit` 仅在期望记录
    /// 声明时比较。返回逐字段差异说明，空表示匹配。
    pub(crate) fn compare(&self, report: &BuildReport) -> Vec<String> {
        let mut differences = Vec::new();
        if self.version != report.version {
            differences.push(format!(
                "版本: 期望 {}，实际 {}",
                self.version, report.version
            ));
        }
        let declared = [
            ("branch", self.branch.as_deref(), report.branch.as_deref()),
            ("commit", self.commit.as_deref(), report.commit.as_deref()),
        ];
        for (field, expected, actual) in declared {
            let Some(expected) = expected else { continue };
            let actual = actual.unwrap_or("（未提供）");
            if expected != actual {
                differences.push(format!("{field}: 期望 {expected}，实际 {actual}"));
            }
        }
        differences
    }
}

/// 对指定二进制执行 `--version` 并与期望构建比对。
pub(crate) fn check_binary(path: &Path, expectation: &BuildExpectation) -> BuildCheck {
    into_check(probe_build(path), expectation)
}

fn into_check(
    probed: Result<BuildReport, ProbeError>,
    expectation: &BuildExpectation,
) -> BuildCheck {
    match probed {
        Ok(report) => {
            let differences = expectation.compare(&report);
            let verdict = if differences.is_empty() {
                BuildVerdict::Match
            } else {
                BuildVerdict::Mismatch { differences }
            };
            BuildCheck {
                verdict,
                actual: Some(report),
            }
        }
        Err(error) => BuildCheck {
            verdict: BuildVerdict::Unparseable {
                reason: error.message(),
            },
            actual: None,
        },
    }
}

/// 错误文案里附带的输出片段，避免把整段输出塞进提示。
fn excerpt(text: &str) -> String {
    const LIMIT: usize = 200;
    let trimmed = text.trim();
    let cut: String = trimmed.chars().take(LIMIT).collect();
    if trimmed.chars().count() > LIMIT {
        format!("{cut}…")
    } else if cut.is_empty() {
        "（空）".to_string()
    } else {
        cut
    }
}

/// TNG 二进制在应用数据目录中的存放子目录。
pub(crate) fn tng_binary_dir(app_data_dir: &Path) -> std::path::PathBuf {
    app_data_dir.join("tng")
}

/// 应用数据目录中 TNG 二进制的文件名（Windows 带 `.exe`）。
pub(crate) fn tng_binary_file_name() -> &'static str {
    if cfg!(windows) { "tng.exe" } else { "tng" }
}

/// 应用数据目录中 TNG 二进制的完整落点。只做路径拼接，不判断文件是否存在。
pub(crate) fn tng_binary_path(app_data_dir: &Path) -> std::path::PathBuf {
    tng_binary_dir(app_data_dir).join(tng_binary_file_name())
}

/// TNG 二进制的三态：未安装 / 可用 / 校验失败。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum TngBinaryState {
    NotInstalled,
    Ready,
    Invalid,
}

/// 二进制的当前状态：供设置页与概览展示，并作为是否允许启动的依据。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TngBinaryStatus {
    pub(crate) state: TngBinaryState,
    pub(crate) path: String,
    pub(crate) expected: BuildExpectation,
    pub(crate) actual: Option<BuildReport>,
    /// 校验失败原因（期望 vs 实际，或探测失败说明）；可用时为 `None`。
    pub(crate) reason: Option<String>,
}

impl TngBinaryStatus {
    pub(crate) fn is_ready(&self) -> bool {
        self.state == TngBinaryState::Ready
    }

    /// 未安装状态：应用数据目录中没有二进制。
    pub(crate) fn not_installed(path: &Path, expectation: BuildExpectation) -> Self {
        Self {
            state: TngBinaryState::NotInstalled,
            path: path.to_string_lossy().into_owned(),
            expected: expectation,
            actual: None,
            reason: None,
        }
    }
}

/// 计算二进制当前状态：文件缺失即"未安装"，否则以 `--version` 复验并落定为
/// "可用"或"校验失败"。校验失败绝不删除文件。
pub(crate) fn compute_status(path: &Path, expectation: &BuildExpectation) -> TngBinaryStatus {
    if !path.exists() {
        return TngBinaryStatus::not_installed(path, expectation.clone());
    }
    let path_text = path.to_string_lossy().into_owned();

    let check = check_binary(path, expectation);
    let state = if check.is_match() {
        TngBinaryState::Ready
    } else {
        TngBinaryState::Invalid
    };
    // 先取 reason 再移动 actual，避免部分移动。
    let reason = check.reason();
    TngBinaryStatus {
        state,
        path: path_text,
        expected: expectation.clone(),
        actual: check.actual,
        reason,
    }
}

/// 校验并安装用户选定的文件为应用数据目录中的 TNG 二进制。
///
/// 顺序是「拷贝到临时文件 → 补齐执行位 → 对临时副本校验 → 原子替换」：
/// - 源文件只被读取，绝不修改（用户可能从 `git show`/下载得到无执行位的文件）；
/// - 校验对象是补齐执行位后的临时副本，因此不要求源文件自带执行位；
/// - 校验不通过时删除临时文件，目标位置现有的二进制完全不受影响。
pub(crate) fn install_binary(
    source: &Path,
    target: &Path,
    expectation: &BuildExpectation,
) -> Result<BuildReport, String> {
    let dir = target
        .parent()
        .ok_or_else(|| "目标路径缺少父目录".to_string())?;
    std::fs::create_dir_all(dir).map_err(|error| format!("创建二进制目录失败: {error}"))?;

    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("tng");
    let temp = dir.join(format!("{name}.tmp"));
    let cleanup = |error: String| {
        let _ = std::fs::remove_file(&temp);
        error
    };

    std::fs::copy(source, &temp).map_err(|error| cleanup(format!("读取所选文件失败: {error}")))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755))
            .map_err(|error| cleanup(format!("设置执行权限失败: {error}")))?;
    }

    let check = check_binary(&temp, expectation);
    if !check.is_match() {
        let reason = check
            .reason()
            .unwrap_or_else(|| "构建信息不可用".to_string());
        return Err(cleanup(format!("该文件与期望构建不匹配：{reason}")));
    }
    let report = check.actual.expect("匹配的校验结果必含实际构建");

    std::fs::rename(&temp, target).map_err(|error| cleanup(format!("替换二进制失败: {error}")))?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{
        BuildExpectation, ProbeError, TngBinaryState, check_binary, compute_status, install_binary,
        parse_version_output, probe_build, probe_build_with_timeout, tng_binary_dir,
        tng_binary_file_name, tng_binary_path,
    };
    use crate::test_support::test_dir;

    #[test]
    fn version_output_parses_head_and_known_keys_only() {
        let standard = "tng 2.9.0\nbranch:fix-ohttp-tpm-client-claims\n\
                        commit_hash:2ae1768\nbuild_time:2026-12-11 12:02:40 +08:00\n\
                        build_env:rustc 1.89.0\n";
        let report = parse_version_output(standard).unwrap();
        assert_eq!(report.version, "2.9.0");
        assert_eq!(
            report.branch.as_deref(),
            Some("fix-ohttp-tpm-client-claims")
        );
        assert_eq!(report.commit.as_deref(), Some("2ae1768"));

        // 版本行仍须在首个非空行；其后 key 行顺序打乱、含未知 key、空值视为缺失。
        let reordered = "\n\ntng 2.9.0\ncommit_hash:abc123\nunknown:ignored\nbranch:\n";
        let report = parse_version_output(reordered).unwrap();
        assert_eq!(report.version, "2.9.0");
        assert_eq!(report.branch, None);
        assert_eq!(report.commit.as_deref(), Some("abc123"));

        // 只有版本行。
        let minimal = parse_version_output("tng 2.9.0").unwrap();
        assert_eq!(minimal.branch, None);
        assert_eq!(minimal.commit, None);
    }

    #[test]
    fn version_output_without_head_line_is_unparseable() {
        assert!(parse_version_output("branch:main\ncommit_hash:abc").is_none());
        assert!(parse_version_output("").is_none());
        assert!(parse_version_output("tng").is_none());
        // 首行须以 `tng` 开头；带其他前缀的行不认。
        assert!(parse_version_output("tngx 2.9.0").is_none());
    }

    fn report(version: &str, branch: Option<&str>, commit: Option<&str>) -> super::BuildReport {
        super::BuildReport {
            version: version.to_string(),
            branch: branch.map(str::to_string),
            commit: commit.map(str::to_string),
        }
    }

    #[test]
    fn compare_matches_only_on_declared_fields() {
        let expectation = BuildExpectation::parse(r#"{"version":"2.9.0"}"#).unwrap();
        // 未声明指纹：同版本即匹配，指纹差异不影响。
        assert!(
            expectation
                .compare(&report("2.9.0", None, Some("other")))
                .is_empty()
        );

        let with_commit =
            BuildExpectation::parse(r#"{"version":"2.9.0","commit":"2ae1768"}"#).unwrap();
        assert!(
            with_commit
                .compare(&report("2.9.0", None, Some("2ae1768")))
                .is_empty()
        );
    }

    #[test]
    fn compare_reports_version_and_fingerprint_differences() {
        let expectation = BuildExpectation::parse(r#"{"version":"2.9.0"}"#).unwrap();
        let differences = expectation.compare(&report("2.9.1", None, None));
        assert_eq!(differences.len(), 1);
        assert!(differences[0].contains("版本"), "{differences:?}");
        assert!(differences[0].contains("2.9.1"), "{differences:?}");

        let with_commit =
            BuildExpectation::parse(r#"{"version":"2.9.0","commit":"2ae1768"}"#).unwrap();
        let differences = with_commit.compare(&report("2.9.0", None, Some("2cc387f")));
        assert_eq!(differences.len(), 1);
        assert!(differences[0].contains("commit"), "{differences:?}");

        // 期望声明了指纹但输出缺失该行，同样判为不匹配。
        let differences = with_commit.compare(&report("2.9.0", None, None));
        assert_eq!(differences.len(), 1);
        assert!(differences[0].contains("未提供"), "{differences:?}");
    }

    #[cfg(unix)]
    #[test]
    fn check_binary_reports_match_mismatch_and_unparseable() {
        let dir = test_dir("check-binary");
        let expectation = BuildExpectation::parse(r#"{"version":"2.9.0"}"#).unwrap();

        let good = stub_binary(&dir, "good", "printf 'tng 2.9.0\\ncommit_hash:2ae1768\\n'");
        let check = check_binary(&good, &expectation);
        assert!(check.is_match(), "{:?}", check.reason());
        assert_eq!(
            check.actual.as_ref().unwrap().commit.as_deref(),
            Some("2ae1768")
        );
        assert!(check.reason().is_none());

        let stale = stub_binary(&dir, "stale", "printf 'tng 2.8.0\\n'");
        let check = check_binary(&stale, &expectation);
        assert!(matches!(
            check.verdict,
            super::BuildVerdict::Mismatch { .. }
        ));
        assert!(check.reason().unwrap().contains("2.8.0"));

        let broken = stub_binary(&dir, "broken", "printf 'garbage\\n'");
        let check = check_binary(&broken, &expectation);
        assert!(matches!(
            check.verdict,
            super::BuildVerdict::Unparseable { .. }
        ));
        assert!(check.actual.is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn tng_binary_status_serializes_for_frontend() {
        let expectation = BuildExpectation::parse(r#"{"version":"2.9.0"}"#).unwrap();
        let status = super::TngBinaryStatus::not_installed(
            std::path::Path::new("/data/app/tng/tng"),
            expectation,
        );
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["state"], "notInstalled");
        assert_eq!(json["path"], "/data/app/tng/tng");
        assert_eq!(json["expected"]["version"], "2.9.0");
        assert!(json["actual"].is_null());
        assert!(json["reason"].is_null());
    }

    #[test]
    fn compute_status_reports_not_installed_for_missing_file() {
        let dir = test_dir("status-missing");
        let expectation = BuildExpectation::parse(r#"{"version":"2.9.0"}"#).unwrap();
        let status = compute_status(&dir.join("tng"), &expectation);
        assert_eq!(status.state, TngBinaryState::NotInstalled);
        assert!(status.actual.is_none());
        assert!(status.reason.is_none());
        assert!(!status.is_ready());
        assert_eq!(status.expected.version, "2.9.0");
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn compute_status_reports_ready_with_actual_build() {
        let dir = test_dir("status-ready");
        let expectation = BuildExpectation::parse(r#"{"version":"2.9.0"}"#).unwrap();
        let bin = stub_binary(&dir, "tng", "printf 'tng 2.9.0\\ncommit_hash:2ae1768\\n'");

        let status = compute_status(&bin, &expectation);
        assert_eq!(status.state, TngBinaryState::Ready);
        assert!(status.is_ready());
        assert_eq!(
            status.actual.as_ref().unwrap().commit.as_deref(),
            Some("2ae1768")
        );
        assert!(status.reason.is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn compute_status_reports_invalid_with_expected_and_actual() {
        let dir = test_dir("status-invalid");
        let expectation = BuildExpectation::parse(r#"{"version":"2.9.0"}"#).unwrap();
        let bin = stub_binary(&dir, "tng", "printf 'tng 2.8.0\\n'");

        let status = compute_status(&bin, &expectation);
        assert_eq!(status.state, TngBinaryState::Invalid);
        assert!(!status.is_ready());
        assert_eq!(status.expected.version, "2.9.0");
        assert_eq!(status.actual.as_ref().unwrap().version, "2.8.0");
        let reason = status.reason.unwrap();
        assert!(reason.contains("2.8.0"), "{reason}");
        assert!(bin.exists(), "校验失败不得删除文件");
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn compute_status_keeps_actual_empty_when_file_cannot_run() {
        use std::os::unix::fs::PermissionsExt;

        let dir = test_dir("status-unrunnable");
        let expectation = BuildExpectation::parse(r#"{"version":"2.9.0"}"#).unwrap();
        let bin = dir.join("tng");
        fs::write(&bin, b"not an executable").unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o644)).unwrap();

        let status = compute_status(&bin, &expectation);
        assert_eq!(status.state, TngBinaryState::Invalid);
        assert!(status.actual.is_none(), "无法执行时不应有实际构建");
        assert!(status.reason.is_some());
        assert!(bin.exists(), "校验失败不得删除文件");
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn reverify_catches_binary_replaced_after_startup() {
        let dir = test_dir("reverify-replaced");
        let expectation = BuildExpectation::parse(r#"{"version":"2.9.0"}"#).unwrap();
        let target = dir.join("tng").join("tng");
        let good = stub_binary(&dir, "good", "printf 'tng 2.9.0\\n'");
        install_binary(&good, &target, &expectation).unwrap();
        assert!(compute_status(&target, &expectation).is_ready());

        // 启动后二进制被替换为不匹配构建：拉起前复验必须判为不可用。
        let bad = stub_binary(&dir, "bad", "printf 'tng 2.8.0\\n'");
        fs::copy(&bad, &target).unwrap();
        let status = compute_status(&target, &expectation);
        assert_eq!(status.state, TngBinaryState::Invalid);
        assert!(!status.is_ready());
        assert!(status.reason.unwrap().contains("2.8.0"));
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    fn temp_files_in(dir: &std::path::Path) -> Vec<String> {
        fs::read_dir(dir)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .filter(|name| name.contains(".tmp"))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[cfg(unix)]
    #[test]
    fn install_binary_copies_valid_binary_and_marks_it_executable() {
        use std::os::unix::fs::PermissionsExt;

        let dir = test_dir("install-first");
        let expectation = BuildExpectation::parse(r#"{"version":"2.9.0"}"#).unwrap();
        let source = stub_binary(
            &dir,
            "candidate",
            "printf 'tng 2.9.0\\ncommit_hash:2ae1768\\n'",
        );
        let target = dir.join("tng").join("tng");

        let report = install_binary(&source, &target, &expectation).unwrap();
        assert_eq!(report.version, "2.9.0");
        assert_eq!(report.commit.as_deref(), Some("2ae1768"));
        assert!(target.exists());
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o755
        );
        // 安装后的目标自身也能通过同一套校验。
        assert!(check_binary(&target, &expectation).is_match());
        assert!(temp_files_in(target.parent().unwrap()).is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn install_binary_replaces_previous_file_without_leftovers() {
        let dir = test_dir("install-replace");
        let expectation = BuildExpectation::parse(r#"{"version":"2.9.0"}"#).unwrap();
        let source = stub_binary(&dir, "candidate", "printf 'tng 2.9.0\\n'");
        let target = dir.join("tng").join("tng");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, b"stale-binary").unwrap();

        install_binary(&source, &target, &expectation).unwrap();
        let installed = fs::read_to_string(&target).unwrap();
        assert!(installed.contains("tng 2.9.0"), "{installed}");
        assert!(!installed.contains("stale-binary"), "{installed}");
        assert!(temp_files_in(target.parent().unwrap()).is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn install_binary_accepts_source_without_exec_permission() {
        use std::os::unix::fs::PermissionsExt;

        let dir = test_dir("install-noexec");
        let expectation = BuildExpectation::parse(r#"{"version":"2.9.0"}"#).unwrap();
        let source = stub_binary(&dir, "candidate", "printf 'tng 2.9.0\\n'");
        // 模拟 `git show > file` / 解压后丢失执行位的情形。
        fs::set_permissions(&source, fs::Permissions::from_mode(0o644)).unwrap();
        let target = dir.join("tng").join("tng");

        let report = install_binary(&source, &target, &expectation)
            .expect("源文件无执行位时也应由临时副本完成校验与安装");
        assert_eq!(report.version, "2.9.0");
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o755
        );
        // 源文件本身不被修改。
        assert_eq!(
            fs::metadata(&source).unwrap().permissions().mode() & 0o777,
            0o644
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn install_binary_rejects_mismatch_without_touching_target() {
        let dir = test_dir("install-reject");
        let expectation = BuildExpectation::parse(r#"{"version":"2.9.0"}"#).unwrap();
        let source = stub_binary(&dir, "candidate", "printf 'tng 2.8.0\\n'");
        let target = dir.join("tng").join("tng");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, b"keep-me").unwrap();

        let error = install_binary(&source, &target, &expectation).unwrap_err();
        assert!(error.contains("2.8.0"), "{error}");
        assert_eq!(fs::read_to_string(&target).unwrap(), "keep-me");
        assert!(temp_files_in(target.parent().unwrap()).is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    fn stub_binary(dir: &std::path::Path, name: &str, body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn probe_build_reads_standard_output() {
        let dir = test_dir("probe-standard");
        let bin = stub_binary(
            &dir,
            "tng",
            "printf 'tng 2.9.0\\nbranch:fix-x\\ncommit_hash:2ae1768\\n'",
        );
        let report = probe_build(&bin).unwrap();
        assert_eq!(report.version, "2.9.0");
        assert_eq!(report.branch.as_deref(), Some("fix-x"));
        assert_eq!(report.commit.as_deref(), Some("2ae1768"));
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn probe_build_reports_unparseable_output() {
        let dir = test_dir("probe-unparseable");
        let bin = stub_binary(&dir, "tng", "printf 'not a version line\\n'");
        let error = probe_build(&bin).unwrap_err();
        assert!(matches!(error, ProbeError::Unparseable(_)), "{error:?}");
        assert!(error.message().contains("解析"), "{}", error.message());
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn probe_build_truncates_oversized_output_and_still_parses() {
        let dir = test_dir("probe-oversized");
        let bin = stub_binary(
            &dir,
            "tng",
            "printf 'tng 2.9.0\\n'; yes filler | head -c 100000",
        );
        let report = probe_build(&bin).unwrap();
        assert_eq!(report.version, "2.9.0");
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn probe_build_times_out_and_kills_the_child() {
        let dir = test_dir("probe-timeout");
        let bin = stub_binary(&dir, "tng", "sleep 30");
        let started = std::time::Instant::now();
        let error =
            probe_build_with_timeout(&bin, std::time::Duration::from_millis(200)).unwrap_err();
        assert_eq!(error, ProbeError::Timeout);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "超时后须及时返回"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn build_expectation_parses_full_and_minimal_records() {
        let full = BuildExpectation::parse(
            r#"{"version":"2.9.0","branch":"fix-ohttp-tpm-client-claims","commit":"2ae1768"}"#,
        )
        .unwrap();
        assert_eq!(full.version, "2.9.0");
        assert_eq!(full.branch.as_deref(), Some("fix-ohttp-tpm-client-claims"));
        assert_eq!(full.commit.as_deref(), Some("2ae1768"));

        // 只声明版本：指纹不参与校验。
        let minimal = BuildExpectation::parse(r#"{"version":"2.9.0"}"#).unwrap();
        assert_eq!(minimal.version, "2.9.0");
        assert_eq!(minimal.branch, None);
        assert_eq!(minimal.commit, None);

        // 空白与空串等同未声明。
        let blank = BuildExpectation::parse(r#"{"version":" 2.9.0 ","branch":"  "}"#).unwrap();
        assert_eq!(blank.version, "2.9.0");
        assert_eq!(blank.branch, None);
    }

    #[test]
    fn build_expectation_rejects_missing_version_and_invalid_json() {
        let missing = BuildExpectation::parse(r#"{"branch":"main"}"#).unwrap_err();
        assert!(
            missing.contains("version"),
            "错误应指出缺少 version: {missing}"
        );

        let empty = BuildExpectation::parse(r#"{"version":"   "}"#).unwrap_err();
        assert!(empty.contains("version"));

        let invalid = BuildExpectation::parse("{not-json").unwrap_err();
        assert!(invalid.contains("JSON"), "错误应指出 JSON 非法: {invalid}");
    }

    #[test]
    fn tng_build_record_parses() {
        let embedded = BuildExpectation::embedded();
        assert!(!embedded.version.is_empty());
    }

    #[test]
    fn tng_binary_path_lives_in_app_data_dir_tng_subdir() {
        let root = std::path::Path::new("/data/app");
        assert_eq!(tng_binary_dir(root), root.join("tng"));
        assert_eq!(
            tng_binary_path(root),
            root.join("tng").join(tng_binary_file_name())
        );

        // 平台命名：Windows 带 .exe，其余为 tng。
        if cfg!(windows) {
            assert_eq!(tng_binary_file_name(), "tng.exe");
        } else {
            assert_eq!(tng_binary_file_name(), "tng");
        }
    }
}
