// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 EasyDroid contributors

/**
 * Range limits for the memory / storage controls, in MiB.
 *
 * These mirror the Rust-side validation. When the backend changes its accepted
 * range, update these constants only — the steppers, presets and hints all
 * read from here.
 */
export const MEMORY_LIMITS = {
  min: 1024,
  max: 16384,
  step: 512,
  fallback: 4096,
  presets: [2048, 4096, 8192, 16384],
} as const;

export const STORAGE_LIMITS = {
  /** User-data partition. 0 means "let the backend decide" (6 GiB). */
  userDataMin: 6144,
  userDataMax: 65536,
  userDataStep: 1024,
  userDataFallback: 6144,
  userDataPresets: [6144, 8192, 16384, 32768],
  cacheMin: 0,
  cacheMax: 8192,
  cacheStep: 256,
  cacheFallback: 512,
} as const;

/** MiB → a compact "8 GB" label (always binary gigabytes, MuMu-style). */
export function formatGib(mb: number): string {
  const gb = mb / 1024;
  return `${Number.isInteger(gb) ? gb : gb.toFixed(1)} GB`;
}
