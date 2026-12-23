// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    // A sysroot supplied by the Linux release builder must precede the host's libc.
    println!("cargo:rerun-if-env-changed=WBM_LINUX_LIB_DIR");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        if let Ok(dir) = std::env::var("WBM_LINUX_LIB_DIR") {
            assert!(std::path::Path::new(&dir).is_absolute());
            println!("cargo:rustc-link-search=native={dir}");
        }
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/app.ico")
            .set("FileDescription", "WorkBuddy 本地任务管理器")
            .set("ProductName", "WorkBuddy Manager")
            .set("CompanyName", "GitHub @nwdxlgzs")
            .set(
                "LegalCopyright",
                "Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)",
            )
            .set(
                "Comments",
                "GNU Affero General Public License v3.0 (AGPL-3.0-only)",
            )
            .set("OriginalFilename", "WorkBuddyManager.exe")
            .compile()
            .expect("Windows resource compiler");
    }
}
