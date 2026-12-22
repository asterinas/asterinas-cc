//! 进程契约（A）与捕获契约（C）。
//!
//! - `spawn_managed`：在新进程组里拉起子进程，stdout/stderr 按行捕获进 `BoundedLog`。
//! - `kill_group`：终止整个进程组/进程树（重启时先杀旧进程，避免泄漏孙进程）。
//!   Unix 用组信号 SIGTERM；Windows 用 `taskkill /T /F` 按进程树强杀。
//! - `TngSupervisor`：组合上面两者，封装 `tng launch -c … --log-file …` 的启停。

use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command as TokioCommand};

use crate::log::BoundedLog;

#[cfg(windows)]
use {
    std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
    windows_sys::Win32::{
        Foundation::HANDLE,
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
            Threading::{
                OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
            },
        },
    },
};

/// Windows 平台必须从父进程继承的系统变量封闭枚举（清空环境后只回填这三项）。
///
/// - `SystemRoot`：Winsock 按它定位 provider DLL，缺失即 `os error 10106`（`windir`
///   与 `SystemDrive` 都不能替代）。
/// - `TEMP` / `TMP`：tng 内嵌 `tee-user-sdk.dll` 落盘解压用的临时目录，缺失即
///   `os error 5`；两者任一存在即可，都列是为了不依赖父进程具体设置了哪一个。
///
/// `PATH`、`windir`、`SystemDrive`、`USERPROFILE`、`LOCALAPPDATA`、`APPDATA` 均不在此列，
/// 也不得注入。改这个清单必须同步改 `openspec/specs/gui-shell/spec.md` 的
/// 「tng 子进程环境隔离与注入白名单」与 Windows 侧单测。
#[cfg(windows)]
const WINDOWS_SYSTEM_ENV: [&str; 3] = ["SystemRoot", "TEMP", "TMP"];

/// 一次被托管拉起的子进程：句柄 + pid + 进程组 id。
pub struct ManagedChild {
    pub child: Child,
    pub pid: u32,
    pub pgid: i32,
    log_tasks: Vec<tokio::task::JoinHandle<()>>,
    /// Windows: tng 所在的 Job Object 句柄（KILL_ON_JOB_CLOSE）。句柄随 ManagedChild 存活，
    /// drop（重启替换 / 进程退出 / 崩溃）时关闭句柄 → 内核自动杀整组 tng。建失败则 None。
    #[cfg(windows)]
    pub job: Option<OwnedHandle>,
}

/// 在新进程组里拉起 `command`，stdout/stderr 管道捕获进共享 `log`。
///
/// 子进程自成一组（pgid == pid），便于整组终止：
/// Unix 设 process_group(0)；Windows 设 CREATE_NEW_PROCESS_GROUP（组长 pid 即组 id）。
pub async fn spawn_managed(
    mut command: TokioCommand,
    log: Arc<Mutex<BoundedLog>>,
) -> io::Result<ManagedChild> {
    #[cfg(unix)]
    command.process_group(0);
    #[cfg(windows)]
    {
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000; // 不给子进程弹控制台黑窗
        command.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
    command.stdout(std::process::Stdio::piped());
    command.stderr(std::process::Stdio::piped());
    command.stdin(std::process::Stdio::null());

    let mut child = command.spawn()?;
    let pid = child.id().ok_or_else(|| io::Error::other("子进程无 pid"))?;

    let mut log_tasks = Vec::with_capacity(2);
    if let Some(stdout) = child.stdout.take() {
        let log = log.clone();
        log_tasks.push(tokio::spawn(async move {
            read_lines(stdout, log).await;
        }));
    }
    if let Some(stderr) = child.stderr.take() {
        let log = log.clone();
        log_tasks.push(tokio::spawn(async move {
            read_lines(stderr, log).await;
        }));
    }

    // Windows: 把 tng 指派进 Job Object（KILL_ON_JOB_CLOSE），使其随 客户端 同步退出（含崩溃）。
    #[cfg(windows)]
    let job = create_and_assign_job(pid).ok();

    Ok(ManagedChild {
        child,
        pid,
        pgid: pid as i32,
        log_tasks,
        #[cfg(windows)]
        job,
    })
}

/// Windows：创建带 `KILL_ON_JOB_CLOSE` 的 Job Object 并把 `pid` 指派进去。
/// 返回的句柄存活期间进程在 job 内；句柄一关（drop / 进程退出）内核即杀整组。
#[cfg(windows)]
fn create_and_assign_job(pid: u32) -> io::Result<OwnedHandle> {
    unsafe {
        let raw_job: HANDLE = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw_job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(raw_job);

        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set_ok = SetInformationJobObject(
            job.as_raw_handle() as HANDLE,
            JobObjectExtendedLimitInformation,
            &mut info as *mut _ as *mut _,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if set_ok == 0 {
            return Err(io::Error::last_os_error());
        }

        let raw_proc = OpenProcess(
            PROCESS_SET_QUOTA | PROCESS_TERMINATE | PROCESS_QUERY_INFORMATION,
            0,
            pid,
        );
        if raw_proc.is_null() {
            return Err(io::Error::last_os_error());
        }
        let proc = OwnedHandle::from_raw_handle(raw_proc);

        let assign_ok =
            AssignProcessToJobObject(job.as_raw_handle() as HANDLE, proc.as_raw_handle());
        if assign_ok == 0 {
            return Err(io::Error::last_os_error());
        }

        // 进程已指派，proc 句柄不再需要；关闭之。job 句柄随返回值存活。
        drop(proc);
        Ok(job)
    }
}

/// 终止 `pgid` 对应的整组（Unix）/整棵进程树（Windows，pgid == 组长 pid）。
pub fn kill_group(pgid: i32) -> io::Result<()> {
    if pgid <= 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "pgid 必须为正"));
    }

    #[cfg(unix)]
    {
        // SAFETY: libc::kill 是线程安全的 C 接口；负 pid 对应进程组信号。
        let r = unsafe { libc::kill(-pgid, libc::SIGTERM) };
        if r == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW：GUI 子系统下不闪出控制台窗口。
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("taskkill")
            .args(["/PID", &pgid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()?;
        if out.status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "taskkill: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )))
        }
    }
}

async fn read_lines<R>(stream: R, log: Arc<Mutex<BoundedLog>>)
where
    R: tokio::io::AsyncRead + Unpin,
{
    let mut reader = BufReader::new(stream).lines();
    while let Ok(Some(line)) = reader.next_line().await {
        if let Ok(mut g) = log.lock() {
            g.push(line);
        }
    }
}

/// 封装 `tng launch …` 的启停，持有共享日志与唯一的 tng 二进制路径。
///
/// 单槽位：远程证明开/关共用同一份二进制——`ra_required` 只影响配置与子进程
/// 环境变量，不改变所使用的程序。
pub struct TngSupervisor {
    bin: String,
    rust_log: String,
    log: Arc<Mutex<BoundedLog>>,
    log_cap: usize,
    managed: Option<ManagedChild>,
}

impl TngSupervisor {
    pub fn new(bin: impl Into<String>, log_cap: usize) -> Self {
        Self {
            bin: bin.into(),
            rust_log: "info".to_string(),
            log: Arc::new(Mutex::new(BoundedLog::new(log_cap))),
            log_cap,
            managed: None,
        }
    }

    /// 当前使用的 tng 二进制路径（由调用方在启动复验后提供）。
    pub fn bin(&self) -> &str {
        &self.bin
    }

    /// 共享日志的快照（前端只读输出区）。
    pub fn log_snapshot(&self) -> Vec<String> {
        self.log.lock().map(|g| g.snapshot()).unwrap_or_default()
    }

    /// spawn 前确保 `bin` 可执行：无 owner 执行位则尝试补上；失败（如缺 chmod 权限）则忽略，
    /// 由后续 spawn 自然报错。Windows 无执行位概念，空操作。RA 版二进制入库无执行位
    /// （git 亦不记录执行位），运行期由本函数对选定的 bin 自动补位。
    #[cfg(unix)]
    fn ensure_executable(&self, bin: &str) {
        use std::os::unix::fs::PermissionsExt;
        let p = Path::new(bin);
        let Ok(meta) = std::fs::metadata(p) else {
            return;
        };
        if !meta.is_file() {
            return;
        }
        let mode = meta.permissions().mode();
        if mode & 0o100 == 0 {
            // 既无 owner 执行位：补 u/g/o 执行位（保留原读写位）。chmod 失败（无权限）则忽略。
            let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode | 0o111));
        }
    }

    #[cfg(not(unix))]
    fn ensure_executable(&self, _bin: &str) {}

    /// Build the `tng launch --config-content <json>` command (no `--log-file`, so tng
    /// logs go to stdout, are captured by `get_output` and stay visible in the UI; kept
    /// unit-testable). The config is never persisted and is handed to the child process
    /// directly. An RA launch must carry the RVS URL; a non-RA launch must not inject
    /// `RATS_TEE_VERIFIER_URL`.
    ///
    /// The child environment is cleared as a whole first and then filled with the business
    /// whitelist plus, on Windows only, the `WINDOWS_SYSTEM_ENV` enumeration (see
    /// [`Self::apply_child_env`]). Other parent variables (`RVS_API_KEY`, `HTTPS_PROXY`,
    /// `RV_CACHE_RA_KEY`, ...) are never forwarded, which rules out input paths the GUI
    /// cannot see.
    fn build_command(
        &self,
        config_content: &str,
        ra_required: bool,
        rvs_url: Option<&str>,
        rvs_api_key: Option<&str>,
        evidence_ca: Option<&Path>,
    ) -> std::process::Command {
        let mut c = std::process::Command::new(&self.bin);
        c.arg("launch").arg("--config-content").arg(config_content);
        self.apply_child_env(&mut c, ra_required, rvs_url, rvs_api_key, evidence_ca);
        c
    }

    /// Child process environment: clear everything first, then inject two classes of
    /// variables.
    ///
    /// Class 1 — the business whitelist: `RUST_LOG` always; `RATS_TEE_VERIFIER_URL`,
    /// `RVS_API_KEY` (only when non-blank) and `TEE_USER_SDK_EVIDENCE_CA_FILE` only when
    /// the single ingress has remote attestation enabled.
    ///
    /// Class 2 — on Windows only, the closed enumeration `WINDOWS_SYSTEM_ENV`:
    /// `SystemRoot`, `TEMP`, `TMP` (each inherited from the parent only when present).
    /// `PATH`, `windir`, `SystemDrive`, `USERPROFILE`, `LOCALAPPDATA` and `APPDATA` are
    /// never injected, and non-Windows platforms inject no system variable at all.
    ///
    /// `env_clear()` must run before every `env()` call, because it also wipes the
    /// variables added so far. Parent variables outside both classes (`RV_CACHE_RA_KEY`,
    /// `HTTPS_PROXY`, `ITA_API_KEY`, ...) therefore never reach the child; a blank
    /// `RVS_API_KEY` is not injected at all.
    fn apply_child_env(
        &self,
        c: &mut std::process::Command,
        ra_required: bool,
        rvs_url: Option<&str>,
        rvs_api_key: Option<&str>,
        evidence_ca: Option<&Path>,
    ) {
        c.env_clear().env("RUST_LOG", &self.rust_log);
        // Windows 上 `env_clear()` 会连系统位置变量一起抹掉：缺 `SystemRoot` 时 Winsock
        // 找不到 provider DLL（os error 10106），缺 `TEMP`/`TMP` 时内嵌 `tee-user-sdk.dll`
        // 无法落盘解压（os error 5）。只回填枚举内、父进程确实存在的项，缺失不造值。
        #[cfg(windows)]
        for key in WINDOWS_SYSTEM_ENV {
            if let Some(value) = std::env::var_os(key) {
                c.env(key, value);
            }
        }
        if ra_required {
            let rvs_url = rvs_url.expect("launch 已保证 RA 启动携带 RVS 地址");
            c.env("RATS_TEE_VERIFIER_URL", rvs_url);
            if let Some(key) = rvs_api_key.map(str::trim).filter(|key| !key.is_empty()) {
                c.env("RVS_API_KEY", key);
            }
            if let Some(path) = evidence_ca {
                c.env("TEE_USER_SDK_EVIDENCE_CA_FILE", path);
            }
        }
    }

    /// 先杀旧进程（若有），再拉起新进程。`ra_required` 只决定是否注入远程证明相关
    /// 环境变量（以及是否要求 RVS 地址），不改变所使用的二进制。RA 启动必须携带非空
    /// RVS 地址；非 RA 启动忽略该值且不注入 RVS 环境变量。返回新子进程 pid。
    pub async fn launch(
        &mut self,
        config_content: &str,
        ra_required: bool,
        rvs_url: Option<&str>,
        rvs_api_key: Option<&str>,
        evidence_ca: Option<&Path>,
    ) -> io::Result<u32> {
        // `to_owned` 解除 self 借用，随后 `kill_current` 可取 &mut self。
        let bin = self.bin.clone();
        if ra_required {
            let Some(rvs_url) = rvs_url else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "开启远程证明时必须提供 RVS 地址",
                ));
            };
            if rvs_url.trim().is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "开启远程证明时 RVS 地址不能为空",
                ));
            }
        }
        self.kill_current().await?;
        // Readers can still drain logs from the previous child after it exits.
        self.log = Arc::new(Mutex::new(BoundedLog::new(self.log_cap)));
        // The config is no longer persisted, so record what this launch actually passed
        // to tng in the process log to keep it diagnosable.
        // The content carries no credentials (the RVS API Key travels only through the
        // environment), so logging it is safe.
        if let Ok(mut g) = self.log.lock() {
            g.push(format!(
                "tng 启动配置（--config-content）：{config_content}"
            ));
        }
        self.ensure_executable(&bin);
        let cmd = TokioCommand::from(self.build_command(
            config_content,
            ra_required,
            rvs_url,
            rvs_api_key,
            evidence_ca,
        ));
        let m = spawn_managed(cmd, self.log.clone()).await?;
        let pid = m.pid;
        self.managed = Some(m);
        Ok(pid)
    }

    /// 外部 CFCA 在启动期加载。确认就绪后再对外提供代理端口。
    pub async fn wait_for_ready(&mut self, control_port: u16) -> io::Result<()> {
        let ready = tokio::time::timeout(Duration::from_secs(10), async {
            while self.is_running() {
                if crate::status::probe_ready(control_port).await {
                    return true;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            false
        })
        .await;
        let cause = match ready {
            Ok(true) => return Ok(()),
            Ok(false) => "TNG 启动时退出",
            Err(_) => "等待 TNG 就绪超时",
        };

        let stopped = self.kill_current().await;
        let mut message = cause.to_owned();
        if let Some(detail) = self.log_snapshot().last() {
            message.push_str(&format!("\n{detail}"));
        }
        if let Err(error) = stopped {
            message.push_str(&format!("\n停止 TNG 失败: {error}"));
        }
        Err(io::Error::other(message))
    }

    /// 停止整个进程组并确认 TNG 已退出。失败时保留句柄供后续重试。
    pub async fn kill_current(&mut self) -> io::Result<()> {
        let Some(m) = self.managed.as_mut() else {
            return Ok(());
        };
        let _ = kill_group(m.pgid);
        let _ = m.child.start_kill();
        tokio::time::timeout(Duration::from_secs(5), m.child.wait())
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "等待 TNG 退出超时"))??;
        // Keep messages written immediately before the child exited.
        let _ = tokio::time::timeout(Duration::from_millis(200), async {
            for task in m.log_tasks.drain(..) {
                let _ = task.await;
            }
        })
        .await;
        self.managed = None;
        Ok(())
    }

    /// 子进程是否仍在运行。
    pub fn is_running(&mut self) -> bool {
        match &mut self.managed {
            Some(m) => matches!(m.child.try_wait(), Ok(None)),
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::time::Duration;

    /// 用一个能输出到 stdout/stderr 并持续运行的 shell 命令做替身。
    fn dummy_listen() -> TokioCommand {
        // 即便不是 tng，这里验证的是"新进程组 + 捕获 + 整组杀"这层机制。
        #[cfg(unix)]
        {
            let mut c = TokioCommand::new("sh");
            c.arg("-c")
                .arg("echo start; echo bad-field-on-stderr: >&2; echo to-stdout; exec sleep 30");
            c
        }
        #[cfg(windows)]
        {
            let mut c = TokioCommand::new("powershell");
            c.arg("-NoProfile").arg("-Command").arg(concat!(
                "'start'; ",
                "\"bad-field-on-stderr:\" | Write-Host; ",
                "'to-stdout' | Write-Host; ",
                "Start-Sleep -Seconds 30",
            ));
            c
        }
    }

    #[tokio::test]
    async fn capture_stdout_and_stderr() {
        let log = Arc::new(Mutex::new(BoundedLog::new(128)));
        // 这个替身立刻退出
        #[cfg(unix)]
        let c = {
            let mut c = TokioCommand::new("sh");
            c.arg("-c").arg("echo out-line; echo err-line >&2; exit 0");
            c
        };
        #[cfg(windows)]
        let c = {
            let mut c = TokioCommand::new("cmd");
            c.arg("/C").arg("echo out-line& echo err-line 1>&2");
            c
        };
        let mut m = spawn_managed(c, log.clone()).await.unwrap();
        // 等它退出 + 读任务读完
        let _ = m.child.wait().await;
        tokio::time::sleep(Duration::from_millis(100)).await;

        let snap = log.lock().unwrap().snapshot().join("\n");
        assert!(snap.contains("out-line"), "捕获: {snap}");
        assert!(snap.contains("err-line"), "捕获: {snap}");
    }

    #[tokio::test]
    async fn kill_group_terminates_process() {
        let log = Arc::new(Mutex::new(BoundedLog::new(128)));
        let mut m = spawn_managed(dummy_listen(), log.clone()).await.unwrap();
        // 进程应活着：try_wait 返回 None 表示尚未退出
        assert!(matches!(m.child.try_wait(), Ok(None)), "子进程应存活");

        kill_group(m.pgid).unwrap();
        // 整组终止后再 reap，避免僵尸让存活检查误判
        let _ = m.child.start_kill();
        let _ = m.child.wait().await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        // reap 之后 kill(pid,0) 应当 ESRCH
        #[cfg(unix)]
        {
            let pid = m.pid as i32;
            let still_alive = unsafe { libc::kill(pid, 0) } == 0;
            assert!(!still_alive, "进程组杀后子进程仍存活 pid={pid}");
        }
        // Windows 无僵尸概念：wait 返回即已退出
        #[cfg(windows)]
        assert!(m.child.try_wait().unwrap().is_some());
    }

    #[test]
    fn build_command_args_are_correct() {
        let sup = TngSupervisor::new("tng", 64);
        let cmd = sup.build_command(r#"{"a":1}"#, false, None, None, None);
        assert_eq!(cmd.get_program(), OsStr::new("tng"));
        // Exact equality also proves there is no `-c` and no `--config-file`: the config
        // only travels through --config-content.
        assert_eq!(
            cmd.get_args().collect::<Vec<_>>(),
            vec![
                OsStr::new("launch"),
                OsStr::new("--config-content"),
                OsStr::new(r#"{"a":1}"#),
            ]
        );
    }

    #[test]
    fn build_command_injects_exact_rvs_url_only_for_ra_launch() {
        let sup = TngSupervisor::new("tng", 64);
        const RVS_URL: &str = "https://private-rvs.example.com:8443";
        const RVS_ENV: &str = "RATS_TEE_VERIFIER_URL";

        let ra_cmd = sup.build_command("{}", true, Some(RVS_URL), None, None);
        let ra_value = ra_cmd
            .get_envs()
            .find(|(key, _)| *key == OsStr::new(RVS_ENV))
            .and_then(|(_, value)| value);
        assert_eq!(ra_value, Some(OsStr::new(RVS_URL)));

        let nora_cmd = sup.build_command("{}", false, Some(RVS_URL), None, None);
        assert!(
            nora_cmd
                .get_envs()
                .all(|(key, _)| *key != *OsStr::new(RVS_ENV)),
            "非 RA 启动不得注入 RVS 地址"
        );
    }

    #[test]
    fn build_command_passes_managed_evidence_ca_only_to_ra_child() {
        let sup = TngSupervisor::new("tng", 64);
        let config = "{}";
        let path = Path::new("/Application Support/certificates/cfca/original");
        let rvs = Some("https://rvs.example.com");
        for (ra_required, managed, expected) in [
            (true, Some(path), Some(path.as_os_str())),
            (false, Some(path), None),
            (true, None, None),
        ] {
            let cmd = sup.build_command(config, ra_required, rvs, None, managed);
            let actual = cmd
                .get_envs()
                .find(|(key, _)| *key == OsStr::new("TEE_USER_SDK_EVIDENCE_CA_FILE"))
                .map(|(_, value)| value);
            // After env_clear an uninjected key is absent rather than removed, so flatten
            // normalizes both cases.
            assert_eq!(actual.flatten(), expected);
            // The environment is cleared as a whole: the parent PEM variable cannot reach the
            // child in any form.
            assert!(
                cmd.get_envs()
                    .all(|(key, _)| key != OsStr::new("TEE_USER_SDK_EVIDENCE_CA_PEM"))
            );
        }
    }

    /// Prove the environment is cleared using the real output of the `env` command: the
    /// test process itself carries PATH/HOME, and if `env_clear()` stopped working those
    /// variables would show up in the output.
    #[cfg(unix)]
    #[test]
    fn child_env_is_cleared_to_whitelist_only() {
        let sup = TngSupervisor::new("tng", 64);
        // Invoke the env executable directly so the shell cannot inject PWD/SHLVL/_ and
        // disturb the assertions.
        let mut cmd = std::process::Command::new("env");
        sup.apply_child_env(
            &mut cmd,
            true,
            Some("https://rvs.example.com"),
            Some("  adm-key  "),
            None,
        );
        let output = cmd.output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        let mut names: Vec<&str> = text
            .lines()
            .filter_map(|line| line.split('=').next())
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            vec!["RATS_TEE_VERIFIER_URL", "RUST_LOG", "RVS_API_KEY"],
            "子进程环境应恰为白名单项: {text}"
        );
        assert!(text.contains("RVS_API_KEY=adm-key"), "值应被 trim: {text}");
        assert!(!text.contains("PATH="), "父进程 PATH 不得透传: {text}");
    }

    #[cfg(unix)]
    #[test]
    fn child_env_omits_empty_rvs_api_key_and_ra_vars_when_not_required() {
        let sup = TngSupervisor::new("tng", 64);

        let mut ra = std::process::Command::new("env");
        sup.apply_child_env(
            &mut ra,
            true,
            Some("https://rvs.example.com"),
            Some("   "),
            None,
        );
        let ra_text = String::from_utf8_lossy(&ra.output().unwrap().stdout).into_owned();
        assert!(
            !ra_text.contains("RVS_API_KEY"),
            "空白 Key 不得注入: {ra_text}"
        );

        let mut nora = std::process::Command::new("env");
        sup.apply_child_env(
            &mut nora,
            false,
            Some("https://rvs.example.com"),
            Some("adm-key"),
            None,
        );
        let nora_text = String::from_utf8_lossy(&nora.output().unwrap().stdout).into_owned();
        assert_eq!(
            nora_text.trim(),
            "RUST_LOG=info",
            "RA 关时只应有 RUST_LOG: {nora_text}"
        );
    }

    /// Windows: prove the child environment is the business whitelist plus the
    /// [`WINDOWS_SYSTEM_ENV`] enumeration and nothing else. `cmd /c set` prints the real
    /// child environment, and the test process itself carries `PATH`/`windir`/
    /// `USERPROFILE`/`APPDATA`/`LOCALAPPDATA`/`SystemDrive`, so a broken `env_clear()` or
    /// an over-wide enumeration fails here.
    #[cfg(windows)]
    #[test]
    fn child_env_keeps_windows_system_vars_only() {
        let sup = TngSupervisor::new("tng", 64);
        let mut cmd = std::process::Command::new("cmd");
        cmd.args(["/c", "set"]);
        sup.apply_child_env(
            &mut cmd,
            true,
            Some("https://rvs.example.com"),
            Some("  adm-key  "),
            None,
        );
        let output = cmd.output().unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();

        let mut names: Vec<String> = text
            .lines()
            .filter_map(|line| {
                line.split_once('=')
                    .map(|(name, _)| name.to_ascii_uppercase())
            })
            .collect();
        names.sort_unstable();

        // 期望集合 = 业务白名单 ∪ 父进程实际存在的枚举系统变量。
        let mut expected: Vec<String> = vec![
            "RATS_TEE_VERIFIER_URL".to_owned(),
            "RUST_LOG".to_owned(),
            "RVS_API_KEY".to_owned(),
        ];
        for key in WINDOWS_SYSTEM_ENV {
            if std::env::var_os(key).is_some() {
                expected.push(key.to_ascii_uppercase());
            }
        }
        expected.sort_unstable();
        assert_eq!(
            names, expected,
            "子进程环境应恰为业务白名单与 Windows 系统变量枚举: {text}"
        );
        assert!(
            text.lines().any(|line| line == "RVS_API_KEY=adm-key"),
            "值应被 trim: {text}"
        );
        for forbidden in [
            "PATH",
            "windir",
            "SystemDrive",
            "USERPROFILE",
            "LOCALAPPDATA",
            "APPDATA",
        ] {
            assert!(
                !names
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(forbidden)),
                "枚举外父进程变量 {forbidden} 不得透传: {text}"
            );
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn startup_failure_reports_tng_certificate_error_before_proxy_can_start() {
        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("tng");
        std::fs::write(
            &binary,
            "#!/bin/sh\necho 'invalid evidence CA' >&2\nexit 1\n",
        )
        .unwrap();
        let mut sup = TngSupervisor::new(binary.to_str().unwrap(), 64);
        sup.launch(
            "{}",
            true,
            Some("https://rvs.example.com"),
            None,
            Some(&dir.path().join("external CA")),
        )
        .await
        .unwrap();
        let control = crate::config::pick_free_port().unwrap();
        let error = sup.wait_for_ready(control).await.unwrap_err();
        assert!(error.to_string().contains("invalid evidence CA"));
        assert!(!sup.is_running());
    }

    #[tokio::test]
    async fn launch_rejects_missing_or_empty_rvs_url_for_ra() {
        let mut sup = TngSupervisor::new("true", 64);
        let missing = sup.launch("{}", true, None, None, None).await.unwrap_err();
        assert!(missing.to_string().contains("RVS 地址"));

        let empty = sup
            .launch("{}", true, Some("  "), None, None)
            .await
            .unwrap_err();
        assert!(empty.to_string().contains("不能为空"));
    }

    #[test]
    fn bin_reflects_construction() {
        let sup = TngSupervisor::new("/data/tng/tng", 64);
        assert_eq!(sup.bin(), "/data/tng/tng");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn launch_uses_the_same_bin_regardless_of_ra_switch() {
        // 单槽位：远程证明开/关共用同一份二进制，RA 只改变环境变量注入。
        let mut sup = TngSupervisor::new("true", 64);
        sup.launch("{}", false, None, None, None)
            .await
            .expect("RA 关应能用该二进制启动");
        sup.launch(
            "{}",
            true,
            Some("https://private-rvs.example.com:8443"),
            None,
            None,
        )
        .await
        .expect("RA 开应能用同一二进制启动");
        assert_eq!(sup.bin(), "true", "RA 开关不得改变所使用的二进制");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn launch_records_passed_config_in_process_log() {
        // The config is no longer persisted, so the log is the only place that confirms
        // afterwards what the last launch passed.
        let mut sup = TngSupervisor::new("true", 64);
        sup.launch(r#"{"add_ingress":[]}"#, false, None, None, None)
            .await
            .unwrap();
        let snapshot = sup.log_snapshot().join("\n");
        assert!(
            snapshot.contains(r#"{"add_ingress":[]}"#),
            "进程日志应包含本次传入的配置: {snapshot}"
        );
    }
}
