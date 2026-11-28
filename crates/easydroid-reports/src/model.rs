// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

//! Report document model. Field names and nesting match the public report
//! contract (`schemas/report.schema.json`) so existing UI and issue templates
//! keep working.

use serde::{Deserialize, Serialize};

pub const REPORT_VERSION: &str = "1.0";
pub const TOOL_NAME: &str = "easydroid-reports";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Report {
    pub report_version: String,
    pub tool: Tool,
    pub generated_at: String,
    pub source: SourceInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<Device>,
    pub classification: Classification,
    pub crash: CrashInfo,
    pub findings: Vec<Finding>,
    pub suggestions: Vec<String>,
    pub redactions: Redactions,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Tool {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Logcat,
    Tombstone,
    Mixed,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SourceInfo {
    pub kind: SourceKind,
    pub line_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Device {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_level: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abi: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system_image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub translation_layer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub renderer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qemu_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub angle_version: Option<String>,
}

impl Device {
    pub fn is_empty(&self) -> bool {
        self.model.is_none()
            && self.api_level.is_none()
            && self.abi.is_none()
            && self.system_image.is_none()
            && self.translation_layer.is_none()
            && self.renderer.is_none()
            && self.app_version.is_none()
            && self.qemu_version.is_none()
            && self.angle_version.is_none()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    AngleRenderer,
    TranslationLayer,
    AbiMismatch,
    SystemImage,
    QemuWhpx,
    Storage,
    Permission,
    Network,
    Memory,
    GraphicsOther,
    Unknown,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AngleRenderer => "angle_renderer",
            Self::TranslationLayer => "translation_layer",
            Self::AbiMismatch => "abi_mismatch",
            Self::SystemImage => "system_image",
            Self::QemuWhpx => "qemu_whpx",
            Self::Storage => "storage",
            Self::Permission => "permission",
            Self::Network => "network",
            Self::Memory => "memory",
            Self::GraphicsOther => "graphics_other",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Blocker,
    High,
    Medium,
    Low,
    Info,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blocker => "blocker",
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
            Self::Info => "info",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Signal {
    pub id: String,
    pub evidence: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Classification {
    pub category: Category,
    pub severity: Severity,
    pub confidence: f64,
    pub summary: String,
    pub signals: Vec<Signal>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CrashKind {
    FatalException,
    Anr,
    NativeCrash,
    Tombstone,
    #[serde(rename = "none")]
    NoCrash,
}

impl CrashKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::FatalException => "fatal_exception",
            Self::Anr => "anr",
            Self::NativeCrash => "native_crash",
            Self::Tombstone => "tombstone",
            Self::NoCrash => "none",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CrashInfo {
    pub kind: CrashKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub process: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exception: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signal: Option<String>,
    pub stack: Vec<String>,
}

impl CrashInfo {
    pub fn none() -> Self {
        Self {
            kind: CrashKind::NoCrash,
            package: None,
            process: None,
            exception: None,
            signal: None,
            stack: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Finding {
    pub id: String,
    pub title: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum RedactionKind {
    Email,
    WindowsPath,
    HomePath,
    AndroidSerial,
    Ipv4,
    Jwt,
    Phone,
}

impl RedactionKind {
    pub const ORDER: [RedactionKind; 7] = [
        RedactionKind::Email,
        RedactionKind::WindowsPath,
        RedactionKind::HomePath,
        RedactionKind::AndroidSerial,
        RedactionKind::Ipv4,
        RedactionKind::Jwt,
        RedactionKind::Phone,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Email => "email",
            Self::WindowsPath => "windows_path",
            Self::HomePath => "home_path",
            Self::AndroidSerial => "android_serial",
            Self::Ipv4 => "ipv4",
            Self::Jwt => "jwt",
            Self::Phone => "phone",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Redactions {
    pub enabled: bool,
    pub count: usize,
    pub kinds: Vec<RedactionKind>,
}
