// Windows 下始终使用 GUI 子系统（Debug / Release 均不弹黑框）；带 --cli 启动时主动挂回父终端控制台
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use drawbench_lib::core::paths::AppPaths;
use drawbench_lib::modules::tagger::cli;

#[cfg(target_os = "windows")]
extern "system" {
    fn AttachConsole(dw_process_id: u32) -> i32;
}

#[cfg(target_os = "windows")]
fn attach_parent_console() {
    unsafe {
        let _ = AttachConsole(0xFFFF_FFFF); // ATTACH_PARENT_PROCESS
    }
}

#[cfg(not(target_os = "windows"))]
fn attach_parent_console() {}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if cli::wants_cli(&args) {
        attach_parent_console();
        let paths = AppPaths::detect();
        let code = cli::run_cli(&args, &paths);
        std::process::exit(code);
    }

    drawbench_lib::run();
}
