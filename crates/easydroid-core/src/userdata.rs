// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! crosvm `userdata` sizing.
//!
//! The crosvm backend passes `<images>/userdata.img` straight to crosvm as a
//! writable block device. Its size is the ext4 filesystem inside the file, so
//! `storage.userDataMb` only means something for crosvm if the image is grown
//! before the next launch. This module:
//!
//! 1. reads the ext4 superblock (no external tool) to learn the filesystem
//!    size and decides whether a launch needs a bigger image;
//! 2. grows the file, then runs `e2fsck -f -y` + `resize2fs` with a capable
//!    e2fsprogs: a Windows build supplied via `EASYDROID_E2FSPROGS_DIR` (or
//!    next to the executable), the Android Emulator's `bin64` tools, or —
//!    when no Windows build can read the image — the user's WSL distribution.
//!
//! The emulator's bundled e2fsprogs is 1.42.12 and cannot open this image
//! (`metadata_csum`, `FEATURE_C12`, `FEATURE_I13`), so the WSL fallback is
//! what makes "change userDataMb, restart, it applies" work on the dev
//! machine. If no tool can do it the launch is refused with an actionable
//! message instead of silently ignoring the setting; the file is truncated
//! back so a failed attempt leaves the old filesystem intact.
//!
//! Growing only: shrinking an ext4 image safely needs offline `resize2fs` and
//! a check that the used space fits. A requested size below the current
//! filesystem is reported as ignored (`shrink_ignored`) and the image is never
//! truncated automatically.
//!
//! Default: `StorageConfig::resolved_user_data_mb` (0 = automatic) is 6144
//! MiB for crosvm too, matching the QEMU path. `D:\crosvm-exp\images-mini160\
//! userdata.img` was grown 550 -> 6144 MiB on 2026-12-26 (see
//! `D:\crosvm-exp\storage-mem-REPORT-20261226.md`).

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::config::AppConfig;
use crate::error::{CoreError, CoreResult};

/// File name of the crosvm userdata image inside the images directory.
pub const CROSVM_USERDATA_FILE: &str = "userdata.img";

const MIB: u64 = 1024 * 1024;
/// ext4 superblock magic at byte offset 0x438 (1024 + 0x38).
const EXT4_MAGIC: u16 = 0xEF53;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ext4Info {
    /// Filesystem size in bytes, from the superblock (not the file length).
    pub bytes: u64,
    pub block_size: u32,
    pub blocks: u64,
}

/// Parse the ext4 superblock at the start of `path`.
///
/// Returns `None` for a missing file, a file shorter than the superblock, a
/// zero-filled placeholder, or a non-ext4 filesystem. This is only a size
/// probe: it does not validate the rest of the filesystem.
pub fn ext4_info(path: &Path) -> Option<Ext4Info> {
    let mut file = std::fs::File::open(path).ok()?;
    // The fields we need end at s_blocks_count_hi (0x150 + 4). The superblock
    // starts at byte 1024; 1024..1536 covers everything (0x200 bytes).
    let mut sb = [0u8; 512];
    file.seek(SeekFrom::Start(1024)).ok()?;
    file.read_exact(&mut sb).ok()?;
    let magic = u16::from_le_bytes([sb[0x38], sb[0x39]]);
    if magic != EXT4_MAGIC {
        return None;
    }
    let log_block_size = u32::from_le_bytes([sb[0x18], sb[0x19], sb[0x1a], sb[0x1b]]);
    // s_log_block_size is a shift on 1024; ext4 allows up to 6 (64 KiB).
    if log_block_size > 6 {
        return None;
    }
    let block_size = 1024u32 << log_block_size;
    let blocks_lo = u32::from_le_bytes([sb[0x04], sb[0x05], sb[0x06], sb[0x07]]) as u64;
    let incompat = u32::from_le_bytes([sb[0x60], sb[0x61], sb[0x62], sb[0x63]]);
    // EXT4_FEATURE_INCOMPAT_64BIT = 0x80: only then is s_blocks_count_hi valid.
    let blocks_hi = if incompat & 0x80 != 0 {
        u32::from_le_bytes([sb[0x150], sb[0x151], sb[0x152], sb[0x153]]) as u64
    } else {
        0
    };
    let blocks = blocks_lo | (blocks_hi << 32);
    let bytes = blocks.checked_mul(u64::from(block_size))?;
    Some(Ext4Info {
        bytes,
        block_size,
        blocks,
    })
}

/// What a launch should do about `userdata.img` given `storage.userDataMb`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UserdataAction {
    /// The filesystem is already large enough. `shrink_ignored` is true when
    /// the setting asks for less than the current filesystem: we never shrink
    /// automatically, so data cannot be lost.
    Keep {
        filesystem_mb: u32,
        requested_mb: u32,
        shrink_ignored: bool,
    },
    /// Grow the file + filesystem to `to_mb` before launching.
    Grow {
        from_mb: u32,
        to_mb: u32,
        target_bytes: u64,
        current_bytes: u64,
    },
}

impl UserdataAction {
    pub fn requested_mb(&self) -> u32 {
        match self {
            Self::Keep { requested_mb, .. } => *requested_mb,
            Self::Grow { to_mb, .. } => *to_mb,
        }
    }
}

/// Decide what to do with `<images_dir>/userdata.img` for this configuration.
///
/// `free_mb` is only used by `StorageConfig::resolved_user_data_mb` for its
/// automatic case (currently always 6144 MiB). A missing/non-ext4 image is an
/// error rather than "grow": we have no seed to grow from.
pub fn crosvm_userdata_action(
    config: &AppConfig,
    images_dir: &Path,
    free_mb: Option<u64>,
) -> CoreResult<UserdataAction> {
    let path = images_dir.join(CROSVM_USERDATA_FILE);
    let requested_mb = config.storage.resolved_user_data_mb(free_mb);
    let info = ext4_info(&path).ok_or_else(|| {
        CoreError::InvalidConfig(format!(
            "{} 不是可识别的 ext4 userdata 镜像，无法按 storage.userDataMb={requested_mb} MiB 扩容；请先恢复或重建 userdata.img",
            path.display()
        ))
    })?;
    let filesystem_mb = (info.bytes / MIB) as u32;
    if requested_mb > filesystem_mb {
        let current_bytes = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        Ok(UserdataAction::Grow {
            from_mb: filesystem_mb,
            to_mb: requested_mb,
            target_bytes: u64::from(requested_mb) * MIB,
            current_bytes,
        })
    } else {
        Ok(UserdataAction::Keep {
            filesystem_mb,
            requested_mb,
            shrink_ignored: requested_mb < filesystem_mb,
        })
    }
}

/// Result of a successful growth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserdataGrowth {
    pub from_mb: u32,
    pub to_mb: u32,
    /// Filesystem size after `resize2fs`, from the superblock.
    pub filesystem_mb: u32,
    /// Which tool did it: e.g. `e2fsck/resize2fs (WSL)` or a Windows path.
    pub method: String,
}

/// Directories that may hold a Windows `e2fsck.exe` + `resize2fs.exe`.
///
/// Order: `EASYDROID_E2FSPROGS_DIR`, `<exe dir>/e2fsprogs[/bin64]` (shipped
/// beside the app), then the Android Emulator package in the data directory.
/// The emulator's tools are tried but may be too old for the image; the caller
/// falls back to WSL after they fail.
pub fn e2fsprogs_dirs(paths: &crate::paths::AppPaths) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(value) = std::env::var_os("EASYDROID_E2FSPROGS_DIR") {
        let value = PathBuf::from(value);
        if !value.as_os_str().is_empty() {
            dirs.push(value);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.join("e2fsprogs"));
            dirs.push(dir.join("e2fsprogs").join("bin64"));
        }
    }
    dirs.push(paths.sdk_root().join("emulator").join("bin64"));
    dirs.push(paths.emulator_dir().join("bin64"));
    dirs
}

/// Grow `userdata` according to `action` (which must be `Grow`).
///
/// Grows the file with `set_len`, then runs `e2fsck -f -y` and `resize2fs`.
/// Windows tools from `tool_dirs` are tried first; when `allow_wsl` is true and
/// none worked, the default WSL distribution is used (`wsl.exe -e /bin/sh`,
/// with `/usr/sbin:/sbin` added to PATH, because `wsl -e e2fsck` does not
/// find the sbin tools). On any failure the file is truncated back to its
/// original length and a `CoreError::InvalidConfig` with the attempts is
/// returned, so the emulator is not launched with a half-applied size.
pub fn grow_crosvm_userdata(
    userdata: &Path,
    action: &UserdataAction,
    tool_dirs: &[PathBuf],
    allow_wsl: bool,
) -> CoreResult<UserdataGrowth> {
    let UserdataAction::Grow {
        from_mb,
        to_mb,
        target_bytes,
        current_bytes,
    } = action
    else {
        return Err(CoreError::InvalidConfig(
            "grow_crosvm_userdata called without a Grow action".into(),
        ));
    };
    let before = ext4_info(userdata).ok_or_else(|| {
        CoreError::InvalidConfig(format!("{} 不是 ext4 userdata 镜像", userdata.display()))
    })?;
    let new_len = (*target_bytes).max(*current_bytes);
    if new_len <= *current_bytes && before.bytes >= *target_bytes {
        return Ok(UserdataGrowth {
            from_mb: *from_mb,
            to_mb: *to_mb,
            filesystem_mb: (before.bytes / MIB) as u32,
            method: "none".into(),
        });
    }

    let restore = |reason: String| -> CoreError {
        // Best effort: put the file length back. The filesystem was either
        // untouched (tool could not open it) or already fsck-clean.
        if let Ok(file) = std::fs::OpenOptions::new().write(true).open(userdata) {
            let _ = file.set_len(*current_bytes);
        }
        CoreError::InvalidConfig(format!(
            "无法把 userdata 从 {from_mb} MiB 扩到 {to_mb} MiB：{reason}。\
             请把 storage.userDataMb 调到不超过当前大小，或提供可用的 e2fsprogs \
             （设置 EASYDROID_E2FSPROGS_DIR）后重试。"
        ))
    };

    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(userdata)
        .map_err(|error| CoreError::io(userdata, error))?;
    file.set_len(new_len).map_err(|error| {
        let _ = file.set_len(*current_bytes);
        CoreError::InvalidConfig(format!(
            "无法把 userdata 文件扩到 {} MiB（磁盘空间不足或被占用？）：{error}",
            new_len / MIB
        ))
    })?;
    drop(file);

    let mut attempts: Vec<String> = Vec::new();

    // 1. Windows e2fsprogs (only candidates that actually contain both tools).
    for dir in tool_dirs {
        let fsck = dir.join("e2fsck.exe");
        let resize = dir.join("resize2fs.exe");
        if !fsck.is_file() || !resize.is_file() {
            continue;
        }
        match run_windows_tools(&fsck, &resize, dir, userdata) {
            Ok(()) => {
                if let Some(filesystem_mb) = verify_grown(userdata, *target_bytes) {
                    return Ok(UserdataGrowth {
                        from_mb: *from_mb,
                        to_mb: *to_mb,
                        filesystem_mb,
                        method: format!("e2fsck/resize2fs ({})", dir.display()),
                    });
                }
                attempts.push(format!("{}: 完成后文件系统大小未达标", dir.display()));
            }
            Err(detail) => attempts.push(format!("{}: {detail}", dir.display())),
        }
    }

    // 2. WSL fallback. Ubuntu's e2fsprogs 1.47.2 can read this image; the
    // emulator's bundled 1.42.12 cannot (metadata_csum). `wsl -e e2fsck` does
    // not find /usr/sbin, so run through sh with sbin on PATH.
    if allow_wsl {
        match wsl_path(userdata) {
            Some(linux_path) => match run_wsl_resize(&linux_path) {
                Ok(()) => {
                    if let Some(filesystem_mb) = verify_grown(userdata, *target_bytes) {
                        return Ok(UserdataGrowth {
                            from_mb: *from_mb,
                            to_mb: *to_mb,
                            filesystem_mb,
                            method: "e2fsck/resize2fs (WSL)".into(),
                        });
                    }
                    attempts.push("WSL: 完成后文件系统大小未达标".into());
                }
                Err(detail) => attempts.push(format!("WSL: {detail}")),
            },
            None => attempts.push("WSL: 路径不是盘符路径，无法转换".into()),
        }
    } else {
        attempts.push("WSL: 已禁用".into());
    }

    Err(restore(if attempts.is_empty() {
        "没有找到可用的 e2fsck/resize2fs".into()
    } else {
        attempts.join("；")
    }))
}

/// Re-read the superblock: growth succeeded only if the filesystem now covers
/// (almost) the requested size and is bigger than before.
fn verify_grown(userdata: &Path, target_bytes: u64) -> Option<u32> {
    let after = ext4_info(userdata)?;
    // resize2fs normally lands exactly on the block boundary of the file;
    // allow 16 MiB of slack for metadata rounding.
    if after.bytes < target_bytes.saturating_sub(16 * MIB) || after.bytes == 0 {
        return None;
    }
    Some((after.bytes / MIB) as u32)
}

#[cfg(windows)]
fn no_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn no_window(_command: &mut Command) {}

fn run_windows_tools(
    e2fsck: &Path,
    resize2fs: &Path,
    dir: &Path,
    userdata: &Path,
) -> Result<(), String> {
    // The Cygwin-based tools need their DLLs; the exe directory is usually
    // searched first on Windows, but put it on PATH as well.
    let path_with_dir = match std::env::var_os("PATH") {
        Some(existing) => {
            let mut dirs = vec![dir.to_path_buf()];
            dirs.extend(std::env::split_paths(&existing));
            std::env::join_paths(dirs).ok()
        }
        None => Some(dir.as_os_str().to_os_string()),
    };
    let run = |program: &Path| -> Result<Output, String> {
        let mut command = Command::new(program);
        command
            .arg("-f")
            .arg("-y")
            .arg(userdata)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(path) = &path_with_dir {
            command.env("PATH", path);
        }
        no_window(&mut command);
        command.output().map_err(|error| format!("{}: {error}", program.display()))
    };
    let fsck = run(e2fsck)?;
    if !matches!(fsck.status.code(), Some(0) | Some(1)) {
        return Err(format!("e2fsck {}：{}", describe(&fsck), tail(&fsck)));
    }
    // resize2fs takes no -f/-y: it just grows to the file length.
    let mut command = Command::new(resize2fs);
    command
        .arg(userdata)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(path) = &path_with_dir {
        command.env("PATH", path);
    }
    no_window(&mut command);
    let resized = command
        .output()
        .map_err(|error| format!("{}: {error}", resize2fs.display()))?;
    if !resized.status.success() {
        return Err(format!("resize2fs {}：{}", describe(&resized), tail(&resized)));
    }
    Ok(())
}

fn describe(output: &Output) -> String {
    match output.status.code() {
        Some(code) => format!("exit {code}"),
        None => "被终止".into(),
    }
}

fn tail(output: &Output) -> String {
    let text = if output.stderr.is_empty() {
        String::from_utf8_lossy(&output.stdout).into_owned()
    } else {
        String::from_utf8_lossy(&output.stderr).into_owned()
    };
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .rev()
        .take(3)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" / ")
}

/// `D:\crosvm-exp\images\userdata.img` -> `/mnt/d/crosvm-exp/images/userdata.img`.
fn wsl_path(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    let bytes = text.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return None;
    }
    let drive = (bytes[0] as char).to_ascii_lowercase();
    let rest = &text[2..];
    if !(rest.starts_with('\\') || rest.starts_with('/')) {
        return None;
    }
    let rest = rest.replace('\\', "/");
    Some(format!("/mnt/{drive}{rest}"))
}

fn run_wsl_resize(linux_path: &str) -> Result<(), String> {
    // `$1` is the path; nothing is interpolated into the script itself, so a
    // path with quotes/spaces cannot break out.
    let script = r#"PATH="$PATH:/usr/sbin:/sbin"; e2fsck -f -y "$1"; rc=$?; if [ "$rc" -gt 1 ]; then exit "$rc"; fi; resize2fs "$1""#;
    let mut command = Command::new("wsl.exe");
    command
        .arg("-e")
        .arg("/bin/sh")
        .arg("-c")
        .arg(script)
        .arg("sh")
        .arg(linux_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut command);
    let output = command
        .output()
        .map_err(|error| format!("无法运行 wsl.exe：{error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("{}：{}", describe(&output), tail(&output)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn superblock_file(dir: &Path, blocks: u64, log_block_size: u32, is_64bit: bool) -> PathBuf {
        let path = dir.join("userdata.img");
        let mut bytes = vec![0u8; 2048];
        let sb = 1024;
        bytes[sb + 0x04..sb + 0x08].copy_from_slice(&(blocks as u32).to_le_bytes());
        bytes[sb + 0x18..sb + 0x1c].copy_from_slice(&log_block_size.to_le_bytes());
        bytes[sb + 0x38..sb + 0x3a].copy_from_slice(&EXT4_MAGIC.to_le_bytes());
        if is_64bit {
            bytes[sb + 0x60..sb + 0x64].copy_from_slice(&0x80u32.to_le_bytes());
            bytes[sb + 0x150..sb + 0x154]
                .copy_from_slice(&((blocks >> 32) as u32).to_le_bytes());
        }
        std::fs::write(&path, &bytes).expect("write superblock stub");
        path
    }

    #[test]
    fn reads_the_ext4_superblock_size() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = superblock_file(temp.path(), 140_800, 2, true); // 4 KiB blocks, 550 MiB
        let info = ext4_info(&path).expect("ext4");
        assert_eq!(info.block_size, 4096);
        assert_eq!(info.blocks, 140_800);
        assert_eq!(info.bytes, 140_800 * 4096);
        assert_eq!(info.bytes, 576_716_800);

        // 64-bit block count: 1_572_864 blocks of 4 KiB = 6 GiB.
        let big = temp.path().join("big.img");
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[1024 + 0x04..1024 + 0x08].copy_from_slice(&1_572_864u32.to_le_bytes());
        bytes[1024 + 0x150..1024 + 0x154].copy_from_slice(&0u32.to_le_bytes());
        std::fs::write(&big, &bytes).unwrap();
        assert_eq!(ext4_info(&big).unwrap().bytes, 6 * 1024 * MIB);

        // A zero-filled placeholder is not ext4.
        let zero = temp.path().join("zero.img");
        std::fs::write(&zero, vec![0u8; 4096]).unwrap();
        assert!(ext4_info(&zero).is_none());
        assert!(ext4_info(&temp.path().join("missing.img")).is_none());
    }

    #[test]
    fn decides_between_keep_and_grow_from_the_config() {
        let temp = tempfile::tempdir().expect("tempdir");
        // 550 MiB image, automatic storage (0 -> 6144 MiB) and the default 6144.
        superblock_file(temp.path(), 140_800, 2, true);
        let config = AppConfig::default();
        let action = crosvm_userdata_action(&config, temp.path(), None).expect("action");
        let UserdataAction::Grow {
            from_mb,
            to_mb,
            target_bytes,
            ..
        } = action
        else {
            panic!("automatic storage must grow a 550 MiB image: {action:?}");
        };
        assert_eq!(from_mb, 550);
        assert_eq!(to_mb, 6144);
        assert_eq!(target_bytes, 6 * 1024 * MIB);

        // Once the filesystem is 6144 MiB the default is a no-op.
        let six_gib = temp.path().join("6g.img");
        let dir = tempfile::tempdir().unwrap();
        superblock_file(dir.path(), 1_572_864, 2, true);
        std::fs::copy(dir.path().join("userdata.img"), &six_gib).unwrap();
        let keep = crosvm_userdata_action(&config, dir.path(), None).expect("keep");
        assert_eq!(
            keep,
            UserdataAction::Keep {
                filesystem_mb: 6144,
                requested_mb: 6144,
                shrink_ignored: false
            }
        );

        // Explicit larger value -> grow; explicit smaller -> keep, never shrink.
        let mut larger = AppConfig::default();
        larger.storage.user_data_mb = 12_288;
        assert!(matches!(
            crosvm_userdata_action(&larger, dir.path(), None).unwrap(),
            UserdataAction::Grow { from_mb: 6144, to_mb: 12_288, .. }
        ));
        let mut smaller = AppConfig::default();
        smaller.storage.user_data_mb = 6144;
        assert_eq!(
            crosvm_userdata_action(&smaller, dir.path(), None).unwrap(),
            UserdataAction::Keep {
                filesystem_mb: 6144,
                requested_mb: 6144,
                shrink_ignored: false
            }
        );
        let mut shrink_of_big = AppConfig::default();
        let big = tempfile::tempdir().unwrap();
        superblock_file(big.path(), 2_097_152, 2, true); // 8 GiB
        shrink_of_big.storage.user_data_mb = 6144;
        assert_eq!(
            crosvm_userdata_action(&shrink_of_big, big.path(), None).unwrap(),
            UserdataAction::Keep {
                filesystem_mb: 8192,
                requested_mb: 6144,
                shrink_ignored: true
            }
        );
    }

    #[test]
    fn non_ext4_userdata_is_an_error_not_a_silent_default() {
        let temp = tempfile::tempdir().expect("tempdir");
        std::fs::write(temp.path().join("userdata.img"), b"stub").unwrap();
        let error = crosvm_userdata_action(&AppConfig::default(), temp.path(), None).unwrap_err();
        assert!(error.to_string().contains("ext4"), "{error}");
    }

    #[test]
    fn wsl_path_conversion() {
        assert_eq!(
            wsl_path(Path::new(r"D:\crosvm-exp\images-mini160\userdata.img")).as_deref(),
            Some("/mnt/d/crosvm-exp/images-mini160/userdata.img")
        );
        assert_eq!(
            wsl_path(Path::new(r"c:/tmp/user data.img")).as_deref(),
            Some("/mnt/c/tmp/user data.img")
        );
        assert_eq!(wsl_path(Path::new(r"relative\userdata.img")), None);
        assert_eq!(wsl_path(Path::new(r"\\server\share\x")), None);
    }

    /// Real-tool check, not part of `cargo test` (needs WSL + a scratch
    /// image):
    ///
    /// ```text
    /// EASYDROID_GROW_TEST_IMAGE=<copy of a small ext4 userdata.img> \
    /// EASYDROID_GROW_TEST_TOOLS=<optional dir with old e2fsck/resize2fs.exe> \
    /// cargo test -p easydroid-core --lib -- --ignored grow_an_ext4_image_with_wsl --nocapture
    /// ```
    ///
    /// With TOOLS pointing at the emulator's `bin64` this also exercises the
    /// "Windows e2fsprogs too old -> WSL fallback" path.
    #[test]
    #[ignore = "needs a real ext4 image via EASYDROID_GROW_TEST_IMAGE and WSL"]
    fn grow_an_ext4_image_with_wsl() {
        let source = std::env::var("EASYDROID_GROW_TEST_IMAGE").expect("image path");
        let temp = tempfile::tempdir().expect("tempdir");
        let target = temp.path().join("userdata.img");
        std::fs::copy(&source, &target).expect("copy");
        let before = ext4_info(&target).expect("ext4").bytes;
        let target_bytes = before + 512 * MIB;
        let action = UserdataAction::Grow {
            from_mb: (before / MIB) as u32,
            to_mb: (target_bytes / MIB) as u32,
            target_bytes,
            current_bytes: before,
        };
        let tool_dirs: Vec<PathBuf> = std::env::var_os("EASYDROID_GROW_TEST_TOOLS")
            .map(PathBuf::from)
            .into_iter()
            .collect();
        let growth = grow_crosvm_userdata(&target, &action, &tool_dirs, true)
            .expect("grow with Windows tools and/or WSL");
        eprintln!("grew via {}", growth.method);
        assert!(growth.filesystem_mb as u64 >= target_bytes / MIB);
        assert!(ext4_info(&target).unwrap().bytes >= target_bytes);
    }
}
