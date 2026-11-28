// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

export type RendererKind = "angle" | "vulkan" | "software";
export type AccelKind = "whpx" | "tcg";
export type TranslationLayer = "none" | "houdini" | "libndk";

export interface Resolution {
  width: number;
  height: number;
  dpi: number;
}

export interface AppConfig {
  ramMb: number;
  cpuCores: number;
  resolution: Resolution;
  renderer: RendererKind;
  accel: AccelKind;
  translationLayer: TranslationLayer;
  adbPort: number;
  headless: boolean;
  qemuPath: string | null;
  imageDir: string | null;
  extraQemuArgs: string[];
  keyMap: KeyBinding[];
}

export interface KeyBinding {
  key: string;
  keycode: string;
  x: number;
  y: number;
}

export interface EmulatorStatus {
  running: boolean;
  pid: number | null;
  logPath: string | null;
  serialLogPath: string | null;
}

export interface StartResult {
  pid: number;
  command: string;
  logPath: string;
  serialLogPath: string;
  status: EmulatorStatus;
}

export interface DirsInfo {
  root: string;
  config: string;
  plugins: string;
  images: string;
  logs: string;
  reports: string;
  translation: string;
  qemu: string;
}

export interface EnvironmentInfo {
  qemuPath: string;
  qemuPresent: boolean;
  qemuVersion: string | null;
  whpxLibraryPresent: boolean;
  systemImagePresent: boolean;
  translationLayerDir: string | null;
  translationLayerFiles: number;
  adbPort: number;
}

export interface PluginManifest {
  id: string;
  name: string;
  version: string;
  apiVersion: number;
  entry: string;
  description?: string | null;
  author?: string | null;
  homepage?: string | null;
  license?: string | null;
  permissions: string[];
}

export interface InstalledPlugin {
  manifest: PluginManifest;
  dir: string;
  enabled: boolean;
}

export interface BrokenPlugin {
  dir: string;
  error: string;
}

export interface PluginCatalog {
  plugins: InstalledPlugin[];
  broken: BrokenPlugin[];
  warnings: string[];
}

export interface PluginSession {
  token: string;
  plugin: InstalledPlugin;
  permissions: string[];
  apiVersion: number;
  entrySource: string;
  styleSource: string | null;
}

export interface AppInfo {
  appVersion: string;
  os: string;
  arch: string;
  dirs: DirsInfo;
  config: AppConfig;
  emulator: EmulatorStatus;
  plugins: PluginCatalog;
  environment: EnvironmentInfo;
  warnings: string[];
}

export interface LogTail {
  path: string;
  content: string;
  truncated: boolean;
  lineCount: number;
  totalBytes: number;
}

export interface ReportPayload {
  report: ReportDocument;
  markdown: string;
  jsonPath: string;
  markdownPath: string;
}

export interface TranslationInstallResult {
  kind: string;
  directory: string;
  manifestPath: string;
  files: string[];
  archiveSha256: string;
}

export interface ImageInstallResult {
  directory: string;
  manifestPath: string;
  images: string[];
  archiveSha256: string;
}

export interface Signal {
  id: string;
  evidence: string;
  detail: string;
}

export interface Classification {
  category: string;
  severity: "blocker" | "high" | "medium" | "low" | "info";
  confidence: number;
  summary: string;
  signals: Signal[];
}

export interface CrashInfo {
  kind: string;
  package?: string;
  process?: string;
  exception?: string;
  signal?: string;
  stack: string[];
}

export interface Finding {
  id: string;
  title: string;
  detail: string;
  evidence?: string;
}

export interface ReportDocument {
  report_version: string;
  tool: { name: string; version: string };
  generated_at: string;
  source: { kind: string; line_count: number; package?: string };
  device?: Record<string, string | number>;
  classification: Classification;
  crash: CrashInfo;
  findings: Finding[];
  suggestions: string[];
  redactions: { enabled: boolean; count: number; kinds: string[] };
  notes: string[];
}