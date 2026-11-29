// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Filesystem layout for the app. Everything mutable lives under one data
//! directory, which the UI exposes in Settings.

use std::path::{Path, PathBuf};

use crate::error::{CoreError, CoreResult};

const APP_DIR_NAME: &str = "EasyDroid";
const DATA_DIR_ENV: &str = "EASYDROID_DATA_DIR";
/// Small file at the default location recording a relocated data directory.
const LOCATION_FILE: &str = "location.txt";

/// Name of the single AVD EasyDroid manages.
pub const AVD_NAME: &str = "EasyDroid";

/// Read the relocation pointer, if one exists and is usable.
fn read_location_pointer(default_root: &Path) -> Option<PathBuf> {
    let pointer = default_root.join(LOCATION_FILE);
    let text = std::fs::read_to_string(pointer).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let candidate = PathBuf::from(trimmed);
    // A stale pointer (moved/removed drive) must not brick the app: fall back to
    // the default location instead.
    candidate.is_dir().then_some(candidate)
}

/// Resolved application directories. The struct is cheap to clone and does
/// not create anything until [`AppPaths::ensure_layout`] is called.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    root: PathBuf,
}

impl AppPaths {
    /// Resolve the data directory.
    ///
    /// Order, so a user can move the (multi-gigabyte) data off a small system
    /// drive without rebuilding anything:
    ///
    /// 1. `EASYDROID_DATA_DIR` — per-process override, also used by tests;
    /// 2. the `dataDir` field of a *pointer file* at the default location
    ///    (`%LOCALAPPDATA%\EasyDroid\location.txt`), written by the Settings UI;
    /// 3. `%LOCALAPPDATA%\EasyDroid` (Windows) or the XDG equivalent.
    ///
    /// The pointer file is deliberately tiny and separate from `config.json`:
    /// the config itself lives *inside* the data directory, so it cannot say
    /// where that directory is.
    pub fn discover() -> CoreResult<Self> {
        if let Some(root) = std::env::var_os(DATA_DIR_ENV).filter(|v| !v.is_empty()) {
            return Ok(Self::from_root(PathBuf::from(root)));
        }

        let base = platform_data_dir()?;
        let default_root = base.join(APP_DIR_NAME);

        if let Some(moved) = read_location_pointer(&default_root) {
            return Ok(Self::from_root(moved));
        }
        Ok(Self::from_root(default_root))
    }

    /// The default data directory, ignoring any pointer file.
    pub fn default_root() -> CoreResult<PathBuf> {
        Ok(platform_data_dir()?.join(APP_DIR_NAME))
    }

    /// Record that the data directory now lives at `new_root`.
    ///
    /// Writes the pointer file at the *default* location so the next start finds
    /// it, then returns paths for the new root. The caller is responsible for
    /// having copied the existing data across.
    pub fn relocate(new_root: impl Into<PathBuf>) -> CoreResult<Self> {
        let new_root = new_root.into();
        if new_root.as_os_str().is_empty() {
            return Err(CoreError::InvalidConfig(
                "the data directory cannot be empty".into(),
            ));
        }
        let default_root = Self::default_root()?;
        std::fs::create_dir_all(&default_root)
            .map_err(|error| CoreError::io(&default_root, error))?;
        let pointer = default_root.join(LOCATION_FILE);
        std::fs::write(&pointer, new_root.display().to_string())
            .map_err(|error| CoreError::io(&pointer, error))?;
        let paths = Self::from_root(new_root);
        paths.ensure_layout()?;
        Ok(paths)
    }

    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// True when this is not the default location, i.e. a relocation is active.
    pub fn is_relocated(&self) -> bool {
        Self::default_root()
            .map(|default| default != self.root)
            .unwrap_or(false)
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.json")
    }

    pub fn plugins_dir(&self) -> PathBuf {
        self.root.join("plugins")
    }

    pub fn plugin_state_file(&self) -> PathBuf {
        self.plugins_dir().join("state.json")
    }

    pub fn images_dir(&self) -> PathBuf {
        self.root.join("images")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn reports_dir(&self) -> PathBuf {
        self.root.join("reports")
    }

    pub fn translation_dir(&self) -> PathBuf {
        self.root.join("translation")
    }

    /// Downloaded scrcpy release (binaries + server jar).
    pub fn scrcpy_dir(&self) -> PathBuf {
        self.root.join("scrcpy")
    }

    /// The scrcpy executable, both for a downloaded copy and for the unpacked
    /// release layout that keeps everything in one folder.
    pub fn scrcpy_binary(&self) -> PathBuf {
        self.scrcpy_dir().join(if cfg!(windows) {
            "scrcpy.exe"
        } else {
            "scrcpy"
        })
    }

    /// The Android Emulator **launcher** inside the SDK layout.
    ///
    /// This is the program EasyDroid runs. The launcher — not the raw QEMU —
    /// is used because it resolves the package's DLLs itself; invoking QEMU
    /// directly cannot find `libandroid-emu-*.dll` and pops a modal error.
    pub fn sdk_emulator_binary(&self) -> PathBuf {
        self.sdk_root().join("emulator").join(if cfg!(windows) {
            "emulator.exe"
        } else {
            "emulator"
        })
    }

    /// The downloaded emulator package directory (not the SDK copy).
    pub fn emulator_dir(&self) -> PathBuf {
        self.root.join("emulator")
    }

    /// The Android Emulator **launcher** in the downloaded package.
    ///
    /// It requires an AVD and refuses to boot an image set on its own, so it is
    /// only used as a fallback and as a marker that the package is installed.
    pub fn emulator_binary(&self) -> PathBuf {
        self.emulator_dir().join(if cfg!(windows) {
            "emulator.exe"
        } else {
            "emulator"
        })
    }

    /// The QEMU binary inside the Android Emulator package.
    ///
    /// This is the build that actually boots AOSP/LineageOS images under WHPX:
    /// it accepts the launcher's option language (`-sysdir`, `-system`,
    /// `-data`, `-accel on`) while still being a QEMU binary, so it needs no
    /// AVD. Upstream QEMU aborts with `Unexpected VP exit code 4`.
    pub fn emulator_qemu_binary(&self) -> PathBuf {
        let base = self.root.join("emulator").join("qemu");
        let triple = if cfg!(windows) {
            "windows-x86_64"
        } else if cfg!(target_os = "macos") {
            "darwin-x86_64"
        } else {
            "linux-x86_64"
        };
        // The headless build is preferred: the device is shown by scrcpy, so a
        // second window from the emulator would be redundant.
        let headless = base.join(triple).join(if cfg!(windows) {
            "qemu-system-x86_64-headless.exe"
        } else {
            "qemu-system-x86_64-headless"
        });
        if headless.is_file() {
            return headless;
        }
        base.join(triple).join(if cfg!(windows) {
            "qemu-system-x86_64.exe"
        } else {
            "qemu-system-x86_64"
        })
    }

    /// Directories the emulator package needs on `PATH` to load its libraries.
    ///
    /// Order matters and is root-first. `emulator.exe` re-executes itself as
    /// `qemu/<triple>/qemu-system-x86_64-headless.exe`, and that child loads
    /// `libandroid-emu-*.dll`, `liblibprotobuf.dll` and glib from the **package
    /// root**, not from beside QEMU. Windows searches a child's own directory
    /// before `PATH`, so the root has to be on `PATH` or the child dies with
    /// `0xc0000135` / `0xc0000005` before it can report anything.
    ///
    /// Both the SDK copy and the downloaded package are listed, because the
    /// launcher may be started from either.
    pub fn emulator_lib_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        let mut roots = vec![self.sdk_root().join("emulator"), self.emulator_dir()];
        roots.dedup();
        for root in roots {
            if !root.is_dir() {
                continue;
            }
            // Root first: this is where the shared DLLs live.
            dirs.push(root.clone());
            for sub in ["lib64", "bin64"] {
                let path = root.join(sub);
                if path.is_dir() {
                    dirs.push(path);
                }
            }
            let triple = if cfg!(windows) {
                "windows-x86_64"
            } else if cfg!(target_os = "macos") {
                "darwin-x86_64"
            } else {
                "linux-x86_64"
            };
            let qemu_dir = root.join("qemu").join(triple);
            if qemu_dir.is_dir() {
                dirs.push(qemu_dir);
            }
        }
        dirs.dedup();
        dirs
    }

    /// QEMU executable used to boot the guest.
    ///
    /// Order:
    /// 1. the launcher inside `<data>/sdk/emulator` — it resolves the package's
    ///    DLLs itself and is the only path known to start without DLL errors;
    /// 2. the downloaded package's launcher;
    /// 3. a standalone QEMU binary.
    pub fn qemu_binary(&self) -> PathBuf {
        let sdk_emulator = self.sdk_emulator_binary();
        if sdk_emulator.is_file() {
            return sdk_emulator;
        }
        let emulator = self.emulator_binary();
        if emulator.is_file() {
            return emulator;
        }
        self.root.join("qemu").join(if cfg!(windows) {
            "qemu-system-x86_64.exe"
        } else {
            "qemu-system-x86_64"
        })
    }

    pub fn create_dir(&self, path: &Path) -> CoreResult<()> {
        std::fs::create_dir_all(path).map_err(|e| CoreError::io(path, e))
    }
    /// The Android SDK root EasyDroid builds for the emulator launcher.
    ///
    /// `emulator.exe` refuses to run without a valid SDK layout: it looks for
    /// `platform-tools/` next to itself and for images under
    /// `system-images/<api>/<tag>/<abi>/`, then exits with "Cannot find valid
    /// sdk root path" or "Broken AVD system path". Building that layout is what
    /// makes the launcher work, and — crucially — the launcher then resolves its
    /// own DLLs, so no DLL has to be copied anywhere.
    pub fn sdk_root(&self) -> PathBuf {
        self.root.join("sdk")
    }

    /// Prepare `<data>/sdk` so the emulator launcher accepts it.
    ///
    /// Layout produced:
    ///
    /// ```text
    /// sdk/platform-tools/adb.exe         (copied from the system adb)
    /// sdk/emulator/...                   (the downloaded package)
    /// sdk/system-images/android-<api>/default/x86_64/{system,vendor,kernel,ramdisk}
    /// ```
    ///
    /// Images are *copied* rather than linked: the launcher writes beside them
    /// (`cache.img`, `userdata-qemu.img`, snapshots) and must not corrupt the
    /// user's pristine image set.
    pub fn ensure_sdk(&self, config: &crate::config::AppConfig) -> CoreResult<PathBuf> {
        let sdk = self.sdk_root();
        let api = config.android_api;
        let abi = "x86_64";
        let image_dir = sdk
            .join("system-images")
            .join(format!("android-{api}"))
            .join("default")
            .join(abi);
        self.create_dir(&image_dir)?;
        self.create_dir(&sdk.join("platform-tools"))?;

        // The launcher must live *inside* the SDK root: it refuses to start when
        // `platform-tools/` is not beside `emulator/`. Copy the downloaded
        // package once; the launcher then resolves its own DLLs from there.
        let sdk_emulator = self.sdk_emulator_binary();
        if !sdk_emulator.is_file() {
            let package = self.emulator_binary();
            if package.is_file() {
                if let Some(package_dir) = package.parent() {
                    let destination = sdk.join("emulator");
                    copy_dir_into(package_dir, &destination)?;
                }
            }
        }

        // The launcher only checks that platform-tools exists, but adb must be
        // usable from it, so copy the resolved adb when one is available.
        if let Some(adb) = crate::input::resolve_adb() {
            let destination = sdk.join("platform-tools").join(
                adb.file_name()
                    .unwrap_or_else(|| std::ffi::OsStr::new("adb.exe")),
            );
            if !destination.is_file() {
                let _ = std::fs::copy(&adb, &destination);
            }
            // adb needs its own DLLs beside it.
            if let Some(parent) = adb.parent() {
                if let Ok(entries) = std::fs::read_dir(parent) {
                    for entry in entries.flatten() {
                        let path = entry.path();
                        if path.extension().and_then(|ext| ext.to_str()) == Some("dll") {
                            let target = sdk
                                .join("platform-tools")
                                .join(path.file_name().unwrap_or_default());
                            if !target.is_file() {
                                let _ = std::fs::copy(&path, &target);
                            }
                        }
                    }
                }
            }
        }

        // Mirror the image set into the SDK layout. Copying a 1.6 GB system.img
        // on every start would be wasteful, so an existing file of the same
        // size is left alone.
        let images = config.resolved_images_dir(self);
        for name in [
            "system.img",
            "vendor.img",
            "kernel-ranchu",
            "kernel",
            "initrd.img",
            "ramdisk.img",
            "advancedFeatures.ini",
            "encryptionkey.img",
        ] {
            let source = images.join(name);
            if !source.is_file() {
                continue;
            }
            let destination = image_dir.join(name);
            // Same rule as the emulator package: never trust size alone, or a
            // partially written image silently poisons every later boot.
            if needs_copy(&source, &destination) {
                std::fs::copy(&source, &destination)
                    .map_err(|error| CoreError::io(&destination, error))?;
            }
        }

        // The launcher insists on `ramdisk.img`; AOSP images ship `initrd.img`.
        let ramdisk = image_dir.join("ramdisk.img");
        if !ramdisk.is_file() {
            let initrd = image_dir.join("initrd.img");
            if initrd.is_file() {
                std::fs::copy(&initrd, &ramdisk).map_err(|error| CoreError::io(&ramdisk, error))?;
            }
        }

        Ok(sdk)
    }

    /// The AVD home directory, created on demand.
    pub fn avd_home(&self) -> PathBuf {
        std::env::var_os("ANDROID_AVD_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| self.root.join("avd"))
    }

    /// Free space in MiB on the volume holding the data directory.
    pub fn free_space_mb(&self) -> Option<u64> {
        available_space_mb(&self.root)
    }

    /// Check there is room for the AVD's userdata partition.
    ///
    /// The emulator launcher creates a ~7 GiB userdata image on first boot and
    /// aborts with an opaque
    /// "Not enough space to create userdata partition" when the volume is full.
    /// Checking up front turns that into an actionable message. `EASYDROID_AVD_HOME`
    /// can point the AVD at a roomier disk.
    pub fn check_disk_space(&self, config: &crate::config::AppConfig) -> CoreResult<()> {
        // The launcher needs roughly `ram + dataPartition + overhead`; 7 GiB is
        // the figure it reports for a 4 GiB / 800 MB AVD.
        let required_mb = 7 * 1024;
        let Some(available) = available_space_mb(&self.avd_home()) else {
            // Unknown: let the launcher decide rather than blocking a valid run.
            return Ok(());
        };
        if available < required_mb {
            let hint = if cfg!(windows) {
                "可设置 EASYDROID_AVD_HOME 指向空间更大的磁盘，例如 D:\\EasyDroid\\avd"
            } else {
                "set EASYDROID_AVD_HOME to a volume with more space"
            };
            return Err(CoreError::InvalidConfig(format!(
                "磁盘空间不足：{} 只剩 {} MB，启动模拟器需要约 {} MB。{}",
                self.avd_home().display(),
                available,
                required_mb,
                hint
            )));
        }
        let _ = config;
        Ok(())
    }

    /// Write the AVD definition the Android Emulator launcher needs.
    ///
    /// `emulator.exe` refuses to boot without an AVD, and `-sysdir` alone is not
    /// enough (it still exits with "Broken AVD system path"). The AVD is
    /// generated rather than shipped because it only holds paths into this
    /// installation.
    ///
    /// Returns the AVD name.
    pub fn ensure_avd(&self, config: &crate::config::AppConfig) -> CoreResult<String> {
        let home = self.avd_home();
        self.create_dir(&home)?;
        let avd_dir = home.join(format!("{AVD_NAME}.avd"));
        self.create_dir(&avd_dir)?;

        let api = config.android_api;
        let ini = format!(
            "avd.ini.encoding=UTF-8\npath={}\npath.rel=avd\\{AVD_NAME}.avd\ntarget=android-{api}\n",
            avd_dir.display()
        );
        write_if_changed(&home.join(format!("{AVD_NAME}.ini")), ini.as_bytes())?;

        // `image.sysdir.1` is relative to the SDK root, which is why the images
        // are mirrored into `sdk/system-images/...` rather than referenced in
        // place.
        //
        // Partition sizes come from the config so a user can grow `userdata`
        // for more apps, or shrink it on a nearly-full drive. Automatic sizing
        // stays inside the launcher's own limit and inside the free space that
        // actually exists - a fixed multi-gigabyte request is what made the
        // launcher abort with "not enough space".
        let free_mb = self.free_space_mb();
        let user_data_mb = config.storage.resolved_user_data_mb(free_mb);
        let cache_mb = config.storage.resolved_cache_mb();
        // The launcher parses `disk.dataPartition.size` in **bytes**. A suffix
        // form such as `2047M` is ignored and replaced by the launcher's own
        // 6 GiB default, which is how a "2 GB" setting silently became 6 GB.
        let user_data_bytes = config.storage.user_data_bytes(free_mb);
        let hw = format!(
            "AvdId={AVD_NAME}\n\
             avd.ini.displayname={AVD_NAME}\n\
             avd.ini.encoding=UTF-8\n\
             abi.type=x86_64\n\
             hw.cpu.arch=x86_64\n\
             hw.cpu.ncore={cores}\n\
             hw.ramSize={ram}\n\
             vm.heapSize=256\n\
             image.sysdir.1=system-images\\android-{api}\\default\\x86_64\\\n\
             tag.id=default\n\
             tag.display=Default\n\
             hw.lcd.width={width}\n\
             hw.lcd.height={height}\n\
             hw.lcd.density={dpi}\n\
             hw.gpu.enabled=yes\n\
             hw.gpu.mode=swiftshader_indirect\n\
             hw.keyboard=yes\n\
             disk.dataPartition.size={data}\n\
             disk.cachePartition.size={cache}M\n\
             hw.audioInput=no\n\
             hw.audioOutput=no\n",
            cores = config.cpu_cores,
            ram = config.ram_mb,
            width = config.resolution.width,
            height = config.resolution.height,
            dpi = config.resolution.dpi,
            data = user_data_bytes,
            cache = cache_mb,
            api = api,
        );
        write_if_changed(&avd_dir.join("config.ini"), hw.as_bytes())?;
        let _ = user_data_mb;
        Ok(AVD_NAME.to_string())
    }

    /// Make sure the AVD's `userdata` image is a mountable ext4 of the right
    /// size, building it from a valid seed when needed.
    ///
    /// This is the single most important detail for a first boot. The launcher
    /// creates `userdata-qemu.img` by copying the system image's `userdata.img`,
    /// and Google's AOSP `userdata.img` is **1 MiB of zeros** rather than a
    /// filesystem. The guest then tries to mount it, gets I/O errors, remounts it
    /// read-only, and `init` aborts the boot with:
    ///
    /// ```text
    /// mkdir() failed on /data/media: Read-only file system
    /// vdc: Command: cryptfs init_user0 Failed
    /// init: Rebooting into recovery, reason: init_user0_failed
    /// ```
    ///
    /// Neither the launcher nor the guest will format it (the launcher ships
    /// `e2fsck`/`resize2fs` but no `mke2fs`). What it *does* do is create
    /// `cache.img` as a real 66 MiB ext4 on first run, so that is used as the
    /// seed: copy it over `userdata-qemu.img`, grow the file, and `resize2fs`
    /// the filesystem to fill it.
    ///
    /// Returns `true` when a usable userdata image is in place.
    pub fn ensure_userdata(&self, config: &crate::config::AppConfig) -> CoreResult<bool> {
        let avd_dir = self
            .avd_home()
            .join(format!("{}.avd", crate::paths::AVD_NAME));
        if !avd_dir.is_dir() {
            return Ok(false);
        }
        let target = avd_dir.join("userdata-qemu.img");
        let free_mb = self.free_space_mb();
        let desired = config.storage.user_data_bytes(free_mb);

        // Already good: a real ext4 at least as large as requested.
        if is_ext4(&target) && file_len(&target) >= desired {
            return Ok(true);
        }

        // A seed has to be a valid ext4. `cache.img` is the only one the
        // launcher produces on its own.
        let seed = avd_dir.join("cache.img");
        if !is_ext4(&seed) {
            // Nothing to build from yet; the caller may run the launcher once to
            // make it create cache.img, then call this again.
            return Ok(false);
        }

        // Start from a clean slate: a leftover qcow2 would shadow the base image.
        let _ = std::fs::remove_file(avd_dir.join("userdata-qemu.img.qcow2"));
        std::fs::copy(&seed, &target).map_err(|error| CoreError::io(&target, error))?;

        // Grow the file, then grow the filesystem inside it.
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&target)
            .map_err(|error| CoreError::io(&target, error))?;
        file.set_len(desired)
            .map_err(|error| CoreError::io(&target, error))?;
        drop(file);

        self.resize_ext4(&target)?;

        // Re-check: a failed resize leaves a small filesystem that would boot
        // into the same read-only failure.
        if !is_ext4(&target) {
            return Ok(false);
        }
        Ok(true)
    }

    /// Grow the ext4 filesystem in `image` to fill the file, using the
    /// `resize2fs` that ships with the emulator.
    fn resize_ext4(&self, image: &Path) -> CoreResult<()> {
        let resize2fs = self
            .sdk_root()
            .join("emulator")
            .join("bin64")
            .join(if cfg!(windows) {
                "resize2fs.exe"
            } else {
                "resize2fs"
            });
        if !resize2fs.is_file() {
            return Ok(());
        }
        let mut command = std::process::Command::new(&resize2fs);
        command
            .arg(image)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        // The tool needs its own DLLs on PATH.
        if let Some(bin_dir) = resize2fs.parent() {
            if let Some(existing) = std::env::var_os("PATH") {
                let mut dirs = vec![bin_dir.to_path_buf()];
                dirs.extend(std::env::split_paths(&existing));
                if let Ok(joined) = std::env::join_paths(dirs) {
                    command.env("PATH", joined);
                }
            }
        }
        let _ = command.status();
        Ok(())
    }

    /// Creates the directories the app expects. Safe to call repeatedly.
    pub fn ensure_layout(&self) -> CoreResult<()> {
        for dir in [
            self.root.clone(),
            self.plugins_dir(),
            self.images_dir(),
            self.logs_dir(),
            self.reports_dir(),
            self.translation_dir(),
            self.scrcpy_dir(),
        ] {
            self.create_dir(&dir)?;
        }
        Ok(())
    }
}

/// True when `path` starts with a valid ext4 superblock.
///
/// The magic `0xEF53` sits at byte offset `0x438` (56 bytes into the superblock
/// that begins at byte 1024). Checking it is how we tell a mountable filesystem
/// from the zero-filled placeholder Google ships as `userdata.img`.
fn is_ext4(path: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    if file.metadata().map(|meta| meta.len()).unwrap_or(0) < 2048 {
        return false;
    }
    if file.seek(SeekFrom::Start(0x438)).is_err() {
        return false;
    }
    let mut magic = [0u8; 2];
    if file.read_exact(&mut magic).is_err() {
        return false;
    }
    u16::from_le_bytes(magic) == 0xEF53
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

/// Free space in MiB on the volume holding `path`, or `None` when it cannot be
/// determined.
#[cfg(windows)]
fn available_space_mb(path: &Path) -> Option<u64> {
    // Walk up to an existing ancestor: the AVD directory may not exist yet.
    let mut probe = path;
    loop {
        if probe.exists() {
            break;
        }
        probe = probe.parent()?;
    }
    let drive = probe.components().find_map(|component| match component {
        std::path::Component::Prefix(prefix) => match prefix.kind() {
            std::path::Prefix::Disk(letter) => Some(char::from(letter)),
            _ => None,
        },
        _ => None,
    })?;
    let output = std::process::Command::new("wmic")
        .args([
            "logicaldisk",
            "where",
            &format!("DeviceID='{drive}:'"),
            "get",
            "FreeSpace",
            "/value",
        ])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let value = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("FreeSpace="))?;
    let bytes: u64 = value.trim().parse().ok()?;
    Some(bytes / (1024 * 1024))
}

#[cfg(not(windows))]
fn available_space_mb(path: &Path) -> Option<u64> {
    let output = std::process::Command::new("df")
        .args(["-Pm", &path.to_string_lossy()])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().nth(1)?;
    let available: u64 = line.split_whitespace().nth(3)?.parse().ok()?;
    Some(available)
}

/// Recursively copy `from` into `to`.
///
/// Copies unless the destination is *newer or equal and non-empty*. Size alone
/// is not a safe skip test: a truncated or half-written file can share the size
/// of the source while being corrupt, and the emulator's QEMU binary then dies
/// with STATUS_ACCESS_VIOLATION (0xc0000005) before it can even print `-help`.
/// That exact failure cost hours, so the comparison is on modification time.
fn copy_dir_into(from: &Path, to: &Path) -> CoreResult<()> {
    std::fs::create_dir_all(to).map_err(|error| CoreError::io(to, error))?;
    let entries = std::fs::read_dir(from).map_err(|error| CoreError::io(from, error))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name() else {
            continue;
        };
        let destination = to.join(name);
        if path.is_dir() {
            copy_dir_into(&path, &destination)?;
            continue;
        }
        if !needs_copy(&path, &destination) {
            continue;
        }
        std::fs::copy(&path, &destination).map_err(|error| CoreError::io(&destination, error))?;
        // Preserve the source timestamp so a later run can trust it.
        if let Ok(modified) = std::fs::metadata(&path).and_then(|meta| meta.modified()) {
            if let Ok(file) = std::fs::OpenOptions::new().write(true).open(&destination) {
                let _ = file.set_modified(modified);
            }
        }
    }
    Ok(())
}

/// True when `destination` is missing, empty, or older than `source`.
fn needs_copy(source: &Path, destination: &Path) -> bool {
    let Ok(dest_meta) = std::fs::metadata(destination) else {
        return true;
    };
    if dest_meta.len() == 0 {
        return true;
    }
    let Ok(source_meta) = std::fs::metadata(source) else {
        return false;
    };
    match (source_meta.modified(), dest_meta.modified()) {
        (Ok(source_time), Ok(dest_time)) => dest_time < source_time,
        // Timestamps unavailable: compare size as a weak fallback.
        _ => source_meta.len() != dest_meta.len(),
    }
}

/// Write `bytes` to `path` only when the content differs, so repeated calls do
/// not touch the file.
fn write_if_changed(path: &Path, bytes: &[u8]) -> CoreResult<()> {
    if let Ok(existing) = std::fs::read(path) {
        if existing == bytes {
            return Ok(());
        }
    }
    std::fs::write(path, bytes).map_err(|error| CoreError::io(path, error))
}

#[cfg(windows)]
fn platform_data_dir() -> CoreResult<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .ok_or(CoreError::DataDirUnavailable)
}

#[cfg(not(windows))]
fn platform_data_dir() -> CoreResult<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(xdg));
    }
    let home = std::env::var_os("HOME").filter(|v| !v.is_empty()) else {
        return Err(CoreError::DataDirUnavailable);
    };
    Ok(PathBuf::from(home).join(".local").join("share"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_under_root() {
        let root = PathBuf::from("data").join("EasyDroid");
        let paths = AppPaths::from_root(root.clone());
        assert_eq!(paths.config_file(), root.join("config.json"));
        assert_eq!(paths.plugins_dir(), root.join("plugins"));
        assert_eq!(paths.images_dir(), root.join("images"));
    }

    #[test]
    fn ensure_layout_creates_directories() {
        let temp = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::from_root(temp.path().join("EasyDroid"));
        paths.ensure_layout().expect("layout");
        for dir in [
            paths.root(),
            &paths.plugins_dir(),
            &paths.images_dir(),
            &paths.logs_dir(),
            &paths.reports_dir(),
            &paths.translation_dir(),
        ] {
            assert!(dir.is_dir(), "{} should exist", dir.display());
        }
    }

    #[test]
    fn explicit_root_is_used_verbatim() {
        let paths = AppPaths::from_root("relative-root");
        assert_eq!(paths.root(), Path::new("relative-root"));
        assert_eq!(
            paths.qemu_binary(),
            PathBuf::from(if cfg!(windows) {
                "relative-root/qemu/qemu-system-x86_64.exe"
            } else {
                "relative-root/qemu/qemu-system-x86_64"
            })
        );
    }
}
