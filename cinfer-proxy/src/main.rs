//! `cinfer-proxy` 二进制入口：解析参数并进入前台服务，逻辑见 `cinfer_proxy` 库。

use std::process::ExitCode;

fn main() -> ExitCode {
    cinfer_proxy::run_with_args(std::env::args().skip(1))
}
