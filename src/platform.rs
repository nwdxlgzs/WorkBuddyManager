// Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE for terms and warranty disclaimer.
//! Host-specific paths and filesystem operations. Path identity follows the host:
//! Linux project directories that differ only in case are separate projects.
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn home() -> PathBuf {
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
    #[cfg(target_os = "linux")]
    let home = std::env::home_dir();
    home.filter(|h| h.is_absolute()).unwrap_or_default()
}

pub fn local_path(path: &Path) -> bool {
    if !path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return false;
    }
    #[cfg(windows)]
    {
        let s = path.as_os_str().to_string_lossy();
        s.as_bytes().get(1) == Some(&b':') && !s[2..].contains(':')
    }
    #[cfg(target_os = "linux")]
    {
        !path.as_os_str().as_encoded_bytes().starts_with(b"//")
    }
}

pub fn path_key(path: &str) -> String {
    #[cfg(windows)]
    {
        path.replace('\\', "/").to_lowercase()
    }
    #[cfg(target_os = "linux")]
    {
        path.to_owned()
    }
}
pub fn native_path(path: &str) -> String {
    #[cfg(windows)]
    {
        path.replace('/', "\\")
    }
    #[cfg(target_os = "linux")]
    {
        path.to_owned()
    }
}
pub fn db_path(path: &str) -> String {
    #[cfg(windows)]
    {
        path.replace('\\', "/")
    }
    #[cfg(target_os = "linux")]
    {
        path.to_owned()
    }
}

pub fn regular_entry(m: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 == 0
    }
    #[cfg(target_os = "linux")]
    {
        m.is_file() || m.is_dir()
    }
}

/// Atomically publish a same-directory temporary file, never replacing an
/// existing destination even if another writer wins after our initial check.
pub fn publish(temp: &Path, path: &Path) -> Result<()> {
    let parent = path.parent().context("目标路径缺少父目录")?;
    ensure!(
        Some(parent) == temp.parent(),
        "临时文件与目标必须位于同一目录"
    );
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let base = parent.canonicalize()?;
        let from = wide(&base.join(temp.file_name().context("临时文件名为空")?));
        let to = wide(&base.join(path.file_name().context("导出文件名为空")?));
        // SAFETY: both NUL-terminated paths are live for the call.
        if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(from.as_ptr(), to.as_ptr()) }
            == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let from = CString::new(temp.as_os_str().as_bytes())?;
        let to = CString::new(path.as_os_str().as_bytes())?;
        // SAFETY: two valid C strings and the Linux no-replace flag.
        if unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                from.as_ptr(),
                libc::AT_FDCWD,
                to.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        } != 0
        {
            let err = std::io::Error::last_os_error();
            if !matches!(
                err.raw_os_error(),
                Some(libc::ENOSYS | libc::EINVAL | libc::EOPNOTSUPP)
            ) {
                return Err(err.into());
            }
            // Older kernels and filesystems may lack RENAME_NOREPLACE.
            fs::hard_link(temp, path)?;
            let _ = fs::remove_file(temp);
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.is_absolute()
        && path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(target_os = "linux")]
pub fn processes_running(names: &[&str]) -> Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let uid = fs::metadata("/proc/self")
        .context("无法读取 /proc，已保持只读")?
        .uid();
    let matches = |p: &Path| {
        p.file_name().and_then(|v| v.to_str()).is_some_and(|v| {
            names.iter().any(|n| {
                v.eq_ignore_ascii_case(n) || v.eq_ignore_ascii_case(n.trim_end_matches(".exe"))
            })
        })
    };
    for entry in fs::read_dir("/proc")? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().parse::<u32>().is_err() {
            continue;
        }
        let dir = entry.path();
        let Ok(meta) = dir.metadata() else { continue };
        if meta.uid() != uid {
            continue;
        }
        let comm = match fs::read(dir.join("comm")) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e).context("无法读取运行状态，已保持只读"),
        };
        let comm = String::from_utf8_lossy(&comm);
        if matches(Path::new(comm.trim_end()))
            || fs::read_link(dir.join("exe")).is_ok_and(|f| matches(&f))
        {
            return Ok(true);
        }
        // An npm launcher may be called node. Inspect just the executable/script
        // names, never record arguments or run any of the discovered programs.
        if matches!(
            comm.trim_end(),
            "node" | "nodejs" | "bun" | "electron" | "bash" | "sh" | "env"
        ) {
            use std::io::{BufRead, BufReader};
            use std::os::unix::ffi::OsStrExt;
            let Ok(file) = fs::File::open(dir.join("cmdline")) else {
                continue;
            };
            for arg in BufReader::new(file).split(0).take(2) {
                let bytes = arg?;
                let p = Path::new(std::ffi::OsStr::from_bytes(&bytes));
                if matches(p)
                    || (names.contains(&"mcode.exe") && p.ends_with("@minimax-ai/code/cli.js"))
                {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_identity_and_atomic_publication() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path().join("课题 Test");
        fs::create_dir(&dir)?;
        assert!(local_path(&dir));
        assert!(!local_path(&dir.join("..")));
        assert!(!local_path(Path::new("relative")));
        let label = dir.to_str().unwrap();
        assert_eq!(native_path(&db_path(label)), label);
        assert_eq!(
            path_key(label) == path_key(&label.to_lowercase()),
            cfg!(windows)
        );
        let temp = dir.join("新.tmp");
        let dest = dir.join("会话.wbe");
        fs::write(&temp, b"new")?;
        fs::write(&dest, b"old")?;
        assert!(publish(&temp, &dest).is_err());
        assert_eq!(fs::read(&dest)?, b"old");
        let next = dir.join("会话 2.wbe");
        publish(&temp, &next)?;
        assert!(!temp.exists());
        assert_eq!(fs::read(&next)?, b"new");
        Ok(())
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn linux_clients_links_and_process_guard() -> Result<()> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let temp = tempfile::tempdir()?;
        let file = temp.path().join("pi");
        fs::write(&file, b"fixture")?;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
        assert!(!executable(&file));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700))?;
        assert!(executable(&file));
        let link = temp.path().join("symbolic");
        symlink(&file, &link)?;
        assert!(crate::catalog::plain(&link).is_err());
        let name = format!("wb{:x}", std::process::id());
        let path = temp.path().join(&name);
        fs::copy("/bin/sleep", &path)?;
        let mut child = std::process::Command::new(&path).arg("12").spawn()?;
        let observed = processes_running(&[&format!("{name}.exe")]);
        let _ = child.kill();
        child.wait()?;
        assert!(observed?);
        assert!(!processes_running(&[&name])?);
        Ok(())
    }
}
