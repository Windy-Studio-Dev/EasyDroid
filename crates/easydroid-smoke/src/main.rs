// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! easydroid-smoke — automated smoke test for the EasyDroid crosvm backend.
//!
//! One run is the release gate:
//!   1. builds the launch spec with the same `build_crosvm_launch_spec` the app
//!      uses and starts crosvm through `EmulatorProcess`;
//!   2. waits for the guest boot markers in the serial log
//!      (`EASYDROID hidden_api_policy=`, `launcher drawn`, `focus=`, `adbprop=`,
//!      `dnsok=`) and for `sys.boot_completed=1` over adb;
//!   3. runs the UI / input smoke checks over adb: launcher focus, package
//!      manager, Settings open → Back to launcher, HOME, screen awake;
//!   4. scans for crashes: `logcat -b crash`, `/data/tombstones`, guest dmesg
//!      (Kernel panic / Oops / soft lockup / RCU stall), host crosvm stderr
//!      ("device lost"), and whether the crosvm process is still alive;
//!   5. optionally soaks for N seconds (`--soak N`), resampling those counters
//!      every 10 s — the kernel / overall stability gate;
//!   6. writes a JSON report and exits non-zero when any check failed.
//!
//! Usage (from the repo root):
//!   cargo run --release -p easydroid-smoke -- --timeout 420 --soak 60
//!   scripts\smoke-test.ps1 -SoakSec 60
//!   easydroid-smoke --dry-run     (print the launch command, do not boot)

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use easydroid_core::{
    build_crosvm_launch_spec, crosvm_binary, crosvm_images_dir, crosvm_userdata_action,
    host_physical_memory_mb, AppConfig, AppPaths, EmulatorProcess, UserdataAction,
};

#[derive(Debug)]
struct Options {
    timeout_s: u64,
    soak_s: u64,
    apk: Option<PathBuf>,
    apk_package: Option<String>,
    report: Option<PathBuf>,
    crosvm: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    dry_run: bool,
    force: bool,
    keep: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            timeout_s: 420,
            soak_s: 0,
            apk: None,
            apk_package: None,
            report: None,
            crosvm: None,
            data_dir: None,
            dry_run: false,
            force: false,
            keep: false,
        }
    }
}

fn print_help() {
    println!(
        "easydroid-smoke — smoke test for the EasyDroid crosvm backend\n\n\
         USAGE: easydroid-smoke [OPTIONS]\n\n\
         OPTIONS:\n  \
           --timeout <sec>   boot timeout (default 420)\n  \
           --soak <sec>      after boot, keep sampling for this many seconds (default 0)\n  \
           --apk <path>      also `adb install` this APK and try to start its package\n  \
           --package <name>  package to launch after --apk when it was already installed\n  \
           --report <path>   JSON report path (default <data>/reports/smoke-<stamp>.json)\n  \
           --crosvm <exe>    override the crosvm binary (default: crosvm_binary())\n  \
           --data-dir <dir>  data root (default: AppPaths::discover())\n  \
           --dry-run         print the launch spec and exit (no boot)\n  \
           --force           ignore an already-running crosvm process\n  \
           --keep            leave crosvm running after the test\n  \
           --help            this text"
    );
}

fn take_value(args: &[String], i: &mut usize, name: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("{name} needs a value"))
}

fn parse_options() -> Result<Options, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = Options::default();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--timeout" => {
                opts.timeout_s = take_value(&args, &mut i, "--timeout")?
                    .parse()
                    .map_err(|_| "bad --timeout".to_string())?
            }
            "--soak" => {
                opts.soak_s = take_value(&args, &mut i, "--soak")?
                    .parse()
                    .map_err(|_| "bad --soak".to_string())?
            }
            "--apk" => opts.apk = Some(PathBuf::from(take_value(&args, &mut i, "--apk")?)),
            "--package" | "--apk-package" => {
                opts.apk_package = Some(take_value(&args, &mut i, "--package")?)
            }
            "--report" => opts.report = Some(PathBuf::from(take_value(&args, &mut i, "--report")?)),
            "--crosvm" => opts.crosvm = Some(PathBuf::from(take_value(&args, &mut i, "--crosvm")?)),
            "--data-dir" => opts.data_dir = Some(PathBuf::from(take_value(&args, &mut i, "--data-dir")?)),
            "--dry-run" => opts.dry_run = true,
            "--force" => opts.force = true,
            "--keep" => opts.keep = true,
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument {other} (try --help)")),
        }
        i += 1;
    }
    Ok(opts)
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn read_tail(path: &Path, max_bytes: u64) -> String {
    let Ok(mut f) = File::open(path) else {
        return String::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(max_bytes);
    if start > 0 {
        let _ = f.seek(SeekFrom::Start(start));
    }
    let mut buf = Vec::with_capacity(64 * 1024);
    let _ = f.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

/// Run a command with a timeout, capturing stdout+stderr to a temp file (pipes
/// could fill up on big `dumpsys` output before the process is waited for).
fn run_capture(program: &Path, args: &[&str], timeout: Duration) -> (Option<i32>, String) {
    let out_path = std::env::temp_dir().join(format!(
        "easydroid-smoke-{}-{}.out",
        std::process::id(),
        now_ms()
    ));
    let Ok(out_file) = File::create(&out_path) else {
        return (None, "could not create temp file".into());
    };
    let Ok(err_file) = out_file.try_clone() else {
        return (None, "could not clone temp file".into());
    };
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::from(out_file))
        .stderr(Stdio::from(err_file));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (None, format!("spawn {program:?}: {e}")),
    };
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(40)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Err(e) => {
                let _ = child.kill();
                return (None, format!("wait failed: {e}"));
            }
        }
    };
    let text = fs::read_to_string(&out_path).unwrap_or_default();
    let _ = fs::remove_file(&out_path);
    match status {
        Some(s) => (s.code(), text),
        None => (None, format!("timed out after {timeout:?}\n{text}")),
    }
}

fn adb_shell(adb: &Path, serial: &str, args: &[&str], timeout: Duration) -> (Option<i32>, String) {
    let mut full: Vec<&str> = vec!["-s", serial, "shell"];
    full.extend_from_slice(args);
    run_capture(adb, &full, timeout)
}

fn adb_root(adb: &Path, serial: &str, args: &[&str], timeout: Duration) -> (Option<i32>, String) {
    let mut full: Vec<&str> = vec!["-s", serial, "shell", "su", "0"];
    full.extend_from_slice(args);
    run_capture(adb, &full, timeout)
}

fn current_focus(adb: &Path, serial: &str) -> String {
    let (_, out) = adb_shell(adb, serial, &["dumpsys", "window"], Duration::from_secs(20));
    out.lines()
        .find(|line| line.contains("mCurrentFocus"))
        .map(|line| line.trim().to_string())
        .unwrap_or_default()
}

fn wait_focus(adb: &Path, serial: &str, needle: &str, tries: u32) -> String {
    let mut focus = String::new();
    for _ in 0..tries {
        focus = current_focus(adb, serial);
        if focus.contains(needle) {
            break;
        }
        std::thread::sleep(Duration::from_millis(700));
    }
    focus
}
fn process_count(image: &str) -> usize {
    match Command::new("tasklist")
        .args(["/NH", "/FI", &format!("IMAGENAME eq {image}")])
        .output()
    {
        Ok(out) => String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|line| line.to_ascii_lowercase().contains(&image.to_ascii_lowercase()))
            .count(),
        Err(_) => 0,
    }
}

#[derive(Clone)]
struct Counts {
    crash: usize,
    tombstones: usize,
    kernel: usize,
}

fn scan_counts(adb: &Path, serial: &str) -> Counts {
    let (_, crash_out) = adb_shell(adb, serial, &["logcat", "-b", "crash", "-d"], Duration::from_secs(25));
    let crash = crash_out.matches("FATAL EXCEPTION").count() + crash_out.matches("Fatal signal").count();

    let (_, tomb) = adb_root(adb, serial, &["ls", "/data/tombstones"], Duration::from_secs(20));
    let tombstones = tomb.lines().filter(|l| l.contains("tombstone_")).count();

    let (_, dmesg) = adb_root(adb, serial, &["dmesg"], Duration::from_secs(20));
    let lower = dmesg.to_ascii_lowercase();
    let kernel = [
        "kernel panic",
        "internal error: oops",
        "kernel bug",
        "soft lockup",
        "rcu_sched self-detected",
        "watchdog: bug",
    ]
    .iter()
    .map(|pattern| lower.matches(pattern).count())
    .sum();
    Counts { crash, tombstones, kernel }
}

struct Check {
    name: &'static str,
    pass: bool,
    detail: String,
}

fn check(name: &'static str, pass: bool, detail: impl Into<String>) -> Check {
    Check {
        name,
        pass,
        detail: detail.into(),
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_string()
    } else {
        let mut cut = max;
        while cut > 0 && !s.is_char_boundary(cut) {
            cut -= 1;
        }
        format!("{}…", &s[..cut])
    }
}

fn main() {
    let opts = match parse_options() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    };
    std::process::exit(run(opts));
}

fn run(opts: Options) -> i32 {
    let paths = match &opts.data_dir {
        Some(dir) => AppPaths::from_root(dir.clone()),
        None => match AppPaths::discover() {
            Ok(p) => p,
            Err(e) => {
                eprintln!("cannot locate the data directory: {e}");
                return 2;
            }
        },
    };
    let config_path = paths.config_file();
    let mut config: AppConfig = match fs::read_to_string(&config_path) {
        Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
            eprintln!("warning: {} does not parse ({error}); using defaults", config_path.display());
            AppConfig::default()
        }),
        Err(_) => {
            eprintln!("warning: no config at {}; using defaults", config_path.display());
            AppConfig::default()
        }
    };
    // Same RAM clamp the app applies before building the crosvm argv.
    config.ram_mb = config.crosvm_memory_mb_for_host(host_physical_memory_mb());

    let program = match opts.crosvm.clone().or_else(crosvm_binary) {
        Some(p) => p,
        None => {
            eprintln!("no crosvm binary found (set --crosvm)");
            return 2;
        }
    };
    let images = match crosvm_images_dir(&config, &paths) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("cannot resolve the images directory: {e}");
            return 2;
        }
    };

    println!("== easydroid smoke ==");
    println!("data root : {}", paths.root().display());
    println!("config    : {}", config_path.display());
    println!("crosvm    : {}", program.display());
    println!("images    : {}", images.display());
    println!(
        "config    : ram {} MiB, cores {}, {}x{}, adb port {}",
        config.ram_mb, config.cpu_cores, config.resolution.width, config.resolution.height, config.adb_port
    );
    match crosvm_userdata_action(&config, &images, paths.free_space_mb()) {
        Ok(UserdataAction::Grow { from_mb, to_mb, .. }) => println!(
            "note      : userdata would grow {from_mb} -> {to_mb} MiB on a real start (smoke does not grow it)"
        ),
        Ok(UserdataAction::Keep { filesystem_mb, requested_mb, shrink_ignored }) => println!(
            "userdata  : fs {filesystem_mb} MiB, requested {requested_mb} MiB, shrinkIgnored={shrink_ignored}"
        ),
        Err(e) => println!("userdata  : check failed: {e}"),
    }

    if !opts.force {
        let running = process_count("crosvm.exe");
        if running > 0 {
            eprintln!("{running} crosvm.exe process(es) already running — close EasyDroid first (or pass --force)");
            return 2;
        }
    }

    let instance = format!("smoke-{}", now_ms());
    let spec = match build_crosvm_launch_spec(&config, &paths, &program, &instance) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("build_crosvm_launch_spec failed: {e}");
            return 2;
        }
    };
    println!("launch    : {}", truncate(&spec.display_command(), 400));
    if opts.dry_run {
        println!("(dry run — not starting)");
        return 0;
    }

    let serial_log = spec.serial_log_path.clone();
    let host_log = spec.log_path.clone();
    let run_dir = host_log.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let stderr_log = run_dir.join("crosvm-logs").join("main_stderr.log");
    let serial = format!("127.0.0.1:{}", config.adb_port);
    let adb = match easydroid_core::resolve_adb() {
        Some(a) => a,
        None => {
            eprintln!("adb was not found (install platform-tools or set EASYDROID_ADB)");
            return 2;
        }
    };

    let mut proc = EmulatorProcess::new();
    let started_at_ms = now_ms();
    let started = Instant::now();
    let pid = match proc.start(spec) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("crosvm start failed: {e}");
            return 1;
        }
    };
    println!("started   : pid {pid}");

    // ---- boot wait ---------------------------------------------------------
    let mut booted = false;
    let mut exited_early = false;
    let mut last_progress = Instant::now();
    let mut last_adb = Instant::now() - Duration::from_secs(30);
    while started.elapsed() < Duration::from_secs(opts.timeout_s) {
        if !proc.status().running {
            exited_early = true;
            break;
        }
        let text = read_tail(&serial_log, 400_000);
        if text.contains("EASYDROID dnsok=") {
            booted = true;
            break;
        }
        if last_progress.elapsed() >= Duration::from_secs(15) {
            last_progress = Instant::now();
            let phase = if text.contains("EASYDROID focus=") {
                "focus"
            } else if text.contains("EASYDROID launcher drawn") {
                "launcher drawn"
            } else if text.contains("EASYDROID hidden_api_policy=") {
                "system services"
            } else if text.contains("init: ") || text.contains("logd") {
                "kernel/userspace"
            } else {
                "booting"
            };
            println!("  [{:>4}s] {phase}", started.elapsed().as_secs());
        }
        if last_adb.elapsed() >= Duration::from_secs(5) {
            last_adb = Instant::now();
            let _ = run_capture(&adb, &["connect", &serial], Duration::from_secs(15));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let boot_secs = started.elapsed().as_secs_f64();
    let mut checks: Vec<Check> = Vec::new();
    checks.push(check(
        "boot_markers",
        booted,
        match (booted, exited_early) {
            (true, _) => format!("EASYDROID dnsok= reached in {boot_secs:.0}s"),
            (false, true) => format!("crosvm exited before boot (t={boot_secs:.0}s)"),
            _ => format!("timeout after {}s without EASYDROID dnsok=", opts.timeout_s),
        },
    ));
    if !booted {
        return finish(opts, &paths, &mut proc, checks, started_at_ms, boot_secs, None);
    }
    println!("booted    : in {boot_secs:.0}s");

    // ---- adb readiness (wait for sys.boot_completed=1) ---------------------
    let mut boot_prop = String::new();
    for _ in 0..30 {
        let (_, v) = adb_shell(&adb, &serial, &["getprop", "sys.boot_completed"], Duration::from_secs(10));
        boot_prop = v.trim().to_string();
        if boot_prop == "1" {
            break;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    checks.push(check("boot_completed", boot_prop == "1", format!("sys.boot_completed={boot_prop:?}")));

    let (_, devices) = run_capture(&adb, &["devices"], Duration::from_secs(15));
    let listed = devices.lines().any(|l| l.contains(&serial) && l.contains("device"));
    checks.push(check("adb_devices", listed, format!("adb devices lists {serial}")));

    // Baseline right after boot: old tombstones from earlier runs live in
    // /data/tombstones and must not count as this run's failures.
    let baseline = scan_counts(&adb, &serial);

    let (_, bridge) = adb_shell(&adb, &serial, &["getprop", "ro.dalvik.vm.native.bridge"], Duration::from_secs(10));
    let bridge_name = bridge.trim().to_string();
    let probe_path = if bridge_name.contains("houdini") {
        "/system/lib64/libhoudini.so"
    } else {
        "/system/lib64/libndk_translation_exec_region.so"
    };
    let (_, bridge_lib) = adb_shell(&adb, &serial, &["ls", probe_path], Duration::from_secs(10));
    let probe_name = probe_path.rsplit('/').next().unwrap_or("");
    let bridge_ready = (bridge_name.contains("libndk") || bridge_name.contains("houdini"))
        && bridge_lib.contains(probe_name);
    checks.push(check(
        "native_bridge_ready",
        bridge_ready,
        format!("ro.dalvik.vm.native.bridge={:?} {probe_name}_present={}", bridge_name, bridge_lib.contains(probe_name)),
    ));

    // ---- UI / input smoke checks ------------------------------------------
    let focus = wait_focus(&adb, &serial, "lawnchair", 12);
    checks.push(check("launcher_focus", focus.contains("lawnchair"), truncate(&focus, 140)));

    let (_, packages) = adb_shell(&adb, &serial, &["pm", "list", "packages"], Duration::from_secs(20));
    let pkg_count = packages.lines().filter(|l| l.starts_with("package:")).count();
    checks.push(check("package_manager", pkg_count >= 20, format!("{pkg_count} packages")));

    let (_, power) = adb_shell(&adb, &serial, &["dumpsys", "power"], Duration::from_secs(20));
    checks.push(check("screen_awake", power.contains("mWakefulness=Awake"), "mWakefulness=Awake"));
    // Audio: the vendor policy was switched to a 48000 Hz primary output
    // (docs/audio-REPORT-20261227.md) so 48k system/notification tracks are
    // not resampled by a 44.1k output. Record what AudioFlinger actually uses.
    let (_, flinger) = adb_shell(&adb, &serial, &["dumpsys", "media.audio_flinger"], Duration::from_secs(25));
    let has_48k = flinger.contains("Sample rate: 48000 Hz");
    checks.push(check(
        "audio_output_48000",
        has_48k,
        format!("AudioOut sample rate 48000={has_48k}"),
    ));

    let (_, started_settings) = adb_shell(
        &adb,
        &serial,
        &["am", "start", "-W", "-a", "android.settings.SETTINGS"],
        Duration::from_secs(20),
    );
    std::thread::sleep(Duration::from_secs(2));
    let settings_focus = wait_focus(&adb, &serial, "com.android.settings", 10);
    // The focus we just saw may still be the Settings splash screen; BACK then
    // dismisses the splash and the real activity opens afterwards. Retry BACK.
    let mut back_focus = String::new();
    for _ in 0..3 {
        adb_shell(&adb, &serial, &["input", "keyevent", "KEYCODE_BACK"], Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(800));
        back_focus = wait_focus(&adb, &serial, "lawnchair", 6);
        if back_focus.contains("lawnchair") {
            break;
        }
    }
    let settings_ok = started_settings.contains("Status: ok")
        && settings_focus.contains("com.android.settings")
        && back_focus.contains("lawnchair");
    checks.push(check(
        "settings_roundtrip",
        settings_ok,
        format!("open={} back={}", settings_focus.contains("com.android.settings"), back_focus.contains("lawnchair")),
    ));

    adb_shell(&adb, &serial, &["input", "keyevent", "KEYCODE_HOME"], Duration::from_secs(15));
    std::thread::sleep(Duration::from_millis(1000));
    let home_focus = wait_focus(&adb, &serial, "lawnchair", 8);
    checks.push(check("home_key", home_focus.contains("lawnchair"), truncate(&home_focus, 140)));

    // ---- crash / kernel signals -------------------------------------------
    let counts = scan_counts(&adb, &serial);
    checks.push(check("crash_buffer_clean", counts.crash == 0, format!("{} crash-buffer hits", counts.crash)));
    checks.push(check(
        "tombstones_no_new",
        counts.tombstones <= baseline.tombstones,
        format!("{} tombstones (baseline {})", counts.tombstones, baseline.tombstones),
    ));
    checks.push(check("kernel_dmesg_clean", counts.kernel == 0, format!("{} kernel hits", counts.kernel)));

    let alive = proc.status().running;
    checks.push(check("crosvm_alive", alive, format!("crosvm pid {pid} running={alive}")));

    let host_err = read_tail(&stderr_log, 1_500_000).to_ascii_lowercase();
    let device_lost = host_err.matches("device lost").count();
    checks.push(check("host_device_lost", device_lost == 0, format!("{device_lost} 'device lost' in crosvm stderr")));

    // ---- optional APK ------------------------------------------------------
    if let Some(apk) = &opts.apk {
        // GMS-less image: AOSP defaults PACKAGE_VERIFIER_INCLUDE_ADB to 1, so an
        // adb install asks for a package verifier that is not installed and
        // fails with INSTALL_FAILED_VERIFICATION_FAILURE. Skip verification for
        // adb installs (same setting the guest early-boot script writes).
        let _ = adb_shell(
            &adb,
            &serial,
            &["settings", "put", "global", "verifier_verify_adb_installs", "0"],
            Duration::from_secs(20),
        );
        let (_, before_list) = adb_shell(&adb, &serial, &["pm", "list", "packages", "-3"], Duration::from_secs(20));
        let before: std::collections::HashSet<String> = before_list
            .lines()
            .filter_map(|l| l.strip_prefix("package:"))
            .map(|s| s.trim().to_string())
            .collect();
        let (_code, out) = run_capture(
            &adb,
            &["-s", &serial, "install", "-r", &apk.to_string_lossy()],
            Duration::from_secs(600),
        );
        let installed = out.contains("Success") || out.contains("success");
        checks.push(check("apk_install", installed, truncate(out.trim(), 160)));
        if installed {
            let (_, after_list) = adb_shell(&adb, &serial, &["pm", "list", "packages", "-3"], Duration::from_secs(20));
            let new_pkg = after_list
                .lines()
                .filter_map(|l| l.strip_prefix("package:"))
                .map(|s| s.trim().to_string())
                .find(|p| !before.contains(p))
                .or_else(|| opts.apk_package.clone());
            if let Some(pkg) = new_pkg {
                let _ = adb_shell(
                    &adb,
                    &serial,
                    &["monkey", "-p", &pkg, "-c", "android.intent.category.LAUNCHER", "1"],
                    Duration::from_secs(20),
                );
                std::thread::sleep(Duration::from_secs(6));
                let f = current_focus(&adb, &serial);
                checks.push(check("apk_launch", f.contains(&pkg), format!("{pkg} → {}", truncate(&f, 120))));
            }
        }
        let c2 = scan_counts(&adb, &serial);
        checks.push(check(
            "apk_no_crash",
            c2.crash <= counts.crash,
            format!("crash {}→{}, tombstones {}→{}", counts.crash, c2.crash, counts.tombstones, c2.tombstones),
        ));
    }

    // ---- soak: kernel / overall stability ---------------------------------
    if opts.soak_s > 0 {
        println!("soak      : {}s", opts.soak_s);
        let soak_start = Instant::now();
        let mut last = Instant::now();
        let mut soak_alive = true;
        let mut soak_counts = counts.clone();
        while soak_start.elapsed() < Duration::from_secs(opts.soak_s) {
            std::thread::sleep(Duration::from_millis(500));
            if !proc.status().running {
                soak_alive = false;
                break;
            }
            if last.elapsed() >= Duration::from_secs(10) {
                last = Instant::now();
                soak_counts = scan_counts(&adb, &serial);
                println!(
                    "  [{:>4}s] alive={} tombstones={} crash={} kernel={}",
                    soak_start.elapsed().as_secs(),
                    soak_alive,
                    soak_counts.tombstones,
                    soak_counts.crash,
                    soak_counts.kernel
                );
            }
        }
        checks.push(check("soak_alive", soak_alive, format!("crosvm survived {}s soak", opts.soak_s)));
        checks.push(check(
            "soak_no_new_crashes",
            soak_counts.crash <= counts.crash && soak_counts.tombstones <= counts.tombstones,
            format!("crash {}→{}, tombstones {}→{}", counts.crash, soak_counts.crash, counts.tombstones, soak_counts.tombstones),
        ));
        checks.push(check("soak_kernel_clean", soak_counts.kernel == 0, format!("{} kernel hits", soak_counts.kernel)));
    }

    finish(opts, &paths, &mut proc, checks, started_at_ms, boot_secs, Some(counts))
}

fn finish(
    opts: Options,
    paths: &AppPaths,
    proc: &mut EmulatorProcess,
    checks: Vec<Check>,
    started_at_ms: u128,
    boot_secs: f64,
    _counts: Option<Counts>,
) -> i32 {
    if !opts.keep {
        let _ = proc.stop();
    }
    let passed = checks.iter().filter(|c| c.pass).count();
    let total = checks.len();
    println!();
    println!("===== result: {passed}/{total} passed =====");
    for c in &checks {
        println!("[{}] {} — {}", if c.pass { "PASS" } else { "FAIL" }, c.name, c.detail);
    }
    let report_path = opts.report.clone().unwrap_or_else(|| {
        paths
            .root()
            .join("reports")
            .join(format!("smoke-{}.json", started_at_ms))
    });
    let items: Vec<serde_json::Value> = checks
        .iter()
        .map(|c| serde_json::json!({ "name": c.name, "pass": c.pass, "detail": c.detail }))
        .collect();
    let report = serde_json::json!({
        "tool": "easydroid-smoke",
        "startedAtMs": started_at_ms as u64,
        "bootSecs": boot_secs,
        "passed": passed,
        "total": total,
        "checks": items,
    });
    if let Some(parent) = report_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    match fs::write(&report_path, serde_json::to_string_pretty(&report).unwrap()) {
        Ok(()) => println!("report: {}", report_path.display()),
        Err(e) => eprintln!("could not write report {}: {e}", report_path.display()),
    }
    if passed == total { 0 } else { 1 }
}
