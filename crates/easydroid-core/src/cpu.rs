// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Host CPU vendor detection.
//!
//! The ARM translation layer is baked into the system image, and the image is
//! built in two variants:
//!
//!   * libndk    (Google's translator)  — most reliable on AMD hosts
//!   * libhoudini (Intel's translator)  — Intel hosts
//!
//! The front end reads the detected vendor and downloads the matching image, so
//! the user never has to choose a translation layer by hand.

use serde::Serialize;

/// Which CPU vendor the host reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CpuVendor {
    Intel,
    Amd,
    /// Not Intel or AMD (or the vendor could not be read).
    Other,
}

impl CpuVendor {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Intel => "intel",
            Self::Amd => "amd",
            Self::Other => "other",
        }
    }

    /// The translation layer baked into the image this vendor should use.
    pub fn translation_layer(self) -> &'static str {
        match self {
            Self::Amd => "libndk",
            // libhoudini is Intel's translator and the safer default for both
            // Intel and unknown vendors.
            Self::Intel | Self::Other => "houdini",
        }
    }
}

/// Read the CPU vendor via the CPUID instruction.
pub fn detect_cpu_vendor() -> CpuVendor {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        // SAFETY: CPUID leaf 0 is defined on every x86/x86_64 CPU.
        let vendor = unsafe { cpuid_vendor_string() };
        match vendor.as_slice() {
            b"GenuineIntel" => CpuVendor::Intel,
            b"AuthenticAMD" => CpuVendor::Amd,
            _ => CpuVendor::Other,
        }
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        CpuVendor::Other
    }
}

/// The 12-byte vendor string is spread over EBX, EDX and ECX of leaf 0.
#[cfg(target_arch = "x86_64")]
unsafe fn cpuid_vendor_string() -> [u8; 12] {
    let leaf = core::arch::x86_64::__cpuid(0);
    let mut vendor = [0u8; 12];
    vendor[0..4].copy_from_slice(&leaf.ebx.to_le_bytes());
    vendor[4..8].copy_from_slice(&leaf.edx.to_le_bytes());
    vendor[8..12].copy_from_slice(&leaf.ecx.to_le_bytes());
    vendor
}

#[cfg(target_arch = "x86")]
unsafe fn cpuid_vendor_string() -> [u8; 12] {
    let leaf = core::arch::x86::__cpuid(0);
    let mut vendor = [0u8; 12];
    vendor[0..4].copy_from_slice(&leaf.ebx.to_le_bytes());
    vendor[4..8].copy_from_slice(&leaf.edx.to_le_bytes());
    vendor[8..12].copy_from_slice(&leaf.ecx.to_le_bytes());
    vendor
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendor_translation_layer_mapping() {
        assert_eq!(CpuVendor::Amd.translation_layer(), "libndk");
        assert_eq!(CpuVendor::Intel.translation_layer(), "houdini");
        assert_eq!(CpuVendor::Other.translation_layer(), "houdini");
    }

    #[test]
    fn detect_returns_a_vendor() {
        // Can't assert a specific vendor on an arbitrary machine, but the call
        // must not panic and must report one of the three known values.
        let vendor = detect_cpu_vendor();
        assert!(["intel", "amd", "other"].contains(&vendor.as_str()));
    }
}
