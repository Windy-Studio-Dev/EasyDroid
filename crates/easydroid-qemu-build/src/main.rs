// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! QEMU/WHPX + ANGLE build orchestrator for Windows.
//!
//! This replaces the former PowerShell script. It downloads the pinned QEMU
//! source (or uses a local archive), applies `qemu/patches/*.patch`, runs
//! configure/make inside MSYS2, and copies `qemu-system-x86_64.exe` to the
//! output directory.
//!
//! QEMU is GPL-2.0-or-later: distributing the resulting binary requires
//! corresponding source availability. ANGLE is built separately.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use sha2::{Digest, Sha256};
use time::OffsetDateTime;

const DEFAULT_QEMU_VERSION: &str = "9.1.3";
const DEFAULT_MSYS_ROOT: &str = r"C:\msys64";

struct Options {
    qemu_version: String,
    angle_root: Option<PathBuf>,
    source_archive: Option<PathBuf>,
    output_dir: Option<PathBuf>,
    jobs: usize,
    msys_root: PathBuf,
    check_only: bool,
    sha256: Option<String>,
    /// Directory holding the patch series (defaults to <repo>/qemu/patches).
    patch_dir: PathBuf,
}

impl Options {
    fn parse(args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut options = Self {
            qemu_version: DEFAULT_QEMU_VERSION.to_string(),
            angle_root: None,
            source_archive: None,
            output_dir: None,
            jobs: std::thread::available_parallelism()
                .map(|count| count.get())
                .unwrap_or(4),
            msys_root: PathBuf::from(DEFAULT_MSYS_ROOT),
            check_only: false,
            sha256: None,
            patch_dir: PathBuf::new(),
        };

        let mut args = args;
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--qemu-version" => options.qemu_version = take_value(&mut args, &arg)?,
                "--angle-root" => {
                    options.angle_root = Some(PathBuf::from(take_value(&mut args, &arg)?))
                }
                "--source-archive" => {
                    options.source_archive = Some(PathBuf::from(take_value(&mut args, &arg)?))
                }
                "--output-dir" => {
                    options.output_dir = Some(PathBuf::from(take_value(&mut args, &arg)?))
                }
                "--jobs" => {
                    options.jobs = take_value(&mut args, &arg)?
                        .parse()
                        .map_err(|_| "--jobs must be a positive integer".to_string())?;
                }
                "--msys-root" => options.msys_root = PathBuf::from(take_value(&mut args, &arg)?),
                "--sha256" => options.sha256 = Some(take_value(&mut args, &arg)?),
                "--patch-dir" => options.patch_dir = PathBuf::from(take_value(&mut args, &arg)?),
                "--check-only" => options.check_only = true,
                "--help" | "-h" => {
                    print_help();
                    std::process::exit(0);
                }
                other => return Err(format!("unknown argument {other:?}; try --help")),
            }
        }

        if options.jobs == 0 {
            return Err("--jobs must be at least 1".into());
        }
        Ok(options)
    }
}

fn take_value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("{flag} requires a value"))
}

fn print_help() {
    println!(
        "easydroid-qemu-build {}\n\n\
         Usage: easydroid-qemu-build [options]\n\n\
         Options:\n\
           --qemu-version <ver>    QEMU release (default {DEFAULT_QEMU_VERSION})\n\
           --angle-root <path>     Built ANGLE tree (include/ + lib/ or lib64/)\n\
           --source-archive <zip>  Local qemu-<ver>.tar.xz (skips download)\n\
           --output-dir <path>     Output directory (default qemu/build)\n\
           --jobs <n>              Parallel make jobs (default CPU count)\n\
           --msys-root <path>      MSYS2 root (default C:\\msys64)\n\
           --sha256 <hex>          Optional archive SHA-256 pin\n\
           --check-only            Validate prerequisites and print the plan\n\
           -h, --help              Show this help\n\n\
         QEMU is GPL-2.0-or-later; keep corresponding source available.",
        env!("CARGO_PKG_VERSION")
    );
}

fn repo_root() -> Result<PathBuf, String> {
    if let Some(value) = std::env::var_os("EASYDROID_REPO_ROOT") {
        return Ok(PathBuf::from(value));
    }
    let start = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for ancestor in start.ancestors() {
        if ancestor.join("qemu").join("patches").is_dir() {
            return Ok(ancestor.to_path_buf());
        }
    }
    std::env::current_dir()
        .map_err(|error| format!("could not determine the repository root: {error}"))
}

fn list_patches(patches_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut patches = Vec::new();
    if !patches_dir.is_dir() {
        return Ok(patches);
    }
    for entry in fs::read_dir(patches_dir)
        .map_err(|error| format!("could not list {}: {error}", patches_dir.display()))?
    {
        let entry = entry.map_err(|error| format!("could not read patch entry: {error}"))?;
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("patch") {
            patches.push(path);
        }
    }
    patches.sort();
    Ok(patches)
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|error| format!("could not open {}: {error}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|error| format!("could not read {}: {error}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn verify_sha256(path: &Path, expected: &str) -> Result<(), String> {
    let expected = expected.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("--sha256 must be 64 hexadecimal characters".into());
    }
    let actual = sha256_file(path)?;
    if actual != expected {
        return Err(format!(
            "SHA-256 mismatch: expected {expected}, got {actual}"
        ));
    }
    Ok(())
}

fn download_archive(url: &str, destination: &Path, expected: Option<&str>) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("QEMU downloads must use HTTPS".into());
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("could not create {}: {error}", parent.display()))?;
    }
    let partial = destination.with_extension("part");
    println!("Downloading {url}");
    let status = Command::new("curl")
        .args(["-fL", "--retry", "3", "--connect-timeout", "60", "-o"])
        .arg(&partial)
        .arg(url)
        .status()
        .map_err(|error| format!("could not run curl: {error}"))?;
    if !status.success() {
        let _ = fs::remove_file(&partial);
        return Err(format!("download failed with {status}"));
    }
    fs::rename(&partial, destination)
        .map_err(|error| format!("could not finish {}: {error}", destination.display()))?;
    if let Some(hash) = expected {
        verify_sha256(destination, hash)?;
    }
    Ok(())
}

fn extract_archive(archive: &Path, work_dir: &Path) -> Result<(), String> {
    println!("Extracting {}", archive.display());
    let status = Command::new("tar")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(work_dir)
        .status()
        .map_err(|error| format!("could not run tar: {error}"))?;
    if !status.success() {
        return Err(format!("tar failed with {status}"));
    }
    Ok(())
}

fn run_checked(mut command: Command, what: &str) -> Result<ExitStatus, String> {
    let status = command
        .status()
        .map_err(|error| format!("could not run {what}: {error}"))?;
    if !status.success() {
        return Err(format!("{what} failed with {status}"));
    }
    Ok(status)
}

fn prepare_patches(source_dir: &Path, patches: &[PathBuf]) -> Result<(), String> {
    if !source_dir.join(".git").is_dir() {
        run_checked(
            {
                let mut cmd = Command::new("git");
                cmd.arg("init").current_dir(source_dir);
                cmd
            },
            "git init",
        )?;
        run_checked(
            {
                let mut cmd = Command::new("git");
                cmd.args(["add", "-A"]).current_dir(source_dir);
                cmd
            },
            "git add",
        )?;
        run_checked(
            {
                let mut cmd = Command::new("git");
                cmd.args([
                    "-c",
                    "user.email=build@easydroid.invalid",
                    "-c",
                    "user.name=build",
                    "commit",
                    "-m",
                    "vendor qemu",
                ])
                .current_dir(source_dir);
                cmd
            },
            "git commit",
        )?;
    }

    for patch in patches {
        println!("Applying {}", patch.display());
        run_checked(
            {
                let mut cmd = Command::new("git");
                cmd.args(["apply", "--check"])
                    .arg(patch)
                    .current_dir(source_dir);
                cmd
            },
            "git apply --check",
        )?;
        run_checked(
            {
                let mut cmd = Command::new("git");
                cmd.arg("apply").arg(patch).current_dir(source_dir);
                cmd
            },
            "git apply",
        )?;
    }
    Ok(())
}

fn to_msys(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let bytes = text.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        let drive = (bytes[0] as char).to_ascii_lowercase();
        format!("/{drive}/{}", text[2..].trim_start_matches('/'))
    } else {
        text
    }
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn build_qemu(
    source_dir: &Path,
    angle_root: &Path,
    output_dir: &Path,
    jobs: usize,
    bash: &Path,
) -> Result<PathBuf, String> {
    let build_dir = source_dir.join("build-easydroid");
    fs::create_dir_all(&build_dir)
        .map_err(|error| format!("could not create {}: {error}", build_dir.display()))?;

    let angle = shell_quote(&to_msys(angle_root));
    let configure = [
        "--target-list=x86_64-softmmu".to_string(),
        "--enable-whpx".to_string(),
        "--enable-sdl".to_string(),
        "--enable-opengl".to_string(),
        // Without libslirp, `-netdev user` is unavailable and QEMU refuses to
        // start: the guest then has no adb endpoint and the key overlay has no
        // way to inject input.
        "--enable-slirp".to_string(),
        "--disable-fdt".to_string(),
        "--disable-werror".to_string(),
        "--disable-docs".to_string(),
        format!("--extra-cflags=-I{angle}/include"),
        format!("--extra-ldflags=-L{angle}/lib -L{angle}/lib64"),
    ]
    .join(" ");

    let script = format!(
        "set -e\nexport PATH=/mingw64/bin:/usr/bin:$PATH\ncd {}\n../configure {configure}\n",
        shell_quote(&to_msys(&build_dir))
    );
    let pkgconfig = angle_root.join("lib").join("pkgconfig");
    println!("Running QEMU configure...");
    let env_pkgconfig = if pkgconfig.is_dir() {
        Some(to_msys(&pkgconfig))
    } else {
        None
    };
    run_checked(
        {
            let mut cmd = Command::new(bash);
            cmd.arg("-lc").arg(script);
            if let Some(value) = env_pkgconfig.as_deref() {
                cmd.env("PKG_CONFIG_PATH", value);
            }
            cmd
        },
        "QEMU configure",
    )?;

    // ninja is invoked separately so its progress lines stream to the log
    // instead of being buffered behind a multi-minute configure step.
    println!("Compiling QEMU with ninja -j{jobs} (this takes a while)...");
    let ninja_script = format!(
        "set -e\nexport PATH=/mingw64/bin:/usr/bin:$PATH\ncd {}\nninja -j{jobs} qemu-system-x86_64.exe\n",
        shell_quote(&to_msys(&build_dir))
    );
    run_checked(
        {
            let mut cmd = Command::new(bash);
            cmd.arg("-lc").arg(ninja_script);
            if let Some(value) = env_pkgconfig.as_deref() {
                cmd.env("PKG_CONFIG_PATH", value);
            }
            cmd
        },
        "QEMU build",
    )?;

    let binary = build_dir.join("qemu-system-x86_64.exe");
    if !binary.is_file() {
        return Err(format!(
            "build finished but {} is missing",
            binary.display()
        ));
    }
    fs::create_dir_all(output_dir)
        .map_err(|error| format!("could not create {}: {error}", output_dir.display()))?;
    let destination = output_dir.join("qemu-system-x86_64.exe");
    fs::copy(&binary, &destination)
        .map_err(|error| format!("could not copy {}: {error}", destination.display()))?;
    collect_runtime_dlls(bash, &build_dir, output_dir)?;
    Ok(destination)
}

fn collect_runtime_dlls(bash: &Path, build_dir: &Path, output_dir: &Path) -> Result<(), String> {
    println!("Collecting QEMU runtime DLLs...");
    let script = format!(
        "cd {}\nshopt -s nullglob\nfor round in 1 2 3 4 5; do\n  for f in qemu-system-x86_64.exe *.dll; do ldd \"$f\" 2>/dev/null; done | awk '/=> \\/mingw64/ {{print $3}}' | sort -u | while read -r dep; do cp -f \"$dep\" .; done\ndone\n",
        shell_quote(&to_msys(build_dir))
    );
    run_checked(
        {
            let mut cmd = Command::new(bash);
            cmd.arg("-lc").arg(script);
            cmd
        },
        "QEMU runtime DLL collection",
    )?;

    let mut copied = 0;
    for entry in fs::read_dir(build_dir)
        .map_err(|error| format!("could not list {}: {error}", build_dir.display()))?
    {
        let entry = entry.map_err(|error| format!("could not read build entry: {error}"))?;
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) == Some("dll") {
            let destination = output_dir.join(path.file_name().unwrap_or_default());
            fs::copy(&path, &destination)
                .map_err(|error| format!("could not copy {}: {error}", destination.display()))?;
            copied += 1;
        }
    }
    println!("Collected {copied} runtime DLLs");
    Ok(())
}

fn write_build_info(
    output_dir: &Path,
    options: &Options,
    angle_root: &Path,
    binary: &Path,
) -> Result<(), String> {
    let now = OffsetDateTime::now_utc();
    let timestamp = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    );
    // Record everything a GPL redistribution needs: what was built, how, and
    // where the corresponding source lives. This file ships next to the binary.
    let configure = [
        "--target-list=x86_64-softmmu",
        "--enable-whpx",
        "--enable-sdl",
        "--enable-opengl",
        "--enable-slirp",
        "--disable-fdt",
        "--disable-werror",
        "--disable-docs",
    ];
    let patches = list_patches(&options.patch_dir)?;
    let patch_list = if patches.is_empty() {
        "none".to_string()
    } else {
        patches
            .iter()
            .filter_map(|path| path.file_name())
            .map(|name| name.to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };

    let info = format!(
        "EasyDroid QEMU build\n\
         ====================\n\n\
         QEMU version : {}\n\
         Built at     : {timestamp}\n\
         Binary       : {}\n\n\
         License\n\
         -------\n\
         This binary is QEMU, licensed under GPL-2.0-or-later.\n\
         See LICENSES/GPL-2.0.txt and LICENSES/SOURCE-OFFER.txt in the\n\
         distribution for the license text and how to obtain the\n\
         corresponding source.\n\n\
         Build configuration\n\
         -------------------\n\
         Configure : {}\n\
         Patches   : {}\n\
         ANGLE root: {}\n\
         Toolchain : MSYS2 mingw-w64 GCC on Windows x86_64\n\n\
         Redistribution\n\
         --------------\n\
         If you pass this binary on, GPL section 3 requires you to supply the\n\
         corresponding source (or a valid written offer) to your recipients.\n\
         The source for this exact build is the QEMU {} tree plus the patch\n\
         series listed above.\n",
        options.qemu_version,
        binary.display(),
        configure.join(" "),
        patch_list,
        angle_root.display(),
        options.qemu_version,
    );
    let path = output_dir.join("BUILD-INFO.txt");
    fs::write(&path, info).map_err(|error| format!("could not write {}: {error}", path.display()))
}

fn run() -> Result<(), String> {
    let mut options = Options::parse(std::env::args().skip(1))?;
    if !cfg!(windows) {
        return Err("this build orchestrator targets Windows (MSYS2/WHPX)".into());
    }

    let repo = repo_root()?;
    let qemu_dir = repo.join("qemu");
    if options.patch_dir.as_os_str().is_empty() {
        options.patch_dir = qemu_dir.join("patches");
    }
    let patches = list_patches(&options.patch_dir)?;
    let bash = options.msys_root.join("usr").join("bin").join("bash.exe");

    println!("QEMU / WHPX / ANGLE build (experimental)");
    if !bash.is_file() {
        return Err(format!(
            "MSYS2 bash not found at {}. Install MSYS2 from https://www.msys2.org/",
            bash.display()
        ));
    }
    run_checked(
        {
            let mut cmd = Command::new("git");
            cmd.arg("--version");
            cmd
        },
        "git",
    )?;

    let angle_root = match options.angle_root.as_deref() {
        Some(path) => {
            let canonical = fs::canonicalize(path).map_err(|error| {
                format!("could not resolve ANGLE root {}: {error}", path.display())
            })?;
            if !canonical.join("include").is_dir() {
                return Err(format!("{} has no include/ directory", canonical.display()));
            }
            if !canonical.join("lib").is_dir() && !canonical.join("lib64").is_dir() {
                return Err(format!(
                    "{} has no lib/ or lib64/ directory",
                    canonical.display()
                ));
            }
            Some(canonical)
        }
        None => None,
    };

    if options.check_only {
        println!("QEMU version: {}", options.qemu_version);
        println!("MSYS2: {}", options.msys_root.display());
        println!(
            "ANGLE root: {}",
            angle_root
                .as_deref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "(not provided)".to_string())
        );
        println!("Patch count: {}", patches.len());
        println!("Plan: download source, apply patches, configure with WHPX/SDL/GLES, make, copy qemu-system-x86_64.exe.");
        println!(
            "Check-only mode: prerequisites and patch series inspected; no build was started."
        );
        return Ok(());
    }

    let angle_root = angle_root.ok_or_else(|| {
        "pass --angle-root pointing at a built ANGLE tree (include/ + lib/ or lib64/)".to_string()
    })?;

    let work_dir = qemu_dir.join("work");
    let output_dir = options
        .output_dir
        .clone()
        .unwrap_or_else(|| qemu_dir.join("build"));
    fs::create_dir_all(&work_dir)
        .map_err(|error| format!("could not create {}: {error}", work_dir.display()))?;

    let source_dir = work_dir.join(format!("qemu-{}", options.qemu_version));
    if !source_dir.join("configure").is_file() {
        let archive = if let Some(local) = options.source_archive.as_deref() {
            let canonical = fs::canonicalize(local)
                .map_err(|error| format!("could not resolve {}: {error}", local.display()))?;
            if !canonical.is_file() {
                return Err(format!(
                    "source archive is not a file: {}",
                    canonical.display()
                ));
            }
            canonical
        } else {
            let path = work_dir.join(format!("qemu-{}.tar.xz", options.qemu_version));
            let url = format!(
                "https://download.qemu.org/qemu-{}.tar.xz",
                options.qemu_version
            );
            download_archive(&url, &path, options.sha256.as_deref())?;
            path
        };
        if let Some(hash) = options.sha256.as_deref() {
            verify_sha256(&archive, hash)?;
        }
        extract_archive(&archive, &work_dir)?;
    }
    if !source_dir.is_dir() {
        return Err(format!(
            "expected QEMU source at {} after extraction",
            source_dir.display()
        ));
    }

    prepare_patches(&source_dir, &patches)?;
    let binary = build_qemu(&source_dir, &angle_root, &output_dir, options.jobs, &bash)?;
    write_build_info(&output_dir, &options, &angle_root, &binary)?;
    println!("Built {}", binary.display());
    println!("Reminder: distributing this binary requires GPL source availability.");
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_windows_paths_for_msys() {
        assert_eq!(to_msys(Path::new(r"D:\a\b c")), "/d/a/b c");
        assert_eq!(to_msys(Path::new("relative/path")), "relative/path");
    }

    #[test]
    fn quotes_shell_values() {
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("a'b"), "'a'\\''b'");
    }

    #[test]
    fn parses_check_only_with_defaults() {
        let options = Options::parse(std::iter::once("--check-only".to_string())).expect("options");
        assert!(options.check_only);
        assert_eq!(options.qemu_version, DEFAULT_QEMU_VERSION);
        assert!(options.angle_root.is_none());
    }
}
