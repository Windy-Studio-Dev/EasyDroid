// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! One-click virtualization readiness: detect what the machine is missing and
//! turn it on without asking the user to open "Turn Windows features on or off".
//!
//! Why this exists: EasyDroid needs Windows Hypervisor Platform (WHPX) to run
//! Android with hardware acceleration. Getting there manually means a trip
//! through Settings, two reboots, and a BIOS detour when VT-x is off. For a
//! "double-click and it works" product that is not acceptable, so the app
//! checks the three independent preconditions itself and fixes the ones it is
//! allowed to fix:
//!
//!   1. CPU virtualization exposed to Windows (`VirtualizationFirmwareEnabled`
//!      / `VMMonitorModeExtensions`). Firmware only - we can detect it, never
//!      change it, so the UI has to tell the user which BIOS switch to flip.
//!   2. Optional Windows features: `HypervisorPlatform` (WHPX itself) and
//!      `Microsoft-Hyper-V-All` (required by crosvm/QEMU's WHPX backend).
//!   3. Hypervisor launch type. When Hyper-V is *not* going to run the
//!      hypervisor, `hypervisorlaunchtype` must be `Auto` or WHPX has no
//!      hypervisor to talk to.
//!
//! Every mutating step is a single elevated `dism` / `bcdedit` call, and the
//! caller is told whether a reboot is required before the fix takes effect.

use serde::Serialize;

/// Result of probing the machine for virtualization readiness.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VirtualizationStatus {
    /// CPU reports VT-x/AMD-V as enabled in firmware.
    pub cpu_virtualization: bool,
    /// `WinHvPlatform.dll` exists (the WHPX user-mode API surface).
    pub whpx_library: bool,
    /// `HypervisorPlatform` optional feature is enabled.
    pub hypervisor_platform: bool,
    /// `Microsoft-Hyper-V-All` optional feature is enabled.
    pub hyper_v: bool,
    /// `hypervisorlaunchtype` is `Auto` (or Hyper-V is not the launch target).
    pub hypervisor_launch_auto: bool,
    /// True when every precondition is satisfied.
    pub ready: bool,
    /// Human-readable, already-localised-by-the-frontend problems.
    pub problems: Vec<String>,
    /// True when a reboot is required before `ready` can become true.
    pub reboot_required: bool,
}

/// The elevated actions the user can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum VirtualizationFix {
    /// Enable `HypervisorPlatform` + `Microsoft-Hyper-V-All` and set
    /// `hypervisorlaunchtype auto`. Needs a reboot.
    EnableWhpx,
}

#[cfg(windows)]
mod imp {
    use super::{VirtualizationFix, VirtualizationStatus};
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    /// Hide the console window that would otherwise flash on every probe.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn run(program: &str, args: &[&str]) -> Option<String> {
        let output = Command::new(program)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// Ask DISM whether an optional feature is enabled.
    ///
    /// `Get-WindowsOptionalFeature` is used rather than parsing DISM's
    /// localised text: PowerShell returns a boolean we can trust regardless of
    /// the display language.
    fn feature_enabled(name: &str) -> bool {
        // Win32_OptionalFeature is readable without elevation. The
        // Get-WindowsOptionalFeature cmdlet needs an elevated shell, so using
        // it from the normal app made enabled features report as disabled.
        let script = format!(
            "(Get-CimInstance Win32_OptionalFeature -Filter \"Name='{}'\").InstallState",
            name
        );
        let Some(out) = run(
            "powershell.exe",
            &[
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &script,
            ],
        ) else {
            return false;
        };
        // InstallState 1 = Enabled, 2 = Disabled, 3 = Absent.
        out.trim() == "1"
    }

    /// Read `hypervisorlaunchtype` from bcdedit.
    fn hypervisor_launch_auto() -> bool {
        let Some(out) = run("bcdedit", &["/enum", "{current}"]) else {
            // No bcdedit (not the system volume, or a locked-down box): assume
            // the default, which is Auto.
            return true;
        };
        let lower = out.to_ascii_lowercase();
        match lower.split("hypervisorlaunchtype").nth(1) {
            Some(rest) => {
                let value = rest.trim_start().trim_start_matches(' ').trim_start();
                !value.starts_with("off")
            }
            None => true,
        }
    }

    /// Read the CPU's virtualization capability from WMI.
    ///
    /// `VirtualizationFirmwareEnabled` is what Windows reports for VT-x/AMD-V
    /// being switched on in firmware; on some Hyper-V-capable machines only
    /// `VMMonitorModeExtensions` is set, so either is accepted.
    fn cpu_virtualization() -> bool {
        let script = concat!(
            "$c = Get-CimInstance Win32_Processor | Select-Object -First 1;",
            "$cs = Get-CimInstance Win32_ComputerSystem;",
            "if ($c.VirtualizationFirmwareEnabled -or $c.VMMonitorModeExtensions -or $cs.HypervisorPresent)",
            "{ 'yes' } else { 'no' }"
        );
        let Some(out) = run(
            "powershell.exe",
            &[
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                script,
            ],
        ) else {
            return false;
        };
        out.trim().eq_ignore_ascii_case("yes")
    }

    fn whpx_library() -> bool {
        let root = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("C:\\Windows"));
        root.join("System32").join("WinHvPlatform.dll").is_file()
    }

    pub fn probe() -> VirtualizationStatus {
        let cpu_virtualization = cpu_virtualization();
        let whpx_library = whpx_library();
        let hypervisor_platform = feature_enabled("HypervisorPlatform");
        let hyper_v = feature_enabled("Microsoft-Hyper-V-All");
        let hypervisor_launch_auto = hypervisor_launch_auto();

        let mut problems = Vec::new();
        if !cpu_virtualization {
            problems.push(
                "cpu-virtualization-off: enable Intel VT-x / AMD-V in the BIOS (firmware) settings"
                    .to_string(),
            );
        }
        if !hypervisor_platform {
            problems.push("hypervisor-platform-off: the Windows Hypervisor Platform feature is disabled".to_string());
        }
        if !hyper_v {
            problems.push("hyper-v-off: the Hyper-V feature is disabled".to_string());
        }
        if !hypervisor_launch_auto {
            problems.push("hypervisor-launch-off: the hypervisor launch type is Off".to_string());
        }

        let ready = cpu_virtualization
            && whpx_library
            && hypervisor_platform
            && hyper_v
            && hypervisor_launch_auto;

        VirtualizationStatus {
            cpu_virtualization,
            whpx_library,
            hypervisor_platform,
            hyper_v,
            hypervisor_launch_auto,
            ready,
            problems,
            reboot_required: false,
        }
    }

    /// Apply a fix. Returns the probe result after the change, with
    /// `reboot_required` set when the change only takes effect after a reboot.
    pub fn apply(fix: VirtualizationFix) -> Result<VirtualizationStatus, String> {
        match fix {
            VirtualizationFix::EnableWhpx => {
                // DISM is the documented, scriptable path. `/NoRestart` keeps
                // the machine up so the user can finish what they were doing.
                let dism = run(
                    "dism.exe",
                    &[
                        "/Online",
                        "/Enable-Feature",
                        "/FeatureName:HypervisorPlatform",
                        "/All",
                        "/NoRestart",
                    ],
                );
                if dism.is_none() {
                    return Err("failed to enable the HypervisorPlatform feature (dism.exe exited with an error; run EasyDroid as administrator)".to_string());
                }
                // Hyper-V is a superset; some WHPX paths need it. Failure here
                // is tolerated on Home editions where it is unavailable.
                let _ = run(
                    "dism.exe",
                    &[
                        "/Online",
                        "/Enable-Feature",
                        "/FeatureName:Microsoft-Hyper-V-All",
                        "/All",
                        "/NoRestart",
                    ],
                );
                let _ = run(
                    "bcdedit.exe",
                    &["/set", "hypervisorlaunchtype", "auto"],
                );

                let mut status = probe();
                // The features are staged but not active until reboot.
                status.reboot_required = !status.ready;
                Ok(status)
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{VirtualizationFix, VirtualizationStatus};

    pub fn probe() -> VirtualizationStatus {
        VirtualizationStatus {
            cpu_virtualization: false,
            whpx_library: false,
            hypervisor_platform: false,
            hyper_v: false,
            hypervisor_launch_auto: false,
            ready: false,
            problems: vec!["unsupported-platform: EasyDroid hardware acceleration is Windows-only".to_string()],
            reboot_required: false,
        }
    }

    pub fn apply(_fix: VirtualizationFix) -> Result<VirtualizationStatus, String> {
        Err("unsupported platform".to_string())
    }
}

/// Probe the machine for virtualization readiness.
pub fn probe_virtualization() -> VirtualizationStatus {
    imp::probe()
}

/// Apply a one-click fix, returning the post-fix probe.
pub fn apply_virtualization_fix(fix: VirtualizationFix) -> Result<VirtualizationStatus, String> {
    imp::apply(fix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_returns_a_status_without_panicking() {
        let status = probe_virtualization();
        // The interesting property is that probing is side-effect free and
        // always yields a struct; which fields are set depends on the machine.
        assert_eq!(status.ready, status.problems.is_empty());
    }
}
