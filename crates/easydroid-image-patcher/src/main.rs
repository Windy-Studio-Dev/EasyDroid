// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors
//! CLI that patches an AOSP x86_64 system image with an ARM native bridge.
//!
//! The Google `google_apis` image already declares arm64-v8a; this tool flips
//! `ro.dalvik.vm.native.bridge` from 0 to a real library and copies the
//! translator into the system partition. Proprietary binaries are downloaded
//! from a caller-supplied HTTPS URL and SHA-256 verified; they are never
//! bundled with this repository.

mod format;

use format::{find_partition, is_sparse, parse_gpt, parse_super, read_partition, write_partition};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use zip::ZipArchive;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(transparent)]
    Format(#[from] format::FormatError),
    #[error("I/O error on {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },
    #[error("SHA-256 mismatch: expected {expected}, got {actual}")]
    HashMismatch { expected: String, actual: String },
    #[error("{0}")]
    Invalid(String),
    #[error("command `{0}` failed: {1}")]
    Command(String, String),
}

fn io_err(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.display().to_string(),
        source,
    }
}

fn run(cmd: &mut Command) -> Result<(), Error> {
    let label = format!("{:?}", cmd);
    let status = cmd
        .status()
        .map_err(|e| Error::Command(label.clone(), e.to_string()))?;
    if !status.success() {
        return Err(Error::Command(label, status.to_string()));
    }
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, Error> {
    let mut file = File::open(path).map_err(|e| io_err(path, e))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 1 << 20];
    loop {
        let n = file.read(&mut buffer).map_err(|e| io_err(path, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn download_verified(url: &str, expected: &str, dest: &Path) -> Result<(), Error> {
    if dest.is_file() && sha256_file(dest)? == expected.to_ascii_lowercase() {
        println!("using cached {}", dest.display());
        return Ok(());
    }
    if !url.starts_with("https://") {
        return Err(Error::Invalid("--layer-url must be HTTPS".into()));
    }
    println!("downloading {url}");
    let response = reqwest::blocking::get(url)
        .map_err(|e| Error::Invalid(format!("download failed: {e}")))?;
    let mut response = response;
    let mut file = File::create(dest).map_err(|e| io_err(dest, e))?;
    std::io::copy(&mut response, &mut file).map_err(|e| io_err(dest, e))?;
    drop(file);
    let actual = sha256_file(dest)?;
    if actual != expected.to_ascii_lowercase() {
        let _ = fs::remove_file(dest);
        return Err(Error::HashMismatch {
            expected: expected.into(),
            actual,
        });
    }
    Ok(())
}

/// Properties to set for each native bridge. The base google_apis image has
/// most of these already; setting all of them also supports a default image.
fn bridge_props(layer: &str) -> HashMap<&'static str, &'static str> {
    let common = [
        ("ro.product.cpu.abilist", "x86_64,x86,arm64-v8a,armeabi-v7a,armeabi"),
        ("ro.product.cpu.abilist32", "x86,armeabi-v7a,armeabi"),
        ("ro.product.cpu.abilist64", "x86_64,arm64-v8a"),
        ("ro.dalvik.vm.isa.arm", "x86"),
        ("ro.dalvik.vm.isa.arm64", "x86_64"),
        ("ro.enable.native.bridge.exec", "1"),
    ];
    let mut props: HashMap<&'static str, &'static str> = common.into_iter().collect();
    match layer {
        "libndk" => {
            props.insert("ro.dalvik.vm.native.bridge", "libndk_translation.so");
            props.insert("ro.ndk_translation.version", "0.2.3");
        }
        "houdini" => {
            props.insert("ro.dalvik.vm.native.bridge", "libhoudini.so");
            props.insert("ro.enable.native.bridge.exec64", "1");
        }
        _ => {}
    }
    props
}

fn patch_build_prop(mount: &Path, layer: &str) -> Result<(), Error> {
    let path = mount.join("build.prop");
    let text = fs::read_to_string(&path).map_err(|e| io_err(&path, e))?;
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let props = bridge_props(layer);
    for (key, value) in &props {
        let prefix = format!("{key}=");
        if let Some(line) = lines.iter_mut().find(|l| l.starts_with(&prefix)) {
            *line = format!("{key}={value}");
        } else {
            lines.push(format!("{key}={value}"));
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    // Write in place to preserve the inode and its SELinux xattr.
    let mut file = OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(&path)
        .map_err(|e| io_err(&path, e))?;
    file.write_all(out.as_bytes()).map_err(|e| io_err(&path, e))?;
    println!("patched build.prop for {layer}");
    Ok(())
}

fn inject_layer(archive: &Path, mount: &Path, layer: &str) -> Result<(), Error> {
    let layout: &[(&str, &str)] = match layer {
        "libndk" => &[
            ("lib/libndk_translation.so", "lib64/libndk_translation.so"),
            ("lib/libndk_translation.so", "lib/libndk_translation.so"),
        ],
        "houdini" => &[
            ("lib/libhoudini.so", "lib/libhoudini.so"),
            ("lib64/libhoudini.so", "lib64/libhoudini.so"),
        ],
        other => return Err(Error::Invalid(format!("unknown layer {other}"))),
    };
    let file = File::open(archive).map_err(|e| io_err(archive, e))?;
    let mut zip = ZipArchive::new(file)
        .map_err(|e| Error::Invalid(format!("invalid layer archive: {e}")))?;
    for (src_rel, dst_rel) in layout {
        let index = (0..zip.len())
            .find(|&i| zip.by_index(i).map(|e| e.name().ends_with(src_rel)).unwrap_or(false))
            .ok_or_else(|| Error::Invalid(format!("{src_rel} missing in archive")))?;
        let mut entry = zip.by_index(index).map_err(|e| Error::Invalid(e.to_string()))?;
        let dest = mount.join(dst_rel);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|e| io_err(parent, e))?;
        }
        let mut out = File::create(&dest).map_err(|e| io_err(&dest, e))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| io_err(&dest, e))?;
        drop(out);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dest, fs::Permissions::from_mode(0o644))
                .map_err(|e| io_err(&dest, e))?;
            let _ = Command::new("chcon")
                .args(["u:object_r:system_file:s0", &dest.display().to_string()])
                .status();
        }
        println!("injected {dst_rel}");
    }
    Ok(())
}

fn disable_avb(disk: &Path, vbmeta_start: u64, vbmeta_size: u64, avbtool: &Path) -> Result<(), Error> {
    let output = disk.with_extension("vbmeta.tmp");
    let mut cmd = Command::new("python3");
    cmd.arg(avbtool)
        .args(["make_vbmeta_image", "--output"])
        .arg(&output)
        .args(["--algorithm", "NONE", "--flags", "3", "--pad_size"])
        .arg(vbmeta_size.to_string());
    run(&mut cmd)?;
    let mut bytes = fs::read(&output).map_err(|e| io_err(&output, e))?;
    bytes.resize(vbmeta_size as usize, 0);
    let mut file = OpenOptions::new()
        .write(true)
        .open(disk)
        .map_err(|e| io_err(disk, e))?;
    file.seek(SeekFrom::Start(vbmeta_start))
        .map_err(|e| io_err(disk, e))?;
    file.write_all(&bytes).map_err(|e| io_err(disk, e))?;
    let _ = fs::remove_file(&output);
    println!("AVB verification disabled");
    Ok(())
}

fn main() -> Result<(), Error> {
    let args: Vec<String> = std::env::args().collect();
    let mut opts = HashMap::new();
    let mut i = 1;
    while i < args.len() {
        if let Some(value) = args[i].strip_prefix("--") {
            if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                opts.insert(value.to_string(), args[i + 1].clone());
                i += 2;
                continue;
            }
            opts.insert(value.to_string(), "true".into());
        }
        i += 1;
    }
    let system_img = PathBuf::from(opts.get("system-img").ok_or_else(|| Error::Invalid("--system-img is required".into()))?);
    let output = PathBuf::from(opts.get("output").ok_or_else(|| Error::Invalid("--output is required".into()))?);
    let layer = opts.get("layer").map(String::as_str).unwrap_or("libndk");
    let work = PathBuf::from(opts.get("work-dir").cloned().unwrap_or_else(|| {
        std::env::temp_dir().join(format!("easydroid-arm64-{}", std::process::id())).display().to_string()
    }));
    fs::create_dir_all(&work).map_err(|e| io_err(&work, e))?;
    println!("work directory: {}", work.display());

    let layer_zip = if let Some(path) = opts.get("layer-zip") {
        let path = PathBuf::from(path);
        if let Some(expected) = opts.get("layer-sha256") {
            let actual = sha256_file(&path)?;
            if actual != expected.to_ascii_lowercase() {
                return Err(Error::HashMismatch { expected: expected.clone(), actual });
            }
        }
        path
    } else if let (Some(url), Some(expected)) = (opts.get("layer-url"), opts.get("layer-sha256")) {
        let path = work.join("layer.zip");
        download_verified(url, expected, &path)?;
        path
    } else {
        return Err(Error::Invalid("provide --layer-zip or --layer-url + --layer-sha256".into()));
    };

    let disk = work.join("disk.raw");
    if is_sparse(&system_img)? {
        run(Command::new("simg2img").arg(&system_img).arg(&disk))?;
    } else {
        fs::copy(&system_img, &disk).map_err(|e| io_err(&disk, e))?;
    }

    // Locate the super and vbmeta partitions in the GPT.
    let parts = parse_gpt(&disk)?;
    let super_part = find_partition(&parts, "super")?.clone();
    let vb_part = find_partition(&parts, "vbmeta")?.clone();

    let mut disk_file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&disk)
        .map_err(|e| io_err(&disk, e))?;
    let mut super_bytes = vec![0u8; super_part.size_bytes as usize];
    disk_file
        .seek(SeekFrom::Start(super_part.first_byte))
        .map_err(|e| io_err(&disk, e))?;
    disk_file
        .read_exact(&mut super_bytes)
        .map_err(|e| io_err(&disk, e))?;

    let logical = parse_super(&super_bytes)?;
    let system = logical
        .iter()
        .find(|p| p.name == "system")
        .ok_or_else(|| Error::Invalid("no system logical partition".into()))?;
    let capacity: u64 = system.extents.iter().map(|e| e.sectors * 512).sum();
    println!("system partition: {} MB, {} extent(s)", capacity / (1024 * 1024), system.extents.len());

    let system_fs = work.join("system.ext4");
    let data = read_partition(&mut disk_file, system, super_part.first_byte)?;
    if data.get(0x438..0x43A) != Some(&[0x53, 0xef]) {
        return Err(Error::Invalid("system logical partition is not ext4".into()));
    }
    fs::write(&system_fs, &data).map_err(|e| io_err(&system_fs, e))?;

    // Mount the ext4 image, patch properties and inject the translator.
    let mount = work.join("mount");
    fs::create_dir_all(&mount).map_err(|e| io_err(&mount, e))?;
    run(Command::new("sudo")
        .args(["mount", "-o", "loop,rw"])
        .arg(&system_fs)
        .arg(&mount))?;
    let result = patch_build_prop(&mount, layer).and_then(|_| inject_layer(&layer_zip, &mount, layer));
    let _ = Command::new("sudo").arg("umount").arg(&mount).status();
    result?;

    let patched = fs::read(&system_fs).map_err(|e| io_err(&system_fs, e))?;
    let written = write_partition(&mut disk_file, system, super_part.first_byte, &patched)?;
    println!("wrote {written} bytes back into super");

    // Disable AVB so the modified ext4 is accepted at boot.
    if let Some(avbtool) = opts.get("avbtool") {
        disable_avb(&disk, vb_part.first_byte, vb_part.size_bytes, Path::new(avbtool))?;
    }

    if is_sparse(&disk)? {
        run(Command::new("img2simg").arg(&disk).arg(&output).arg("4096"))?;
    } else {
        fs::copy(&disk, &output).map_err(|e| io_err(&output, e))?;
    }
    println!("wrote {} ({} bytes)", output.display(), fs::metadata(&output).map_err(|e| io_err(&output, e))?.len());
    Ok(())
}
