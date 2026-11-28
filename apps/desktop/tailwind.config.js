// SPDX-License-Identifier: MIT
// Copyright (c) 2026 EasyDroid contributors

/** @type {import('tailwindcss').Config} */
export default {
  content: ["./index.html", "./src/**/*.{ts,js}"],
  darkMode: ["class"],
  theme: {
    extend: {
      colors: {
        // Zinc-based surface scale used by the whole app.
        surface: {
          base: "#09090b",
          card: "#18181b",
          hover: "#1f1f23",
          border: "#27272a",
        },
        accent: {
          DEFAULT: "#6366f1",
          hover: "#818cf8",
          soft: "rgba(99, 102, 241, 0.12)",
        },
        // Secondary hues so the UI is not one flat colour.
        info: {
          DEFAULT: "#38bdf8",
          soft: "rgba(56, 189, 248, 0.12)",
        },
        success: {
          DEFAULT: "#10b981",
          soft: "rgba(16, 185, 129, 0.12)",
        },
        warn: {
          DEFAULT: "#f59e0b",
          soft: "rgba(245, 158, 11, 0.12)",
        },
        danger: {
          DEFAULT: "#ef4444",
          soft: "rgba(239, 68, 68, 0.12)",
        },
      },
      borderRadius: {
        card: "12px",
      },
      fontFamily: {
        sans: [
          "Inter",
          "-apple-system",
          "BlinkMacSystemFont",
          "Segoe UI",
          "PingFang SC",
          "Microsoft YaHei",
          "sans-serif",
        ],
        mono: ["JetBrains Mono", "Fira Code", "Consolas", "monospace"],
      },
      boxShadow: {
        soft: "0 1px 2px rgba(0,0,0,0.4), 0 8px 24px rgba(0,0,0,0.35)",
        lift: "0 2px 8px rgba(0,0,0,0.45), 0 16px 40px rgba(0,0,0,0.45)",
      },
    },
  },
  plugins: [],
};
