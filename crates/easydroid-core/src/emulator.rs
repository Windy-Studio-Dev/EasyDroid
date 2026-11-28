// SPDX-License-Identifier: MIT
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

use crate::config::{AccelKind, AppConfig, RendererKind};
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
    config.validate()?;

    let images = config.resolved_images_dir(paths);
    let system_image = images.join("system.img");
    if !system_image.is_file() {
        return Err(CoreError::MissingImage(system_image));
    }

    let stamp = sanitize_stamp(stamp);
    let serial_log_path = paths.logs_dir().join(format!("serial-{stamp}.log"));
    let log_path = paths.logs_dir().join(format!("qemu-{stamp}.log"));

    let mut args: Vec<String> = Vec::with_capacity(48);
    push_pair(&mut args, "-name", "EasyDroid");
    push_pair(&mut args, "-accel", accel_arg(config.accel));
    push_pair(&mut args, "-machine", "q35");
    push_pair(&mut args, "-cpu", "max");
    push_pair(&mut args, "-smp", &config.cpu_cores.to_string());
    push_pair(&mut args, "-m", &format!("{}M", config.ram_mb));

    if config.headless {
        push_pair(&mut args, "-display", "none");
    } else if config.renderer == RendererKind::Software {
        push_pair(&mut args, "-display", "sdl,show-cursor=off");
    } else {
        push_pair(&mut args, "-display", "sdl,gl=es,show-cursor=off");
    }

    // Select the ANGLE backend inside the guest-visible GL implementation.
    // D3D11 is ANGLE's default; Vulkan must be requested explicitly.
    if config.renderer == RendererKind::Vulkan {
        args.push("-set".to_string());
        args.push("egl.angle_backend=vulkan".to_string());
    }

    match config.renderer {
        RendererKind::Angle | RendererKind::Vulkan => {
            push_pair(&mut args, "-device", "virtio-vga-gl")
        }
        RendererKind::Software => push_pair(&mut args, "-device", "virtio-vga"),
    }

    // Android consoles are noisy and useful; keep them out of the main log.
    push_pair(
        &mut args,
        "-serial",
        &format!("file:{}", serial_log_path.to_string_lossy()),
    );
    push_pair(&mut args, "-monitor", "none");
    args.push("-no-user-config".to_string());

    let kernel = images.join("kernel");
    let initrd = images.join("initrd.img");
    if kernel.is_file() {
        let mut cmdline = BOOT_CMDLINE.to_string();
        if let Some(layer) = config.translation_layer.directory_name() {
            cmdline.push_str(&format!(" easydroid.translation={layer}"));
        }
        push_pair(&mut args, "-kernel", &kernel.to_string_lossy());
        if initrd.is_file() {
            push_pair(&mut args, "-initrd", &initrd.to_string_lossy());
        }
        push_pair(&mut args, "-append", &cmdline);
    }

    drive(&mut args, "system", &system_image, true);
    let vendor = images.join("vendor.img");
    if vendor.is_file() {
        drive(&mut args, "vendor", &vendor, true);
    }
    let userdata = images.join("userdata.img");
    if userdata.is_file() {
        drive(&mut args, "userdata", &userdata, false);
    }

    push_pair(
        &mut args,
        "-netdev",
        &format!(
            "user,id=net0,hostfwd=tcp:127.0.0.1:{}-:5555",
            config.adb_port
        ),
    );
    push_pair(&mut args, "-device", "virtio-net-pci,netdev=net0");

    // The translation layer itself is injected into the guest image, never
    // linked into QEMU. The boot command line above records the selection for
    // support.

    for extra in config.extra_args() {
        args.push(extra.to_string());
    }

    Ok(LaunchSpec {
        program: program.to_path_buf(),
        args,
        working_dir: paths.root().to_path_buf(),
        log_path,
        serial_log_path,
    })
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

    fn fixture() -> (tempfile::TempDir, AppPaths, AppConfig) {
        let temp = tempfile::tempdir().expect("tempdir");
        let paths = AppPaths::from_root(temp.path().join("data"));
        paths.ensure_layout().expect("layout");
        std::fs::write(paths.images_dir().join("system.img"), b"system").expect("system image");
        (temp, paths, AppConfig::default())
    }

    #[test]
    fn angle_whpx_argv_contains_expected_flags() {
        let (_temp, paths, mut config) = fixture();
        config.ram_mb = 2048;
        config.cpu_cores = 6;
        config.adb_port = 5580;
        let spec = build_launch_spec(&config, &paths, Path::new("qemu-system-x86_64.exe"), "t1")
            .expect("spec");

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
    fn software_headless_renderer_uses_none_display() {
        let (_temp, paths, mut config) = fixture();
        config.renderer = RendererKind::Software;
        config.headless = true;
        let spec = build_launch_spec(&config, &paths, Path::new("qemu"), "t").expect("spec");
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
        let spec = build_launch_spec(&config, &paths, Path::new("qemu"), "t").expect("spec");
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

        let spec = build_launch_spec(&config, &paths, Path::new("qemu"), "t").expect("spec");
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
        let spec =
            build_launch_spec(&AppConfig::default(), &paths, Path::new("qemu"), "t").expect("spec");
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
        };
        assert_eq!(
            spec.display_command(),
            "\"C:\\Program Files\\qemu.exe\" -m 4G"
        );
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
        assert!(build_launch_spec(&config, &paths, Path::new("qemu"), "t").is_err());
    }
}
