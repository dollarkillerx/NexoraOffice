// The colours the canvas painter uses, read from the page's CSS custom
// properties so light and dark follow `prefers-color-scheme` with the rest of
// the chrome.

export type Theme = {
  bg: string;
  surface: string;
  headerBg: string;
  headerText: string;
  headerBorder: string;
  headerSelectedBg: string;
  headerSelectedText: string;
  grid: string;
  gridStrong: string;
  text: string;
  textMuted: string;
  accent: string;
  accentFill: string;
  placeholder: string;
  error: string;
  font: string;
  dark: boolean;
};

const DEFAULTS: Theme = {
  bg: "#ffffff",
  surface: "#f1f1f0",
  headerBg: "#f1f1f0",
  headerText: "#5a5a58",
  headerBorder: "#dcdcda",
  headerSelectedBg: "#ddd5f7",
  headerSelectedText: "#0b0b0b",
  grid: "#e6e6e4",
  gridStrong: "#a9a9a6",
  text: "#0b0b0b",
  textMuted: "#5a5a58",
  accent: "#7c5ce0",
  accentFill: "rgba(124, 92, 224, 0.12)",
  placeholder: "rgba(127, 127, 127, 0.07)",
  error: "#c2410c",
  font: 'system-ui, -apple-system, "Segoe UI", "PingFang SC", "Hiragino Sans", "Microsoft YaHei", "Noto Sans CJK SC", sans-serif',
  dark: false,
};

export function readTheme(el: Element, dark: boolean): Theme {
  const cs = getComputedStyle(el);
  const get = (name: string, fallback: string) => cs.getPropertyValue(name).trim() || fallback;
  return {
    bg: get("--grid-bg", DEFAULTS.bg),
    surface: get("--surface-2", DEFAULTS.surface),
    headerBg: get("--grid-header-bg", DEFAULTS.headerBg),
    headerText: get("--grid-header-text", DEFAULTS.headerText),
    headerBorder: get("--grid-header-border", DEFAULTS.headerBorder),
    headerSelectedBg: get("--selection", DEFAULTS.headerSelectedBg),
    headerSelectedText: get("--text", DEFAULTS.headerSelectedText),
    grid: get("--grid-line", DEFAULTS.grid),
    gridStrong: get("--grid-line-strong", DEFAULTS.gridStrong),
    text: get("--text", DEFAULTS.text),
    textMuted: get("--text-2", DEFAULTS.textMuted),
    accent: get("--accent", DEFAULTS.accent),
    accentFill: get("--accent-fill", DEFAULTS.accentFill),
    placeholder: get("--grid-placeholder", DEFAULTS.placeholder),
    error: get("--danger", DEFAULTS.error),
    font: get("--font", DEFAULTS.font),
    dark,
  };
}

export { DEFAULTS as defaultTheme };

/** Relative luminance of "#rrggbb" in 0..1; 1 for anything that is not that. */
export function luminance(hex: string): number {
  const m = /^#([0-9a-f]{6})$/i.exec(hex);
  if (!m) return 1;
  const n = parseInt(m[1]!, 16);
  const lin = (v: number) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin((n >> 16) & 255) + 0.7152 * lin((n >> 8) & 255) + 0.0722 * lin(n & 255);
}

/** The colour to draw a cell's text in: its own, or one that reads on its fill and on the theme. */
export function textColor(style: { color?: string; fill?: string }, theme: Theme, tc?: string): string {
  if (tc) return tc;
  const { color, fill } = style;
  if (fill) {
    if (color && Math.abs(luminance(color) - luminance(fill)) > 0.35) return color;
    return luminance(fill) < 0.4 ? "#f4f4f2" : "#0b0b0b";
  }
  // "Automatic" black means "the theme's text colour" in a dark theme.
  if (color && !(theme.dark && luminance(color) < 0.05)) return color;
  return theme.text;
}
