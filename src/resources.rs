//! tng 随包二进制资源解析与平台映射。

use tauri::Manager;

/// 普通版 tng（远程证明全关时使用）的随包资源名：Windows 为 `tng-nora.exe`、其余平台
/// 为 `tng-nora`。CI release 下载官方 tng 产物后放此名——与 RA 版的 `tng.exe` 撞名规避。
pub(crate) fn tng_nora_resource_name_for(os: &str) -> &'static str {
    match os {
        "windows" => "tng-nora.exe",
        _ => "tng-nora",
    }
}

pub(crate) fn tng_nora_resource_name() -> &'static str {
    tng_nora_resource_name_for(std::env::consts::OS)
}

/// RA 版 tng（任一条 ingress 开远程证明时使用）的资源名平台映射——与直接入库
/// `resources/` 的 4 个文件一一对应。未列平台（含 macOS x86_64——该架构不再受支持）
/// 返回 `None`：RA 启用时明确报错，绝不（MUST NOT）回退普通版或 `PATH`。
pub(crate) fn tng_ra_resource_name_for(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("tng.exe"),
        ("linux", "x86_64") => Some("tng-linux-x86_64"),
        ("linux", "aarch64") => Some("tng-linux-aarch64"),
        ("macos", "aarch64") => Some("tng-aarch64-apple-darwin"),
        _ => None,
    }
}

pub(crate) fn tng_ra_resource_name() -> Option<&'static str> {
    tng_ra_resource_name_for(std::env::consts::OS, std::env::consts::ARCH)
}

/// 在资源根下按名查找二进制：1）平铺 `base/<name>`；2）一层子目录
/// `base/<子目录>/<name>`（Tauri 打包保留 `resources/` 源路径前缀，两种落点均兼容）。
pub(crate) fn find_bin_under(base: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    let direct = base.join(name);
    if direct.exists() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(base).ok()?;
    for e in entries.flatten() {
        let p = e.path().join(name);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

/// 从 `resource_dir` 按名解析随包二进制；未命中返回 `None`。
pub(crate) fn resolve_resource_bin(app: &tauri::App, name: &str) -> Option<String> {
    let rd = app.path().resource_dir().ok()?;
    find_bin_under(&rd, name).map(|p| p.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::{find_bin_under, tng_nora_resource_name_for, tng_ra_resource_name_for};
    use crate::test_support::test_dir;

    #[test]
    fn resource_names_map_platforms_per_distribution_contract() {
        // 普通版：Windows 带 .exe，其余平铺 `tng-nora`（避开 RA 版 `tng.exe` 撞名）。
        assert_eq!(tng_nora_resource_name_for("windows"), "tng-nora.exe");
        assert_eq!(tng_nora_resource_name_for("linux"), "tng-nora");
        assert_eq!(tng_nora_resource_name_for("macos"), "tng-nora");

        // RA 版：与 resources/ 入库 4 文件一一对应。
        assert_eq!(
            tng_ra_resource_name_for("windows", "x86_64"),
            Some("tng.exe")
        );
        assert_eq!(
            tng_ra_resource_name_for("linux", "x86_64"),
            Some("tng-linux-x86_64")
        );
        assert_eq!(
            tng_ra_resource_name_for("linux", "aarch64"),
            Some("tng-linux-aarch64")
        );
        assert_eq!(
            tng_ra_resource_name_for("macos", "aarch64"),
            Some("tng-aarch64-apple-darwin")
        );
        // macOS x86_64 不再受支持；其余未列平台同样无 RA 版（显式 None，非静默）。
        assert_eq!(
            tng_ra_resource_name_for("macos", "x86_64"),
            None,
            "macOS x64 无 RA 版"
        );
        assert_eq!(tng_ra_resource_name_for("windows", "aarch64"), None);
    }

    #[test]
    fn find_bin_under_hits_flat_and_one_level_subdir_layouts() {
        let dir = test_dir("resource-bin");
        let name = "tng-linux-x86_64";

        // 平铺命中
        fs::write(dir.join(name), b"bin").unwrap();
        let hit = find_bin_under(&dir, name).unwrap();
        assert_eq!(hit, dir.join(name));

        // 一层子目录命中（Tauri 保留 resources/ 源路径前缀的打包落点）
        fs::remove_file(dir.join(name)).unwrap();
        let nested = dir.join("resources");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join(name), b"bin").unwrap();
        let hit = find_bin_under(&dir, name).unwrap();
        assert_eq!(hit, nested.join(name));

        // 未命中
        fs::remove_file(nested.join(name)).unwrap();
        assert!(find_bin_under(&dir, name).is_none());
        let _ = fs::remove_dir_all(dir);
    }
}
