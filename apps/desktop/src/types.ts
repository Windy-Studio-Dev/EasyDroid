// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

export type RendererKind = "angle" | "vulkan" | "software";
export type AccelKind = "whpx" | "tcg";
/** Detected host CPU vendor, used to pick the translation-layer image variant. */
export type CpuVendor = "intel" | "amd" | "other";

export interface Resolution {
  width: number;
  height: number;
  dpi: number;
}

/**
 * Disk partition sizing for the AVD, in MiB.
 * `0` means "decide automatically" (inside the launcher's limit and the free
 * space actually available).
 */
export interface StorageConfig {
  userDataMb: number;
  cacheMb: number;
}

/**
 * Control types, one-to-one with MuMu's key-mapping palette
 * (https://mumu.163.com/help/arm/use-keyboard-mouse-gamepad.html).
 */
export type KeyKind =
  // 键鼠
  | "tap" // 点击按键
  | "repeat" // 连击按键
  | "swipe" // 滑动键位
  | "dpad" // 方向按键
  | "aim" // 准星键
  | "view_move" // 视角移动
  | "fire" // 开火/攻击键
  | "walk_right" // 右键行走
  | "cast" // 技能施法
  | "gravity" // 重力感应
  | "scroll" // 滚动键
  | "zoom" // 缩放键
  | "observe" // 观察键
  // 手柄
  | "left_stick" // 左摇杆
  | "right_stick" // 右摇杆
  // 系统
  | "system_key";

export type TriggerMode = "press" | "hold";
export type SwipeDirection = "up" | "down" | "left" | "right";
export type DirectionMode = "tap" | "swipe";
export type CastMode = "release" | "immediate" | "manual";
export type DpadControl = "off" | "follow" | "independent";
export type InputDevice = "keyboard_mouse" | "gamepad";

export interface FourKeys {
  up: string;
  down: string;
  left: string;
  right: string;
}

export interface TwoKeys {
  first: string;
  second: string;
}

/** One on-screen control. Positions and sizes are percent of the surface. */
export interface KeyBinding {
  id: string;
  key: string;
  kind: KeyKind;
  x: number;
  y: number;
  width: number;
  height: number;
  rotation: number;

  trigger: TriggerMode;
  count: number;
  intervalMs: number;

  direction: SwipeDirection;
  distance: number;
  durationMs: number;

  keys: FourKeys;
  directionMode: DirectionMode;
  radius: number;

  axisX: number;
  axisY: number;
  sensitivity: number;
  resetOutside: boolean;

  castMode: CastMode;
  castRadius: number;
  wheelRadius: number;
  cancelKey: string;
  followDirection: boolean;
  dpadControl: DpadControl;
  castOpMode: DirectionMode;
  stopWheelOnPress: boolean;

  tiltDegrees: number;
  step: number;

  scrollKeys: TwoKeys;
  scrollStep: number;
  zoomKeys: TwoKeys;
  zoomAmount: number;

  keycode: string;
  /**
   * Optional literal text the binding types into the focused field
   * (`adb shell input text`). Printable ASCII without spaces; when set, the
   * host key types this text instead of sending `keycode`.
   */
  text: string;
}

export interface KeyMapScheme {
  id: string;
  name: string;
  bindings: KeyBinding[];
  custom: boolean;
}

export interface KeyMapConfig {
  active: string;
  schemes: KeyMapScheme[];
  showHints: boolean;
  hintOpacity: number;
  sensitivity: number;
  device: InputDevice;
  updatedAt: string | null;
}

export interface AppConfig {
  ramMb: number;
  cpuCores: number;
  resolution: Resolution;
  renderer: RendererKind;
  accel: AccelKind;
  adbPort: number;
  /** When false the adb server is never started and no port is forwarded. */
  adbEnabled: boolean;
  headless: boolean;
  qemuPath: string | null;
  imageDir: string | null;
  extraQemuArgs: string[];
  keyMap: KeyMapConfig;
  storage: StorageConfig;
  /** Android API level of the installed image (31 = Android 12). */
  androidApi: number;
}

/**
 * Host-aware guest memory range from the `memory_limits` command. `maxMb` is
 * capped at 75% of physical RAM by the backend; presets above it are removed.
 */
export interface MemoryLimits {
  minMb: number;
  maxMb: number;
  stepMb: number;
  defaultMb: number;
  presetsMb: number[];
  hostPhysicalMb: number | null;
}

export interface EmulatorStatus {
  running: boolean;
  pid: number | null;
  logPath: string | null;
  serialLogPath: string | null;
}

/** Progress reported by the guest boot script while Android is starting. */
export interface BootProgress {
  running: boolean;
  done: boolean;
  percent: number;
  /** vm | adb | services | launcher | desktop | done */
  stage: string;
}

/** userdata.img layout vs. the configured storage size. */
export interface StorageInfo {
  filesystemMb: number | null;
  fileMb: number | null;
  requestedMb: number;
  willGrow: boolean;
  shrinkIgnored: boolean;
}

export interface StartResult {
  pid: number;
  command: string;
  logPath: string;
  serialLogPath: string;
  status: EmulatorStatus;
  /** The display adapter QEMU was actually told to use. */
  displayDevice: string;
  /** False when the GPU renderer was downgraded (no virglrenderer). */
  gpuAccelerated: boolean;
}

export interface InstanceInfo {
  id: string;
  label: string;
  backend: string;
  running: boolean;
  pid: number | null;
  active: boolean;
  logPath: string | null;
  serialLogPath: string | null;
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

export interface AdbInfo {
  path: string | null;
  present: boolean;
  serial: string;
  deviceOnline: boolean;
}

/** Result of probing the machine for hardware-virtualization readiness. */
export interface VirtualizationStatus {
  cpuVirtualization: boolean;
  whpxLibrary: boolean;
  hypervisorPlatform: boolean;
  hyperV: boolean;
  hypervisorLaunchAuto: boolean;
  ready: boolean;
  /** Machine-readable problem codes, e.g. "hyper-v-off: ...". */
  problems: string[];
  rebootRequired: boolean;
}

export interface EmbedResult {
  attached: boolean;
  width: number;
  height: number;
}

export interface UpdateInfo {
  available: boolean;
  currentVersion: string;
  latestVersion: string;
  releaseUrl: string;
  notes: string;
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
  adb: AdbInfo;
  proxy: string | null;
  cpuVendor: CpuVendor;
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

export interface ImageInstallResult {
  directory: string;
  manifestPath: string;
  images: string[];
  archiveSha256: string;
}

export interface DisplayResult {
  launched: boolean;
  mode: string;
  pid: number | null;
  message: string;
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
  redactions: { enabled: boolean; count: number; keys: string[] };
  notes: string[];
}
