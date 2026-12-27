// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! QEMU launch specification and process control.
//!
//! The emulator is a normal child process: arguments are passed as an argv
//! array (never through a shell), stdout/stderr go to a log file, and the
//! serial console is captured separately. The UI can show both tails.
//!
//! The used image layout is the one produced by the LineageOS pipeline:
//! `system.img`, `vendor.img`, optional `userdata.img`, optional `kernel` and
//! `initrd.img`. It is intentionally simple; the Android boot protocol is
//! still being brought up (see docs/architecture.md).

use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::config::{AccelKind, AppConfig, RendererKind, CROSVM_MIN_MEMORY_MB};
use crate::error::{CoreError, CoreResult};
use crate::paths::AppPaths;

/// Kernel command line for the experimental direct-kernel boot path.
pub const BOOT_CMDLINE: &str =
    "console=ttyS0,115200n8 androidboot.hardware=easydroid androidboot.selinux=permissive androidboot.console=ttyS0";

#[derive(Debug, Clone)]
pub struct LaunchSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub working_dir: PathBuf,
    pub log_path: PathBuf,
    pub serial_log_path: PathBuf,
    /// The display adapter that was actually selected.
    pub display_device: String,
    /// False when the requested GPU renderer was downgraded because the QEMU
    /// build lacks virglrenderer. The UI surfaces this instead of pretending the
    /// GPU path is active.
    pub gpu_accelerated: bool,
    /// Extra directories to prepend to `PATH` for the child.
    pub path_dirs: Vec<PathBuf>,
    /// Environment variables the child needs (the emulator launcher requires
    /// `ANDROID_SDK_ROOT` and `ANDROID_AVD_HOME` to find its own layout).
    pub env: Vec<(String, String)>,
    /// The adb serial this backend will register.
    pub adb_serial: String,
    /// QMP monitor port, present only when the adb channel is off: the key
    /// overlay injects input through QEMU's own monitor then, so it keeps
    /// working with no adb server and no port forward.
    pub qmp_port: Option<u16>,
}

impl LaunchSpec {
    /// Shell-like representation for display/copy only. It is never executed.
    pub fn display_command(&self) -> String {
        let mut parts = Vec::with_capacity(self.args.len() + 1);
        parts.push(quote(&self.program.to_string_lossy()));
        for arg in &self.args {
            parts.push(quote(arg));
        }
        parts.join(" ")
    }
}

fn quote(value: &str) -> String {
    if value.is_empty()
        || value.contains(' ')
        || value.contains('\t')
        || value.contains('"')
        || value.contains('\'')
    {
        format!("\"{}\"", value.replace('"', "\\\""))
    } else {
        value.to_string()
    }
}

/// QEMU's option parser treats `,` as a separator; double it for literal
/// commas in Windows paths (rare, but user profile directories can contain
/// them).
fn escape_option_value(value: &Path) -> String {
    value.to_string_lossy().replace(',', ",,")
}

/// Build the argv for one emulator run. `stamp` is used to keep log file names
/// unique (normally a UTC timestamp from the caller).
pub fn build_launch_spec(
    config: &AppConfig,
    paths: &AppPaths,
    program: &Path,
    stamp: &str,
) -> CoreResult<LaunchSpec> {
    // Probing runs the binary once, so it is done here rather than per launch
    // option and never in a hot path.
    let caps = probe_display_caps(program);
    build_launch_spec_with_caps(config, paths, program, stamp, caps)
}

/// Same as [`build_launch_spec`] but with the display capabilities supplied by
/// the caller. Tests use this to exercise both the GL and the downgraded paths
/// without needing a real QEMU binary on disk.
pub fn build_launch_spec_with_caps(
    config: &AppConfig,
    paths: &AppPaths,
    program: &Path,
    stamp: &str,
    caps: DisplayCaps,
) -> CoreResult<LaunchSpec> {
    config.validate()?;

    let images = config.resolved_images_dir(paths);
    let system_image = images.join("system.img");
    if !system_image.is_file() {
        return Err(CoreError::MissingImage(system_image));
    }

    let stamp = sanitize_stamp(stamp);
    let serial_log_path = paths.logs_dir().join(format!("serial-{stamp}.log"));
    let log_path = paths.logs_dir().join(format!("qemu-{stamp}.log"));

    // The Android Emulator launcher is a different program with a different
    // option language from upstream QEMU: it takes `-sysdir`/`-system`/`-data`
    // and `-accel on|off|auto`, and it rejects `-machine`, `-smp`, `-m` and
    // `-display`. Emitting QEMU flags to it fails at startup, so the two
    // backends build entirely separate argument lists.
    let using_emulator = is_emulator_launcher(program);
    let (device, gl_ok) = caps.pick(config.renderer);
    // QEMU's own SDL window is the only display. It is suppressed only by an
    // explicit headless request (CI, diagnostics).
    let want_window = !config.headless;

    let mut args: Vec<String> = Vec::with_capacity(40);
    let qmp_port = if using_emulator {
        build_emulator_args(config, &images, paths, want_window, &mut args)?
    } else {
        build_qemu_args(config, &images, program, want_window, device, &mut args)
    };

    for extra in config.extra_args() {
        args.push(extra.to_string());
    }

    Ok(LaunchSpec {
        program: program.to_path_buf(),
        args,
        working_dir: paths.root().to_path_buf(),
        log_path,
        serial_log_path,
        display_device: device.as_str().to_string(),
        gpu_accelerated: gl_ok,
        path_dirs: paths.emulator_lib_dirs(),
        env: emulator_env(config, paths, program)?,
        adb_serial: adb_serial(config, program),
        qmp_port,
    })
}

/// Environment the child process needs.
///
/// The emulator launcher refuses to start without a valid SDK root, and it
/// finds its AVDs through `ANDROID_AVD_HOME`. Both point into the app's own data
/// directory, so a user with no Android SDK installed can still run.
fn emulator_env(
    config: &AppConfig,
    paths: &AppPaths,
    program: &Path,
) -> CoreResult<Vec<(String, String)>> {
    if !is_emulator_launcher(program) {
        return Ok(Vec::new());
    }
    let sdk = paths.ensure_sdk(config)?;
    Ok(vec![
        ("ANDROID_SDK_ROOT".to_string(), sdk.display().to_string()),
        ("ANDROID_HOME".to_string(), sdk.display().to_string()),
        (
            "ANDROID_AVD_HOME".to_string(),
            paths.avd_home().display().to_string(),
        ),
    ])
}

/// Arguments for Google's Android Emulator launcher.
///
/// Verified against emulator 37.4.2.0. The launcher:
///
/// - **requires a valid SDK root** (`platform-tools/` beside `emulator/`) and
///   an AVD; without them it exits with "Cannot find valid sdk root path" or
///   "Broken AVD system path";
/// - resolves its own DLLs, which is why it must be used instead of invoking
///   the package's QEMU directly — a direct QEMU call cannot find
///   `libandroid-emu-*.dll` and shows a modal "was not found" dialog;
/// - takes `-accel on|off|auto`, never `-accel whpx`;
/// - rejects QEMU's `-machine`, `-smp`, `-m` and `-display`;
/// - registers its guest with adb as `emulator-5554`;
/// - forwards anything after `-qemu` to its internal QEMU, which is how the
///   QMP monitor is exposed when the adb channel is off.
///
/// Returns the QMP monitor port (when `adb_enabled` is off) so the caller can
/// wire a monitor-backed input channel. The ranchu device model ships its own
/// virtio keyboard/tablet, so no extra `-device` is needed here — only the
/// `-qmp` listener.
fn build_emulator_args(
    config: &AppConfig,
    _images: &Path,
    paths: &AppPaths,
    want_window: bool,
    args: &mut Vec<String>,
) -> CoreResult<Option<u16>> {
    let avd = paths.ensure_avd(config)?;
    push_pair(args, "-avd", &avd);

    // QEMU's SDL window (via the launcher) is the display now that scrcpy is
    // gone. `-no-window` is only for explicit headless runs (CI, diagnostics).
    if !want_window {
        args.push("-no-window".into());
    }
    args.push("-no-audio".into());
    args.push("-no-snapshot".into());
    push_pair(
        args,
        "-accel",
        match config.accel {
            AccelKind::Whpx => "on",
            AccelKind::Tcg => "off",
        },
    );
    // Software rendering: the GPU path needs host drivers a headless WHPX host
    // may not expose.
    push_pair(args, "-gpu", "swiftshader_indirect");

    // With the adb channel off the launcher must still accept keyboard/mouse
    // injection from the key overlay. Its internal QEMU speaks QMP like any
    // other QEMU; expose it through the standard pass-through. The launcher's
    // own gadget exposes adb on the guest side, but with adb off we never
    // resolve or talk to adb — the host port the launcher would use is simply
    // not forwarded by anything we control.
    let qmp_port = (!config.adb_enabled).then(|| {
        let port = config
            .adb_port
            .saturating_add(QMP_PORT_OFFSET)
            .max(1);
        args.push("-qemu".into());
        push_pair(
            args,
            "-qmp",
            &format!("tcp:127.0.0.1:{port},server,nowait"),
        );
        port
    });

    Ok(qmp_port)
}

/// Arguments for a standalone upstream QEMU binary.
///
/// Returns the QMP monitor port when `adb_enabled` is off, so the caller can
/// wire a monitor-backed input channel for the key overlay.
fn build_qemu_args(
    config: &AppConfig,
    images: &Path,
    program: &Path,
    want_window: bool,
    device: DisplayDevice,
    args: &mut Vec<String>,
) -> Option<u16> {
    if let Some(bios) = bios_dir(program) {
        push_pair(args, "-L", &bios.to_string_lossy());
    }

    push_pair(args, "-name", "EasyDroid");
    push_pair(args, "-accel", accel_arg(config.accel));
    push_pair(args, "-machine", "q35");
    push_pair(args, "-cpu", "max");
    push_pair(args, "-smp", &config.cpu_cores.to_string());
    push_pair(args, "-m", &format!("{}M", config.ram_mb));

    if !want_window {
        push_pair(args, "-display", "none");
    } else if config.renderer == RendererKind::Software {
        push_pair(args, "-display", "sdl,show-cursor=off");
    } else {
        push_pair(args, "-display", "sdl,gl=es,show-cursor=off");
    }

    // Select the ANGLE backend inside the guest-visible GL implementation.
    // D3D11 is ANGLE's default; Vulkan must be requested explicitly.
    if config.renderer == RendererKind::Vulkan {
        args.push("-set".into());
        args.push("egl.angle_backend=vulkan".into());
    }

    push_pair(args, "-device", device.as_str());

    // Android consoles are noisy and useful; keep them out of the main log.
    push_pair(
        args,
        "-serial",
        &format!("file:{}", images.join("serial.log").to_string_lossy()),
    );
    push_pair(args, "-monitor", "none");
    args.push("-no-user-config".into());

    // AOSP/LineageOS emulator images name the kernel `kernel-ranchu`; accept
    // either that or a plain `kernel`.
    let kernel = if images.join("kernel").is_file() {
        images.join("kernel")
    } else {
        images.join("kernel-ranchu")
    };
    let initrd = images.join("initrd.img");
    if kernel.is_file() {
        let mut cmdline = BOOT_CMDLINE.to_string();
        // The translation layer is chosen from the host CPU, not a config
        // option: AMD hosts use libndk, Intel hosts use libhoudini.
        let layer = crate::cpu::detect_cpu_vendor().translation_layer();
        cmdline.push_str(&format!(" easydroid.translation={layer}"));
        push_pair(args, "-kernel", &kernel.to_string_lossy());
        if initrd.is_file() {
            push_pair(args, "-initrd", &initrd.to_string_lossy());
        }
        push_pair(args, "-append", &cmdline);
    }

    drive(args, "system", &images.join("system.img"), true);
    let vendor = images.join("vendor.img");
    if vendor.is_file() {
        drive(args, "vendor", &vendor, true);
    }
    let userdata = images.join("userdata.img");
    if userdata.is_file() {
        drive(args, "userdata", &userdata, false);
    }

    // The adb host-forward is optional: with the adb channel off, no host port
    // is exposed at all, and input is injected through the QEMU monitor
    // (`-qmp`) into the guest's virtio keyboard/tablet instead. QEMU's own
    // window and the key overlay do not depend on adb.
    let qmp_port = (!config.adb_enabled).then(|| {
        let port = config
            .adb_port
            .saturating_add(QMP_PORT_OFFSET)
            .max(1);
        push_pair(
            args,
            "-qmp",
            &format!("tcp:127.0.0.1:{port},server,nowait"),
        );
        // The QMP input backend injects into these two guest devices. Without
        // them `input-send-event` has nothing to feed and the guest never sees
        // a tap or key.
        push_pair(args, "-device", "virtio-keyboard-pci");
        push_pair(args, "-device", "virtio-tablet-pci");
        port
    });

    let netdev = if config.adb_enabled {
        format!(
            "user,id=net0,hostfwd=tcp:127.0.0.1:{}-:5555",
            config.adb_port
        )
    } else {
        "user,id=net0".to_string()
    };
    push_pair(args, "-netdev", &netdev);
    push_pair(args, "-device", "virtio-net-pci,netdev=net0");
    qmp_port
}

/// Ports for the QMP monitor sit above the adb port so the two never collide.
const QMP_PORT_OFFSET: u16 = 10_000;
/// The adb serial a launcher registers its guest under.
///
/// Google's Android Emulator registers the device as `emulator-<console port>`,
/// *not* as `127.0.0.1:<adb port>`: the two numbers differ and the emulator
/// owns the mapping. Using the wrong serial is why adb-driven features (key
/// injection) would never find the device even after a clean boot.
pub fn adb_serial(config: &AppConfig, program: &Path) -> String {
    if is_emulator_launcher(program) {
        // 5554 is the first console port; each running emulator takes the next.
        format!("emulator-{}", EMULATOR_CONSOLE_PORT)
    } else {
        format!("127.0.0.1:{}", config.adb_port)
    }
}

/// First console port an Android Emulator instance claims.
pub const EMULATOR_CONSOLE_PORT: u16 = 5554;

/// True when `program` speaks the Android Emulator option language.
///
/// That covers both `emulator.exe` and the QEMU fork bundled inside the
/// package: the fork lives under an `emulator/` directory and accepts
/// `-sysdir`/`-system`/`-data`/`-accel on`, which upstream QEMU rejects.
fn is_emulator_launcher(program: &Path) -> bool {
    let is_launcher = program
        .file_stem()
        .and_then(|name| name.to_str())
        .map(|name| name.eq_ignore_ascii_case("emulator"))
        .unwrap_or(false);
    if is_launcher {
        return true;
    }
    program.components().any(|part| {
        part.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case("emulator")
    })
}

/// Firmware directory shipped with the QEMU binary, if it exists.
///
/// QEMU looks for its BIOS/ROM files under `<prefix>/share/qemu`. Our build
/// places them in `share/qemu` next to the executable, so `-L` must point at
/// that directory — pointing at `share` fails with "could not load PC BIOS".
fn bios_dir(program: &Path) -> Option<PathBuf> {
    let parent = program.parent()?;
    let nested = parent.join("share").join("qemu");
    if nested.is_dir() {
        return Some(nested);
    }
    let flat = parent.join("share");
    flat.is_dir().then_some(flat)
}

/// Which display devices a QEMU binary actually supports.
///
/// This matters: `virtio-vga-gl` only exists when QEMU was built with
/// virglrenderer. Assuming it is present made the emulator fail to start with
/// `'virtio-vga-gl' is not a valid device model name`. The capability is probed
/// once per binary and cached, then used to pick a device that really works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayCaps {
    /// `virtio-vga-gl` (virglrenderer) is available.
    pub virtio_vga_gl: bool,
    /// `virtio-gpu-pci` is available (plain, no GL).
    pub virtio_gpu: bool,
    /// `virtio-vga` is available.
    pub virtio_vga: bool,
}

impl DisplayCaps {
    /// The best device for the requested renderer, given what the binary has.
    ///
    /// ANGLE and Vulkan both need a GL-capable virtio device. When the binary
    /// cannot provide one, the launch falls back to plain `virtio-vga` and the
    /// caller reports that the GPU path was downgraded — silently emitting a
    /// device QEMU rejects is what broke startup.
    pub fn pick(self, renderer: RendererKind) -> (DisplayDevice, bool) {
        let wants_gl = matches!(renderer, RendererKind::Angle | RendererKind::Vulkan);
        if wants_gl && self.virtio_vga_gl {
            return (DisplayDevice::VirtioVgaGl, true);
        }
        if !wants_gl && self.virtio_vga {
            // Software rendering wants a VGA-compatible adapter: virtio-gpu has
            // no legacy framebuffer and shows nothing in an SDL window.
            return (DisplayDevice::VirtioVga, true);
        }
        // Downgrade: no GL-capable device in this build.
        let device = if self.virtio_vga {
            DisplayDevice::VirtioVga
        } else {
            DisplayDevice::VirtioGpu
        };
        (device, !wants_gl)
    }
}

/// The `-device` value used for the guest's display adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayDevice {
    VirtioVgaGl,
    VirtioGpu,
    VirtioVga,
}

impl DisplayDevice {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::VirtioVgaGl => "virtio-vga-gl",
            Self::VirtioGpu => "virtio-gpu-pci",
            Self::VirtioVga => "virtio-vga",
        }
    }
}

/// Probe a QEMU binary for the display devices it supports.
///
/// Runs `-device help` once and scans the output. A probe failure is treated as
/// "nothing but the safe default", so a broken probe degrades instead of
/// producing an invalid command line.
pub fn probe_display_caps(program: &Path) -> DisplayCaps {
    let mut command = Command::new(program);
    command.args(["-device", "help"]);
    if let Some(bios) = bios_dir(program) {
        command.arg("-L").arg(bios);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let output = command.output();
    let Ok(output) = output else {
        return DisplayCaps {
            virtio_vga_gl: false,
            virtio_gpu: false,
            virtio_vga: true,
        };
    };
    let text = String::from_utf8_lossy(&output.stdout).to_string();
    DisplayCaps {
        virtio_vga_gl: text.contains("virtio-vga-gl"),
        virtio_gpu: text.contains("virtio-gpu-pci"),
        virtio_vga: text.contains("virtio-vga"),
    }
}

fn accel_arg(accel: AccelKind) -> &'static str {
    match accel {
        AccelKind::Whpx => "whpx",
        AccelKind::Tcg => "tcg",
    }
}

fn push_pair(args: &mut Vec<String>, flag: &str, value: &str) {
    args.push(flag.to_string());
    args.push(value.to_string());
}

fn drive(args: &mut Vec<String>, id: &str, image: &Path, read_only: bool) {
    let mut drive_value = format!(
        "file={},if=none,id={id},format=raw",
        escape_option_value(image)
    );
    if read_only {
        drive_value.push_str(",readonly=on");
    }
    push_pair(args, "-drive", &drive_value);

    let device = format!("virtio-blk-pci,drive={id},serial={id}");
    push_pair(args, "-device", &device);
}

fn sanitize_stamp(stamp: &str) -> String {
    let cleaned: String = stamp
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(64)
        .collect();
    if cleaned.is_empty() {
        "run".to_string()
    } else {
        cleaned
    }
}

/// Snapshot for the UI. Paths are strings so the struct serializes cleanly.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmulatorStatus {
    pub running: bool,
    pub pid: Option<u32>,
    pub log_path: Option<PathBuf>,
    pub serial_log_path: Option<PathBuf>,
}

/// Locate the crosvm binary. The packaged crosvm (GUI subsystem) is preferred;
/// a development build and an explicit override are accepted as fallbacks.
pub fn crosvm_binary() -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(value) = std::env::var("EASYDROID_CROSVM_PATH") {
        let value = value.trim();
        if !value.is_empty() {
            candidates.push(PathBuf::from(value));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("crosvm.exe"));
            candidates.push(dir.join("crosvm").join("crosvm.exe"));
        }
    }
    // Development fallbacks used by this checkout. The artifact build is a GUI
    // subsystem executable; the debug build is another valid source.
    candidates.push(PathBuf::from(
        r"D:\easydroid\artifacts\android12-crosvm-2026-12-19\crosvm.exe",
    ));
    candidates.push(PathBuf::from(r"D:\crosvm-src\target\debug\crosvm.exe"));
    candidates.into_iter().find(|path| path.is_file())
}

fn crosvm_requirement(path: &Path) -> CoreResult<()> {
    if path.is_file() {
        Ok(())
    } else {
        Err(CoreError::MissingImage(path.to_path_buf()))
    }
}

pub fn crosvm_images_dir(config: &AppConfig, paths: &AppPaths) -> CoreResult<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(value) = std::env::var("EASYDROID_CROSVM_IMAGES") {
        let value = value.trim();
        if !value.is_empty() {
            candidates.push(PathBuf::from(value));
        }
    }
    // The ARM translation layer has to match the image set: the libhoudini set
    // carries libhoudini.so, the ndk set libndk_translation.so (see docs/image-fixes-20261227.md).
    match config.arm_translation {
        crate::ArmTranslation::Houdini => {
            candidates.push(PathBuf::from(r"D:\crosvm-exp\images-houdini-1280"));
            candidates.push(PathBuf::from(r"D:\crosvm-exp\images-mini160"));
        }
        crate::ArmTranslation::Ndk => {
            candidates.push(PathBuf::from(r"D:\crosvm-exp\images-mini160"));
        }
    }
    candidates.push(config.resolved_images_dir(paths));
    candidates
        .into_iter()
        .find(|dir| {
            dir.join("system.img").is_file()
                && dir.join("vendor.img").is_file()
                && dir.join("userdata.img").is_file()
                && dir.join("kernel-ranchu").is_file()
        })
        .ok_or_else(|| CoreError::MissingImage(config.resolved_images_dir(paths).join("system.img")))
}

fn crosvm_ramfs(images_dir: &Path) -> CoreResult<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(value) = std::env::var("EASYDROID_CROSVM_RAMFS") {
        let value = value.trim();
        if !value.is_empty() {
            candidates.push(PathBuf::from(value));
        }
    }
    if let Some(parent) = images_dir.parent() {
        candidates.push(parent.join("mini-init-ramfs.img"));
    }
    candidates.push(PathBuf::from(r"D:\crosvm-exp\mini-init-ramfs.img"));
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| CoreError::MissingImage(PathBuf::from("mini-init-ramfs.img")))
}

/// Find a real hardware Vulkan ICD manifest (never SwiftShader).
///
/// NVIDIA/AMD/Intel ship their manifests under DriverStore on Windows; the
/// Khronos registry key is not always present. An explicitly configured
/// VK_DRIVER_FILES / VK_ICD_FILENAMES wins, unless it points at SwiftShader.
fn crosvm_vulkan_icd() -> Option<PathBuf> {
    for key in ["VK_DRIVER_FILES", "VK_ICD_FILENAMES"] {
        if let Ok(value) = std::env::var(key) {
            for part in value.split(';') {
                let path = PathBuf::from(part.trim());
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                if path.is_file() && !name.contains("swiftshader") && !name.contains("lavapipe") {
                    return Some(path);
                }
            }
        }
    }

    let mut candidates = Vec::new();
    for name in ["nv-vk64.json", "amd-vulkan64.json", "igvk64.json"] {
        let direct = PathBuf::from(r"C:\Windows\System32").join(name);
        if direct.is_file() {
            candidates.push(direct);
        }
    }
    // NVIDIA manifests live in a versioned nv_dispi.inf_amd64_* DriverStore
    // folder. Scan directory names only; this is quick and version-agnostic.
    if let Ok(entries) = std::fs::read_dir(r"C:\Windows\System32\DriverStore\FileRepository") {
        for entry in entries.flatten() {
            let dir = entry.path();
            if !dir.is_dir() {
                continue;
            }
            if let Some(name) = dir.file_name().and_then(|n| n.to_str()) {
                let lower = name.to_ascii_lowercase();
                if lower.starts_with("nv_dispi.inf_amd64")
                    || lower.starts_with("amd")
                    || lower.starts_with("igdlh")
                {
                    for manifest in ["nv-vk64.json", "amd-vulkan64.json", "igvk64.json"] {
                        let path = dir.join(manifest);
                        if path.is_file() {
                            candidates.push(path);
                        }
                    }
                }
            }
        }
    }
    candidates.sort();
    candidates.into_iter().next()
}

/// Environment switch for the experimental low-memory balloon mode.
///
/// Set it to the MiB of guest RAM that should be available at boot *outside*
/// the virtio balloon, e.g. `2048` with `ramMb = 3072`. `-m` stays the ceiling;
/// `crosvm --init-mem` pre-inflates the balloon by `ceiling - value`, and WHPX
/// hands the inflated pages back to Windows (`WHvUnmapGpaRange` +
/// `OfferVirtualMemory`) so they cost no host RAM until the guest asks for
/// them again. crosvm always advertises `VIRTIO_BALLOON_F_DEFLATE_ON_OOM`, so
/// a guest under pressure can deflate the balloon up to the `-m` ceiling.
///
/// Unset, non-numeric, or >= the ceiling keeps today's `-m`-only launch;
/// values below [`CROSVM_MIN_MEMORY_MB`] clamp up to it. The knob is an env
/// switch (not a config field / UI control) until a VM slot proves the balloon
/// path; see D:\crosvm-exp\lowmem-REPORT-20261226.md.
pub const CROSVM_INIT_MEM_ENV: &str = "EASYDROID_CROSVM_INIT_MEM_MB";

/// Parse [`CROSVM_INIT_MEM_ENV`] against the `-m` ceiling. `None` means "do
/// not pass `--init-mem`" (normal launch).
fn crosvm_init_mem_mb(ram_mb: u32) -> Option<u32> {
    let raw = std::env::var(CROSVM_INIT_MEM_ENV).ok()?;
    let requested: u32 = raw.trim().parse().ok()?;
    let init = requested.clamp(CROSVM_MIN_MEMORY_MB, ram_mb);
    (init < ram_mb).then_some(init)
}

/// Build a crosvm launch spec with a unique instance id.
///
/// `instance` must be unique per VM: it feeds the named pipes, serial files,
/// crosvm logs and the instance working directory. No global pipe name is used,
/// so several instances can run at the same time.
pub fn build_crosvm_launch_spec(
    config: &AppConfig,
    paths: &AppPaths,
    program: &Path,
    instance: &str,
) -> CoreResult<LaunchSpec> {
    if !program.is_file() {
        return Err(CoreError::CrosvmNotFound(program.to_path_buf()));
    }
    let images_dir = crosvm_images_dir(config, paths)?;
    for name in [
        "system.img",
        "vendor.img",
        "userdata.img",
        "product.img",
        "system_ext.img",
        "kernel-ranchu",
    ] {
        crosvm_requirement(&images_dir.join(name))?;
    }
    let ramfs = crosvm_ramfs(&images_dir)?;

    let run_dir = paths.root().join("instances").join(instance);
    let crosvm_logs_dir = run_dir.join("crosvm-logs");
    std::fs::create_dir_all(&crosvm_logs_dir).map_err(|e| CoreError::io(&crosvm_logs_dir, e))?;
    let log_path = run_dir.join("crosvm.log");
    let hvc0_log = run_dir.join("serial-console.log");
    let hvc1_log = run_dir.join("serial-logcat.log");
    let service_pipe = format!(r"\\.\pipe\easydroid-{instance}");
    let console_pipe = format!(r"\\.\pipe\easydroid-console-{instance}");

    // Clamp once with the same bounds as Resolution::validate. The clamped
    // mode feeds all three crosvm consumers: --gpu displays, the multi-touch
    // range, and the guest HWC mode passed on the kernel cmdline.
    let mode = config.resolution.clamped();
    let width = mode.width;
    let height = mode.height;
    // GuestComposer's getDisplayConfigsFromSystemProp parses the vendor
    // property in groups of five ints: ints 1/2 are width/height and int 3 is
    // copied into both dpiX and dpiY. Those are HWC mode metadata, not
    // Android's logical UI density: SurfaceFlinger reads qemu.sf.lcd_density
    // and falls back to the build-time ro.sf.lcd_density (320 in the vendor
    // image). easydisplaydpi is the value a vendor early-init hook must map to
    // qemu.sf.lcd_density before SurfaceFlinger starts; the current shared
    // vendor.img does not consume it yet, so the desktop density is unchanged
    // until that guest-side hook lands.
    let dpi = mode.dpi;
    let ram_mb = config.crosvm_memory_mb();
    let cpu_cores = config.cpu_cores.clamp(2, 4);
    // EasyDroid: the default is ANGLE's Vulkan backend on a real hardware ICD
    // with the guest kept on GLES (vulkan=false). Verified 2026-12-26: the guest
    // Vulkan/ASG-ring path intermittently SEGVs the guest RenderThread
    // (com.android.settings, later Cromite), while "guest GLES + host ANGLE
    // Vulkan" booted to the launcher with zero RenderThread SEGV and correct
    // WebView/rendering. RendererKind::Vulkan opts back into guest Vulkan;
    // RendererKind::Software keeps SwiftShader as a compatibility fallback
    // (Settings -> software renderer, or EASYDROID_CROSVM_SOFTWARE_RENDER=1 /
    // ANGLE_DEFAULT_PLATFORM=swiftshader).
    let vulkan_icd = crosvm_vulkan_icd();
    let software_render = matches!(config.renderer, RendererKind::Software)
        || std::env::var("EASYDROID_CROSVM_SOFTWARE_RENDER")
            .map(|value| value == "1" || value.eq_ignore_ascii_case("true"))
            .unwrap_or(false)
        || std::env::var("ANGLE_DEFAULT_PLATFORM")
            .map(|value| value.eq_ignore_ascii_case("swiftshader"))
            .unwrap_or(false)
        || std::env::var("EASYDROID_CROSVM_ENABLE_VULKAN")
            .map(|value| value == "0")
            .unwrap_or(false);
    let hardware_vulkan = !software_render && vulkan_icd.is_some();
    // Guest Vulkan (gfxstream Vulkan capset + wsi=vk) is opt-in: it is the path
    // whose ASG ring intermittently SEGVs the guest RenderThread.
    let guest_vulkan = hardware_vulkan && matches!(config.renderer, RendererKind::Vulkan);
    let vulkan = if guest_vulkan { "true" } else { "false" };
    let wsi = if guest_vulkan { "wsi=vk," } else { "" };

    let mut args: Vec<String> = vec![
        "--log-level".into(),
        "warn".into(),
        "run-mp".into(),
        "--hypervisor".into(),
        "whpx".into(),
        "--disable-sandbox".into(),
        "--logs-directory".into(),
        crosvm_logs_dir.to_string_lossy().into_owned(),
        "-m".into(),
        ram_mb.to_string(),
        "-c".into(),
        cpu_cores.to_string(),
        "-s".into(),
        service_pipe,
        "--gpu".into(),
        format!(
            "backend=gfxstream,egl=true,glx=false,gles=true,surfaceless=true,vulkan={vulkan},{wsi}displays=[[mode=windowed[{width},{height}],hidden=false,refresh-rate=60]]"
        ),
        "--input".into(),
        "mouse[path=dummy]".into(),
        "--input".into(),
        format!("multi-touch[path=dummy,width={width},height={height}]"),
        // EasyDroid: Goldfish battery for Android healthd/BatteryService.
        "--battery".into(),
        "type=goldfish".into(),
    ];
    // Experimental low-memory mode: keep `-m` as the ceiling and let the
    // virtio balloon (already on by default) start pre-inflated.
    if let Some(init_mem_mb) = crosvm_init_mem_mb(ram_mb) {
        args.push("--init-mem".into());
        args.push(init_mem_mb.to_string());
    }
    for (name, ro) in [
        ("system.img", "true"),
        ("vendor.img", "true"),
        ("userdata.img", "false"),
        ("product.img", "true"),
        ("system_ext.img", "true"),
    ] {
        args.push("-b".into());
        args.push(format!(
            "ro={ro},sparse=false,path={}",
            images_dir.join(name).to_string_lossy()
        ));
    }
    args.extend([
        "-i".into(),
        ramfs.to_string_lossy().into_owned(),
        "-p".into(),
        // EasyDroid: the guest HWC (hwcomposer.ranchu GuestComposer) takes its
        // primary display config from the vendor property
        // `hwservicemanager.external.displays`, NOT from `--gpu displays`. That
        // property cannot be changed per resolution without editing vendor.img,
        // so pass the wanted mode here and let the vendor init rc
        // (/vendor/etc/init/zz-easydroid-reinput.rc, `on early-init`) set it from
        // ${ro.boot.easydisplay} before SurfaceFlinger loads the composer.
        // Five ints per display: the guest uses ints 1/2 as width/height and
        // int 3 for both dpiX and dpiY; int 0 is unused, int 4 is ignored and
        // the HWC refresh rate is hard-coded to 160 in the guest source.
        format!(
            "kfence.sample_interval=0 panic=-1 console=ttyS0 earlycon=uart8250,io,0x3f8 console=ttyS0,115200n8 loglevel=3 androidboot.verbose=1 androidboot.hardware=ranchu androidboot.selinux=permissive androidboot.console=ttyS0 androidboot.logcat=*:w androidboot.hardwareegl=emulation androidboot.qemu.gltransport.name=virtio-gpu-asg virtio_gpu.virglhack=0 androidboot.easydisplay=0,{width},{height},{dpi},{dpi} androidboot.easydisplaydpi={dpi}"
        ),
        "--serial".into(),
        format!("type=namedpipe,path={console_pipe},console,earlycon"),
        "--serial".into(),
        format!("type=file,path={},hardware=virtio-console,name=console", hvc0_log.to_string_lossy()),
        "--serial".into(),
        format!("type=file,path={},hardware=virtio-console,name=logcat,num=2", hvc1_log.to_string_lossy()),
        "--log-file".into(),
        log_path.to_string_lossy().into_owned(),
        images_dir.join("kernel-ranchu").to_string_lossy().into_owned(),
    ]);

    let program_dir = program.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut path_dirs: Vec<PathBuf> = Vec::new();
    if hardware_vulkan {
        // Match the validated hardware-Vulkan PATH: gfxstream C157 (in
        // program_dir) + ANGLE 2.1.27045 with a real Vulkan loader, then the
        // Windows system directories. Do not let the SDK gles_* directories
        // shadow ANGLE's libEGL/libGLESv2 in this mode.
        path_dirs.push(program_dir.clone());
        let angle_vk = program_dir.join("angle27045_vk");
        if angle_vk.is_dir() {
            path_dirs.push(angle_vk);
        } else {
            let dev_angle = PathBuf::from(r"D:\crosvm-exp\angle27045_vk");
            if dev_angle.is_dir() {
                path_dirs.push(dev_angle);
            }
        }
    } else {
        // SwiftShader compatibility fallback: the historical diagnostic PATH
        // with the SDK ANGLE/SwiftShader loader and gfxstream C157 in program_dir.
        for extra in [
            PathBuf::from(r"D:\gfxstream-upstream\out"),
            PathBuf::from(r"D:\Android\Sdk\emulator\lib64"),
            PathBuf::from(r"D:\Android\Sdk\emulator\lib64\gles_angle"),
            PathBuf::from(r"D:\Android\Sdk\emulator\lib64\gles_swiftshader"),
            PathBuf::from(r"D:\Android\Sdk\emulator\lib64\vulkan"),
        ] {
            if extra.is_dir() && !path_dirs.iter().any(|dir| dir == &extra) {
                path_dirs.push(extra);
            }
        }
        if !path_dirs.iter().any(|dir| dir == &program_dir) {
            path_dirs.push(program_dir.clone());
        }
    }
    if let Some(root) = std::env::var_os("SystemRoot") {
        let root = PathBuf::from(root);
        let sys32 = root.join("System32");
        if sys32.is_dir() {
            path_dirs.push(sys32);
        }
        if root.is_dir() {
            path_dirs.push(root);
        }
    }

    // Hardware Vulkan: mirror the validated gpu3 environment (ANGLE Vulkan on
    // the NVIDIA/hardware ICD, implicit Vulkan layers disabled, DirectComposition
    // present path disabled). Software fallback keeps SwiftShader with no
    // Vulkan capset.
    let mut env = vec![
        (
            "ANGLE_DEFAULT_PLATFORM".to_string(),
            if hardware_vulkan { "vulkan" } else { "swiftshader" }.to_string(),
        ),
    ];
    if hardware_vulkan {
        if let Some(icd) = &vulkan_icd {
            let icd = icd.to_string_lossy().into_owned();
            env.push(("VK_ICD_FILENAMES".to_string(), icd.clone()));
            env.push(("VK_DRIVER_FILES".to_string(), icd));
        }
        env.push((
            "VK_LOADER_LAYERS_DISABLE".to_string(),
            "~implicit~".to_string(),
        ));
        env.push((
            "EASYDROID_NO_DIRECT_COMPOSITION".to_string(),
            "1".to_string(),
        ));
        // EasyDroid: the host-ANGLE (guest GLES) path intermittently crashes the
        // crosvm Main child inside TextureDraw's glDrawElements (0xC000001D /
        // 0xC0000005, see hostcrash REPORT). gfxstream's
        // EASYDROID_POST_MODE=blit presents through glBlitFramebuffer instead;
        // F1/F2/F3 (1280 x2 + 1600 x1, 420 s each) all stayed alive and focused
        // Lawnchair with Fatal signal 11 = 0. Requires the gfxstream backend DLL
        // with the blit Y-flip fix (sha256 E19A512A…, 2026-12-26 13:33).
        env.push(("EASYDROID_POST_MODE".to_string(), "blit".to_string()));
    }
    Ok(LaunchSpec {
        program: program.to_path_buf(),
        args,
        working_dir: run_dir,
        log_path,
        serial_log_path: hvc1_log,
        display_device: "gfxstream".into(),
        gpu_accelerated: true,
        path_dirs,
        env,
        adb_serial: String::new(),
        qmp_port: None,
    })
}

/// Owns the QEMU child process. Dropping it terminates the process tree so a
/// closed UI never leaves an orphaned emulator behind.
#[derive(Debug, Default)]
pub struct EmulatorProcess {
    child: Option<Child>,
    log_path: Option<PathBuf>,
    serial_log_path: Option<PathBuf>,
}

impl EmulatorProcess {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn status(&mut self) -> EmulatorStatus {
        let mut running = false;
        let mut pid = None;
        let mut exited = false;
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(Some(_)) => exited = true,
                Ok(None) => {
                    running = true;
                    pid = Some(child.id());
                }
                Err(_) => {
                    running = true;
                    pid = Some(child.id());
                }
            }
        }
        if exited {
            self.child = None;
            self.log_path = None;
            self.serial_log_path = None;
        }
        EmulatorStatus {
            running,
            pid,
            log_path: self.log_path.clone(),
            serial_log_path: self.serial_log_path.clone(),
        }
    }

    pub fn start(&mut self, spec: LaunchSpec) -> CoreResult<u32> {
        if let EmulatorStatus {
            running: true,
            pid: Some(pid),
            ..
        } = self.status()
        {
            return Err(CoreError::AlreadyRunning(pid));
        }
        if !spec.program.is_file() {
            return Err(CoreError::QemuNotFound(spec.program));
        }
        if let Some(parent) = spec.log_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| CoreError::io(parent, e))?;
        }
        if let Some(parent) = spec.serial_log_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| CoreError::io(parent, e))?;
        }

        let log = File::create(&spec.log_path).map_err(|e| CoreError::io(&spec.log_path, e))?;
        let log_err = log
            .try_clone()
            .map_err(|e| CoreError::io(&spec.log_path, e))?;

        let mut command = Command::new(&spec.program);
        command
            .args(&spec.args)
            .current_dir(&spec.working_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log_err));

        // The launcher must be able to find its own layout.
        for (key, value) in &spec.env {
            command.env(key, value);
        }

        // DLL resolution matters more than it looks.
        //
        // `emulator.exe` re-executes itself as
        // `qemu/windows-x86_64/qemu-system-x86_64-headless.exe`, and *that*
        // child loads `libandroid-emu-*.dll` and `libglib2_*.dll`. Those live in
        // the package root, not beside QEMU — Windows searches the child's own
        // directory first, finds nothing, and the process dies with
        // STATUS_DLL_NOT_FOUND (0xc0000135) or an access violation (0xc0000005)
        // before it can print anything.
        //
        // So the package root must come first on PATH, and the child inherits
        // it. `path_dirs` is ordered root-first by `AppPaths::emulator_lib_dirs`.
        let mut dirs: Vec<PathBuf> = spec.path_dirs.clone();
        if let Some(program_dir) = spec.program.parent() {
            if !dirs.iter().any(|dir| dir == program_dir) {
                dirs.push(program_dir.to_path_buf());
            }
        }
        if !dirs.is_empty() {
            if let Some(existing) = std::env::var_os("PATH") {
                dirs.extend(std::env::split_paths(&existing));
            }
            if let Ok(joined) = std::env::join_paths(dirs) {
                command.env("PATH", joined);
            }
        }

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW: QEMU must not flash a console window.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }

        let child = command.spawn().map_err(CoreError::Spawn)?;
        let pid = child.id();
        self.child = Some(child);
        self.log_path = Some(spec.log_path);
        self.serial_log_path = Some(spec.serial_log_path);
        Ok(pid)
    }

    pub fn stop(&mut self) -> CoreResult<()> {
        let Some(mut child) = self.child.take() else {
            return Err(CoreError::NotRunning);
        };
        let already_exited = match child.try_wait() {
            Ok(Some(_)) => true,
            Ok(None) => false,
            Err(_) => false,
        };
        self.log_path = None;
        self.serial_log_path = None;
        if already_exited {
            return Err(CoreError::NotRunning);
        }

        terminate_tree(&mut child);
        Ok(())
    }
}

impl Drop for EmulatorProcess {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            terminate_tree(&mut child);
        }
    }
}

fn terminate_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let pid = child.id().to_string();
        let _ = Command::new("taskkill")
            .args(["/PID", pid.as_str(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = child.wait();
    }
    #[cfg(not(windows))]
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Resolution;

    /// `build_crosvm_launch_spec` reads image paths from process environment;
    /// tests that point those variables at temp fixtures must not overlap.
    static CROSVM_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn fixture() -> (tempfile::TempDir, AppPaths, AppConfig) {
        let temp = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::from_root(temp.path().join("data"));
        paths.ensure_layout().expect("layout");
        std::fs::write(paths.images_dir().join("system.img"), b"system").expect("system image");
        (temp, paths, AppConfig::default())
    }

    /// Capabilities of a build that has virglrenderer (the ANGLE/Vulkan path).
    fn gl_caps() -> DisplayCaps {
        DisplayCaps {
            virtio_vga_gl: true,
            virtio_gpu: true,
            virtio_vga: true,
        }
    }

    /// Build a spec without probing a real binary.
    fn gl_spec(
        config: &AppConfig,
        paths: &AppPaths,
        program: &str,
        stamp: &str,
    ) -> CoreResult<LaunchSpec> {
        build_launch_spec_with_caps(config, paths, Path::new(program), stamp, gl_caps())
    }

    #[test]
    fn angle_whpx_argv_contains_expected_flags() {
        let (_temp, paths, mut config) = fixture();
        config.ram_mb = 2048;
        config.cpu_cores = 6;
        config.adb_port = 5580;
        let spec = gl_spec(&config, &paths, "qemu-system-x86_64.exe", "t1").expect("spec");

        let joined = spec.args.join(" ");
        assert!(joined.contains("-accel whpx"));
        assert!(joined.contains("-machine q35"));
        assert!(joined.contains("-m 2048M"));
        assert!(joined.contains("-smp 6"));
        assert!(joined.contains("-display sdl,gl=es,show-cursor=off"));
        assert!(joined.contains("-device virtio-vga-gl"));
        assert!(joined.contains("hostfwd=tcp:127.0.0.1:5580-:5555"));
        assert_eq!(spec.log_path, paths.logs_dir().join("qemu-t1.log"));
        assert_eq!(spec.serial_log_path, paths.logs_dir().join("serial-t1.log"));
    }

    #[test]
    fn qemu_window_is_the_default_display() {
        let (_temp, paths, config) = fixture();
        let spec = gl_spec(&config, &paths, "qemu", "t").expect("spec");
        let joined = spec.args.join(" ");
        // QEMU's SDL window is the display; no scrcpy, no `-display none`.
        assert!(joined.contains("-display sdl"));
        assert!(!joined.contains("-display none"));
        // The GPU device stays: the guest still renders through virtio-gpu.
        assert!(joined.contains("virtio-vga-gl"));
    }

    #[test]
    fn adb_disabled_omits_the_host_forward() {
        let (_temp, paths, mut config) = fixture();
        config.adb_enabled = false;
        let spec = gl_spec(&config, &paths, "qemu", "t").expect("spec");
        let joined = spec.args.join(" ");
        // No hostfwd: the adb port must not be exposed when the channel is off.
        assert!(joined.contains("-netdev user,id=net0"));
        assert!(!joined.contains("hostfwd"));
        // The SDL window is unaffected by the adb switch.
        assert!(joined.contains("-display sdl"));
    }

    #[test]
    fn adb_disabled_adds_qmp_and_input_devices() {
        let (_temp, paths, mut config) = fixture();
        config.adb_enabled = false;
        config.adb_port = 5555;
        let spec = gl_spec(&config, &paths, "qemu-system-x86_64.exe", "t").expect("spec");
        let joined = spec.args.join(" ");
        // The monitor lets the key overlay inject without adb.
        assert!(joined.contains("-qmp tcp:127.0.0.1:15555,server,nowait"));
        // The guest must expose virtio keyboard/tablet for QMP input to land.
        assert!(joined.contains("-device virtio-keyboard-pci"));
        assert!(joined.contains("-device virtio-tablet-pci"));
        // No host port is open for adb traffic.
        assert!(!joined.contains("hostfwd"));
        // The port is reported so the caller can connect the input channel.
        assert_eq!(spec.qmp_port, Some(5555 + 10_000));
    }

    #[test]
    fn adb_enabled_omits_qmp() {
        let (_temp, paths, mut config) = fixture();
        config.adb_enabled = true;
        let spec = gl_spec(&config, &paths, "qemu", "t").expect("spec");
        let joined = spec.args.join(" ");
        assert!(!joined.contains("-qmp"));
        assert!(!joined.contains("virtio-keyboard-pci"));
        assert!(!joined.contains("virtio-tablet-pci"));
        assert_eq!(spec.qmp_port, None);
    }

    #[test]
    fn launcher_passes_qmp_through_when_adb_is_off() {
        let (_temp, paths, mut config) = fixture();
        config.adb_enabled = false;
        config.adb_port = 5555;
        let spec = gl_spec(&config, &paths, "emulator.exe", "t").expect("spec");
        let joined = spec.args.join(" ");
        // The Android Emulator launcher forwards QEMU flags after `-qemu`.
        assert!(joined.contains("-qemu -qmp tcp:127.0.0.1:15555,server,nowait"));
        // The ranchu model already ships virtio input; nothing extra needed.
        assert!(!joined.contains("virtio-keyboard-pci"));
        assert_eq!(spec.qmp_port, Some(5555 + 10_000));
    }

    #[test]
    fn launcher_adds_no_qmp_when_adb_is_on() {
        let (_temp, paths, mut config) = fixture();
        config.adb_enabled = true;
        let spec = gl_spec(&config, &paths, "emulator.exe", "t").expect("spec");
        let joined = spec.args.join(" ");
        assert!(!joined.contains("-qemu -qmp"));
        assert_eq!(spec.qmp_port, None);
    }

    #[test]
    fn adb_enabled_adds_the_host_forward() {
        let (_temp, paths, mut config) = fixture();
        config.adb_port = 5566;
        let spec = gl_spec(&config, &paths, "qemu", "t").expect("spec");
        let joined = spec.args.join(" ");
        assert!(joined.contains("hostfwd=tcp:127.0.0.1:5566-:5555"));
    }

    #[test]
    fn slirp_netdev_is_always_present() {
        let (_temp, paths, config) = fixture();
        let spec = gl_spec(&config, &paths, "qemu", "t").expect("spec");
        let joined = spec.args.join(" ");
        // Without slirp QEMU refuses to start, so the adb forward must be there.
        assert!(joined.contains("-netdev user,id=net0"));
        assert!(joined.contains("-device virtio-net-pci,netdev=net0"));
    }

    #[test]
    fn software_headless_renderer_uses_none_display() {
        let (_temp, paths, mut config) = fixture();
        config.renderer = RendererKind::Software;
        config.headless = true;
        let spec = gl_spec(&config, &paths, "qemu", "t").expect("spec");
        let joined = spec.args.join(" ");
        assert!(joined.contains("-display none"));
        assert!(joined.contains("-device virtio-vga "));
        assert!(!joined.contains("virtio-vga-gl"));
    }

    #[test]
    fn missing_system_image_is_reported() {
        let temp = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::from_root(temp.path().join("data"));
        paths.ensure_layout().expect("layout");
        let error =
            build_launch_spec(&AppConfig::default(), &paths, Path::new("qemu"), "t").unwrap_err();
        assert!(matches!(error, CoreError::MissingImage(_)));
    }

    #[test]
    fn extra_args_are_appended_verbatim() {
        let (_temp, paths, mut config) = fixture();
        config.extra_qemu_args = vec!["-device".into(), "virtio-tablet-pci".into()];
        let spec = gl_spec(&config, &paths, "qemu", "t").expect("spec");
        assert_eq!(
            &spec.args[spec.args.len() - 2..],
            ["-device", "virtio-tablet-pci"]
        );
    }

    #[test]
    fn optional_images_and_kernel_are_attached() {
        let (_temp, paths, config) = fixture();
        std::fs::write(paths.images_dir().join("vendor.img"), b"vendor").expect("vendor");
        std::fs::write(paths.images_dir().join("userdata.img"), b"userdata").expect("userdata");
        std::fs::write(paths.images_dir().join("kernel"), b"kernel").expect("kernel");
        std::fs::write(paths.images_dir().join("initrd.img"), b"initrd").expect("initrd");

        let spec = gl_spec(&config, &paths, "qemu", "t").expect("spec");
        let joined = spec.args.join(" ");
        assert!(joined.contains("-kernel"));
        assert!(joined.contains("-initrd"));
        assert!(joined.contains("serial=vendor"));
        assert!(joined.contains("serial=userdata"));
        assert!(joined.contains("androidboot.hardware=easydroid"));
    }

    #[test]
    fn comma_in_path_is_escaped() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("data,with,commas");
        let paths = AppPaths::from_root(root);
        paths.ensure_layout().expect("layout");
        std::fs::write(paths.images_dir().join("system.img"), b"x").expect("image");
        let spec = gl_spec(&AppConfig::default(), &paths, "qemu", "t").expect("spec");
        let drive = spec
            .args
            .iter()
            .find(|a| a.starts_with("file="))
            .expect("drive arg");
        assert!(drive.contains(",,"));
    }

    #[test]
    fn display_command_quotes_spaces() {
        let spec = LaunchSpec {
            program: PathBuf::from("C:\\Program Files\\qemu.exe"),
            args: vec!["-m".into(), "4G".into()],
            working_dir: PathBuf::new(),
            log_path: PathBuf::new(),
            serial_log_path: PathBuf::new(),
            display_device: "virtio-vga".into(),
            gpu_accelerated: false,
            path_dirs: Vec::new(),
            env: Vec::new(),
            adb_serial: "emulator-5554".into(),
            qmp_port: None,
        };
        assert_eq!(
            spec.display_command(),
            "\"C:\\Program Files\\qemu.exe\" -m 4G"
        );
    }

    #[test]
    fn display_caps_downgrade_when_virgl_is_missing() {
        // This is the exact situation that broke startup: the build has no
        // virtio-vga-gl, so asking for the ANGLE path must not emit it.
        let caps = DisplayCaps {
            virtio_vga_gl: false,
            virtio_gpu: true,
            virtio_vga: true,
        };
        let (device, gl) = caps.pick(RendererKind::Angle);
        assert_eq!(device, DisplayDevice::VirtioVga);
        assert!(!gl, "the downgrade must be reported, not hidden");

        let (device, gl) = caps.pick(RendererKind::Vulkan);
        assert_eq!(device, DisplayDevice::VirtioVga);
        assert!(!gl);

        // Software rendering never needed GL in the first place, and it wants a
        // VGA-compatible adapter so an SDL window actually shows something.
        let (device, gl) = caps.pick(RendererKind::Software);
        assert_eq!(device, DisplayDevice::VirtioVga);
        assert!(gl);
    }

    #[test]
    fn display_caps_use_gl_device_when_available() {
        let caps = DisplayCaps {
            virtio_vga_gl: true,
            virtio_gpu: true,
            virtio_vga: true,
        };
        let (device, gl) = caps.pick(RendererKind::Angle);
        assert_eq!(device, DisplayDevice::VirtioVgaGl);
        assert!(gl);
    }

    #[test]
    fn bios_dir_points_at_the_nested_share_qemu() {
        let temp = tempfile::tempdir().expect("tempdir");
        let program = temp.path().join("qemu-system-x86_64.exe");
        std::fs::write(&program, b"stub").expect("program");
        let nested = temp.path().join("share").join("qemu");
        std::fs::create_dir_all(&nested).expect("nested");
        assert_eq!(bios_dir(&program), Some(nested));
    }

    #[test]
    fn emulator_launcher_gets_its_own_option_language() {
        // The launcher rejects `-machine`, `-smp`, `-m` and `-display`, and
        // takes `-accel on|off|auto` instead of `-accel whpx`.
        let (_temp, paths, mut config) = fixture();
        config.accel = AccelKind::Whpx;
        config.ram_mb = 2048;
        let spec =
            build_launch_spec_with_caps(&config, &paths, Path::new("emulator.exe"), "t", gl_caps())
                .expect("spec");
        let joined = spec.args.join(" ");

        assert!(joined.contains("-accel on"), "got: {joined}");
        assert!(!joined.contains("-accel whpx"));
        assert!(!joined.contains("-machine"));
        assert!(!joined.contains("-smp"));
        assert!(!joined.contains("-display"));
        // An AVD is mandatory: the launcher reads the image set from it.
        assert!(joined.contains("-avd EasyDroid"), "got: {joined}");
        assert!(!joined.contains("-drive"));
        // QEMU-only flags must never reach the launcher.
        assert!(!joined.contains("-kernel"));
        assert!(!joined.contains("-system"));
        assert!(!joined.contains("-sysdir"));
    }

    #[test]
    fn emulator_launcher_prepares_its_sdk_layout() {
        let (_temp, paths, config) = fixture();
        let spec =
            build_launch_spec_with_caps(&config, &paths, Path::new("emulator.exe"), "t", gl_caps())
                .expect("spec");
        // The launcher refuses to start without a valid SDK root, and it finds
        // its AVDs through ANDROID_AVD_HOME.
        let keys: Vec<&str> = spec.env.iter().map(|(key, _)| key.as_str()).collect();
        assert!(keys.contains(&"ANDROID_SDK_ROOT"), "got: {keys:?}");
        assert!(keys.contains(&"ANDROID_AVD_HOME"), "got: {keys:?}");
        // The SDK layout and the AVD definition must exist on disk.
        assert!(paths.sdk_root().join("platform-tools").is_dir());
        let avd = paths.avd_home().join("EasyDroid.avd").join("config.ini");
        assert!(avd.is_file(), "AVD config should be written");
        let text = std::fs::read_to_string(&avd).expect("read avd config");
        assert!(text.contains("system-images"));
    }

    #[test]
    fn emulator_launcher_uses_on_off_not_whpx() {
        let (_temp, paths, mut config) = fixture();
        config.accel = AccelKind::Tcg;
        let spec =
            build_launch_spec_with_caps(&config, &paths, Path::new("emulator.exe"), "t", gl_caps())
                .expect("spec");
        let joined = spec.args.join(" ");
        assert!(joined.contains("-accel off"), "got: {joined}");
    }

    #[test]
    fn crosvm_memory_presets_reach_the_launch_args() {
        let _env_guard = CROSVM_ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // build_crosvm_launch_spec looks up images through
        // EASYDROID_CROSVM_IMAGES first; point it at a temp set so the test
        // never depends on a real image directory.
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("data");
        let paths = AppPaths::from_root(&root);
        paths.ensure_layout().expect("layout");
        let images = paths.images_dir();
        for name in [
            "system.img",
            "vendor.img",
            "userdata.img",
            "product.img",
            "system_ext.img",
            "kernel-ranchu",
        ] {
            std::fs::write(images.join(name), b"stub").expect("image stub");
        }
        std::fs::write(root.join("mini-init-ramfs.img"), b"ramfs").expect("ramfs stub");
        let program = temp.path().join("crosvm.exe");
        std::fs::write(&program, b"stub").expect("program stub");

        let previous_images = std::env::var_os("EASYDROID_CROSVM_IMAGES");
        let previous_ramfs = std::env::var_os("EASYDROID_CROSVM_RAMFS");
        std::env::set_var("EASYDROID_CROSVM_IMAGES", &images);
        std::env::set_var("EASYDROID_CROSVM_RAMFS", root.join("mini-init-ramfs.img"));

        // Offered presets pass through untouched; the experimental low
        // values (1024/1536) are accepted too, and anything outside the
        // static crosvm window (1024..16384) is clamped. The host physical
        // memory ceiling is applied by the Tauri commands layer before the
        // spec is built, not here (the spec builder stays host-independent).
        for (requested, expected) in [
            (512, "1024"),
            (1024, "1024"),
            (1536, "1536"),
            (2048, "2048"),
            (3072, "3072"),
            (4096, "4096"),
            (8192, "8192"),
            (16384, "16384"),
            (24576, "16384"),
        ] {
            let mut config = AppConfig::default();
            config.ram_mb = requested;
            let spec = build_crosvm_launch_spec(
                &config,
                &paths,
                &program,
                &format!("lowmem-{requested}"),
            )
            .expect("crosvm spec");
            let at = spec.args.iter().position(|arg| arg == "-m").expect("-m");
            assert_eq!(
                spec.args.get(at + 1).map(String::as_str),
                Some(expected),
                "requested {requested} MiB, args: {:?}",
                spec.args
            );
        }

        match previous_images {
            Some(value) => std::env::set_var("EASYDROID_CROSVM_IMAGES", value),
            None => std::env::remove_var("EASYDROID_CROSVM_IMAGES"),
        }
        match previous_ramfs {
            Some(value) => std::env::set_var("EASYDROID_CROSVM_RAMFS", value),
            None => std::env::remove_var("EASYDROID_CROSVM_RAMFS"),
        }
    }

    #[test]
    fn crosvm_init_mem_switch_adds_only_the_balloon_headroom() {
        let _env_guard = CROSVM_ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("data");
        let paths = AppPaths::from_root(&root);
        paths.ensure_layout().expect("layout");
        let images = paths.images_dir();
        for name in [
            "system.img",
            "vendor.img",
            "userdata.img",
            "product.img",
            "system_ext.img",
            "kernel-ranchu",
        ] {
            std::fs::write(images.join(name), b"stub").expect("image stub");
        }
        std::fs::write(root.join("mini-init-ramfs.img"), b"ramfs").expect("ramfs stub");
        let program = temp.path().join("crosvm.exe");
        std::fs::write(&program, b"stub").expect("program stub");

        let previous_images = std::env::var_os("EASYDROID_CROSVM_IMAGES");
        let previous_ramfs = std::env::var_os("EASYDROID_CROSVM_RAMFS");
        let previous_init = std::env::var_os(CROSVM_INIT_MEM_ENV);
        std::env::set_var("EASYDROID_CROSVM_IMAGES", &images);
        std::env::set_var("EASYDROID_CROSVM_RAMFS", root.join("mini-init-ramfs.img"));

        // `-m` must stay the ceiling in every case; --init-mem is added only
        // for a numeric value inside (1024..ceiling), i.e. when the balloon
        // actually has pages to pre-inflate.
        for (ram_mb, raw, expected) in [
            (3072, "2048", Some("2048")),
            (3072, "1536", Some("1536")),
            (3072, "512", Some("1024")),
            (3072, "3072", None),
            (3072, "4096", None),
            (3072, "abc", None),
            (2048, "2048", None),
            (2048, "1024", Some("1024")),
        ] {
            std::env::set_var(CROSVM_INIT_MEM_ENV, raw);
            let mut config = AppConfig::default();
            config.ram_mb = ram_mb;
            let spec = build_crosvm_launch_spec(
                &config,
                &paths,
                &program,
                &format!("initmem-{ram_mb}-{raw}"),
            )
            .expect("crosvm spec");
            let at = spec.args.iter().position(|arg| arg == "-m").expect("-m");
            let want_m = ram_mb.to_string();
            assert_eq!(
                spec.args.get(at + 1).map(String::as_str),
                Some(want_m.as_str()),
                "ram_mb={ram_mb} env={raw}, args: {:?}",
                spec.args
            );
            let got = spec
                .args
                .iter()
                .position(|arg| arg == "--init-mem")
                .map(|i| spec.args.get(i + 1).map(String::as_str));
            assert_eq!(
                got,
                expected.map(Some),
                "ram_mb={ram_mb} env={raw}, args: {:?}",
                spec.args
            );
        }

        // Unset keeps the normal `-m`-only launch.
        std::env::remove_var(CROSVM_INIT_MEM_ENV);
        let mut config = AppConfig::default();
        config.ram_mb = 3072;
        let spec = build_crosvm_launch_spec(&config, &paths, &program, "initmem-unset")
            .expect("crosvm spec");
        assert!(!spec.args.iter().any(|arg| arg == "--init-mem"));

        match previous_images {
            Some(value) => std::env::set_var("EASYDROID_CROSVM_IMAGES", value),
            None => std::env::remove_var("EASYDROID_CROSVM_IMAGES"),
        }
        match previous_ramfs {
            Some(value) => std::env::set_var("EASYDROID_CROSVM_RAMFS", value),
            None => std::env::remove_var("EASYDROID_CROSVM_RAMFS"),
        }
        match previous_init {
            Some(value) => std::env::set_var(CROSVM_INIT_MEM_ENV, value),
            None => std::env::remove_var(CROSVM_INIT_MEM_ENV),
        }
    }

    #[test]
    fn crosvm_display_wiring_uses_clamped_mode_and_configured_dpi() {
        let _env_guard = CROSVM_ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("data");
        let paths = AppPaths::from_root(&root);
        paths.ensure_layout().expect("layout");
        let images = paths.images_dir();
        for name in [
            "system.img",
            "vendor.img",
            "userdata.img",
            "product.img",
            "system_ext.img",
            "kernel-ranchu",
        ] {
            std::fs::write(images.join(name), b"stub").expect("image stub");
        }
        std::fs::write(root.join("mini-init-ramfs.img"), b"ramfs").expect("ramfs stub");
        let program = temp.path().join("crosvm.exe");
        std::fs::write(&program, b"stub").expect("program stub");

        // Keep the display wiring deterministic: fake a hardware Vulkan ICD
        // and clear the environment switches that force the software path.
        let fake_icd = temp.path().join("fake-vulkan-icd.json");
        std::fs::write(&fake_icd, b"{}").expect("fake icd");
        let env_names = [
            "EASYDROID_CROSVM_IMAGES",
            "EASYDROID_CROSVM_RAMFS",
            "VK_ICD_FILENAMES",
            "VK_DRIVER_FILES",
            "ANGLE_DEFAULT_PLATFORM",
            "EASYDROID_CROSVM_SOFTWARE_RENDER",
            "EASYDROID_CROSVM_ENABLE_VULKAN",
        ];
        let saved: Vec<(&str, Option<std::ffi::OsString>)> = env_names
            .iter()
            .map(|name| (*name, std::env::var_os(name)))
            .collect();
        let restore = |saved: &[(&str, Option<std::ffi::OsString>)]| {
            for (name, value) in saved {
                match value {
                    Some(value) => std::env::set_var(name, value),
                    None => std::env::remove_var(name),
                }
            }
        };
        std::env::set_var("EASYDROID_CROSVM_IMAGES", &images);
        std::env::set_var("EASYDROID_CROSVM_RAMFS", root.join("mini-init-ramfs.img"));
        std::env::set_var("VK_ICD_FILENAMES", &fake_icd);
        for name in [
            "VK_DRIVER_FILES",
            "ANGLE_DEFAULT_PLATFORM",
            "EASYDROID_CROSVM_SOFTWARE_RENDER",
            "EASYDROID_CROSVM_ENABLE_VULKAN",
        ] {
            std::env::remove_var(name);
        }

        let run = |config: &AppConfig, instance: &str| {
            let spec = build_crosvm_launch_spec(config, &paths, &program, instance)
                .expect("crosvm spec");
            spec.args.join(" ")
        };
        // Below the 320x320 minimum the same clamped mode feeds all three
        // consumers; the configured dpi (not 160) is written into easydisplay
        // and exposed to the guest density hook as easydisplaydpi.
        let mut config = AppConfig::default();
        config.resolution = Resolution {
            width: 100,
            height: 100,
            dpi: 200,
        };
        let joined = run(&config, "display-wiring-angle");
        assert!(joined.contains("mode=windowed[320,320]"), "got: {joined}");
        assert!(joined.contains("multi-touch[path=dummy,width=320,height=320]"));
        assert!(joined.contains("androidboot.easydisplay=0,320,320,200,200"));
        assert!(joined.contains("androidboot.easydisplaydpi=200"));
        // Default renderer (Angle) keeps the guest on GLES even with an ICD.
        assert!(joined.contains("vulkan=false,displays="), "got: {joined}");
        assert!(!joined.contains("wsi=vk"));

        // RendererKind::Vulkan is the explicit opt-in for guest Vulkan + wsi=vk.
        config.renderer = RendererKind::Vulkan;
        let joined = run(&config, "display-wiring-vulkan");
        assert!(joined.contains("vulkan=true,wsi=vk,displays="), "got: {joined}");
        assert!(joined.contains("mode=windowed[320,320]"));
        assert!(joined.contains("multi-touch[path=dummy,width=320,height=320]"));
        assert!(joined.contains("androidboot.easydisplay=0,320,320,200,200"));
        assert!(joined.contains("androidboot.easydisplaydpi=200"));

        // Above the maximum the same clamp applies to all three consumers.
        config.renderer = RendererKind::Angle;
        config.resolution = Resolution {
            width: 5000,
            height: 3000,
            dpi: 999,
        };
        let joined = run(&config, "display-wiring-clamped-high");
        assert!(joined.contains("mode=windowed[3840,2160]"), "got: {joined}");
        assert!(joined.contains("multi-touch[path=dummy,width=3840,height=2160]"));
        assert!(joined.contains("androidboot.easydisplay=0,3840,2160,640,640"));
        assert!(joined.contains("androidboot.easydisplaydpi=640"));

        restore(&saved);
    }

    #[test]
    fn stop_without_a_process_is_an_error() {
        let mut process = EmulatorProcess::new();
        assert!(!process.status().running);
        assert!(matches!(process.stop(), Err(CoreError::NotRunning)));
    }

    #[test]
    fn resolution_validation_is_wired_in() {
        let (_temp, paths, mut config) = fixture();
        config.resolution = Resolution {
            width: 1,
            height: 1,
            dpi: 160,
        };
        assert!(gl_spec(&config, &paths, "qemu", "t").is_err());
    }
}
