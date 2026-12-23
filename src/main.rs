// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
mod catalog;
mod clients;
mod documents;
mod engine;
mod exchange;
mod files;
mod history;
mod platform;
mod retention;
#[cfg(test)]
mod tests;
mod ui;

const LICENSE: &str = include_str!("../LICENSE");

fn main() {
    #[cfg(target_os = "linux")]
    // SAFETY: before starting any threads, restrict new backups and chats to this user.
    unsafe {
        libc::umask(0o077);
    }
    let options = cpui::Options::new("WorkBuddy 任务管理器")
        .size(1250, 798)
        .min_size(990, 610)
        .locale(cpui::Locale::zh_cn())
        .icon(ui::logo())
        .theme(ui::theme());
    let options = ui::with_fonts(options);
    if let Err(e) = cpui::run(options, ui::start()) {
        #[cfg(target_os = "linux")]
        eprintln!("无法启动 WorkBuddy 任务管理器，需图形桌面环境。{e}");
        #[cfg(windows)]
        {
            let err = format!("无法启动 WorkBuddy 任务管理器\n{e}\0")
                .encode_utf16()
                .collect::<Vec<_>>();
            let title = "WorkBuddy 任务管理器\0".encode_utf16().collect::<Vec<_>>();
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    std::ptr::null_mut(),
                    err.as_ptr(),
                    title.as_ptr(),
                    0x10,
                );
            }
        }
        std::process::exit(1);
    }
}
