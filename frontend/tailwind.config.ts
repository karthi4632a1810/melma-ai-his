import type { Config } from "tailwindcss";

export default {
  darkMode: ["class", '[data-theme="dark"]'],
  content: ["./index.html", "./src/**/*.{ts,tsx}"],
  theme: {
    extend: {
      fontFamily: {
        sans: ['"Instrument Sans"', "system-ui", "-apple-system", "sans-serif"],
        display: ['"Instrument Serif"', '"Iowan Old Style"', "Georgia", "serif"],
        mono: ['"JetBrains Mono"', "ui-monospace", "SFMono-Regular", "monospace"],
      },
      colors: {
        canvas: "var(--bg-canvas)",
        surface: "var(--bg-surface)",
        sidebar: "var(--bg-sidebar)",
        userbubble: "var(--bg-user)",
        hover: "var(--bg-hover)",
        ink: "var(--ink-primary)",
        muted: "var(--ink-secondary)",
        subtle: "var(--ink-muted)",
        accent: {
          DEFAULT: "var(--accent)",
          hover: "var(--accent-hover)",
          soft: "var(--accent-soft)",
          ink: "var(--accent-ink)",
        },
        line: "var(--border)",
        linestrong: "var(--border-strong)",
      },
    },
  },
  plugins: [],
} satisfies Config;
