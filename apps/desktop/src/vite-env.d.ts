// SPDX-License-Identifier: GPL-2.0-or-later
// Copyright (c) 2026 EasyDroid contributors

// Vite asset imports (logos, posters) resolve to a URL string.
declare module "*.png" {
  const src: string;
  export default src;
}

declare module "*.jpg" {
  const src: string;
  export default src;
}

declare module "*.jpeg" {
  const src: string;
  export default src;
}

declare module "*.svg" {
  const src: string;
  export default src;
}
