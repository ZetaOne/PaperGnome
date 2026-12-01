export type ThemeId = "system" | "gnome-light" | "gnome-dark" | "latte" | "mocha" | "solarized" | "nord";

export const THEMES: { id: ThemeId; label: string; swatch: [string, string] }[] = [
  { id: "system", label: "Follow system", swatch: ["#fafafb", "#1e1e20"] },
  { id: "gnome-light", label: "Gnome Light", swatch: ["#fafafb", "#3584e4"] },
  { id: "gnome-dark", label: "Gnome Dark", swatch: ["#1e1e20", "#78aeed"] },
  { id: "latte", label: "Catppuccin Latte", swatch: ["#eff1f5", "#8839ef"] },
  { id: "mocha", label: "Catppuccin Mocha", swatch: ["#1e1e2e", "#cba6f7"] },
  { id: "solarized", label: "Solarized", swatch: ["#fdf6e3", "#268bd2"] },
  { id: "nord", label: "Nord", swatch: ["#2e3440", "#88c0d0"] },
];

const KEY = "papergnome.theme";
const FONT_KEY = "papergnome.font";
const CUSTOM_KEY = "papergnome.font.custom";
const SIZE_KEY = "papergnome.textsize";

/** Font choices use fonts already on the computer, so nothing is downloaded. */
export const FONTS: { id: string; label: string; stack: string }[] = [
  { id: "default", label: "Default (Cantarell / Inter)", stack: `"Cantarell", "Inter", system-ui, -apple-system, "Segoe UI", sans-serif` },
  { id: "system", label: "System font", stack: `system-ui, -apple-system, "Segoe UI", Roboto, sans-serif` },
  { id: "readable", label: "Extra readable", stack: `"Atkinson Hyperlegible", "Atkinson Hyperlegible Next", Verdana, "DejaVu Sans", "Noto Sans", sans-serif` },
  { id: "serif", label: "Serif", stack: `"Source Serif 4", "Source Serif Pro", Charter, Georgia, "Noto Serif", "DejaVu Serif", serif` },
  { id: "dyslexic", label: "Dyslexia-friendly (if installed)", stack: `"OpenDyslexic", "Lexend", "Comic Neue", "Comic Sans MS", sans-serif` },
  { id: "mono", label: "Monospace", stack: `"JetBrains Mono", "Fira Code", "DejaVu Sans Mono", ui-monospace, monospace` },
  { id: "custom", label: "Other installed font…", stack: "" },
];

export const TEXT_SIZES = [0.85, 0.9, 1, 1.1, 1.25, 1.5];

function read(key: string, fallback: string) {
  try { return localStorage.getItem(key) ?? fallback; } catch { return fallback; }
}
function write(key: string, v: string) {
  try { localStorage.setItem(key, v); } catch {}
}
const media = typeof window !== "undefined" ? window.matchMedia("(prefers-color-scheme: dark)") : null;

function load(): ThemeId {
  try {
    const v = localStorage.getItem(KEY) as ThemeId | null;
    if (v && THEMES.some((t) => t.id === v)) return v;
  } catch {}
  return "system";
}

class ThemeState {
  current = $state<ThemeId>(load());
  font = $state(read(FONT_KEY, "default"));
  customFont = $state(read(CUSTOM_KEY, ""));
  size = $state(Number(read(SIZE_KEY, "1")) || 1);

  constructor() {
    media?.addEventListener("change", () => this.apply());
  }

  set(id: ThemeId) {
    this.current = id;
    try { localStorage.setItem(KEY, id); } catch {}
    this.apply();
  }

  setFont(id: string, custom?: string) {
    this.font = id;
    write(FONT_KEY, id);
    if (custom !== undefined) { this.customFont = custom.trim(); write(CUSTOM_KEY, this.customFont); }
    this.apply();
  }

  setSize(s: number) {
    this.size = s;
    write(SIZE_KEY, String(s));
    this.apply();
  }

  apply() {
    const root = document.documentElement;
    const f = FONTS.find((x) => x.id === this.font);
    const stack = this.font === "custom" && this.customFont
      ? `"${this.customFont.replace(/"/g, "")}", ${FONTS[0].stack}`
      : f && f.id !== "custom" ? f.stack : FONTS[0].stack;
    root.style.setProperty("--font-ui", stack);
    // Whole-window zoom keeps every size in proportion (and the PDF reader's geometry correct).
    import("@tauri-apps/api/webview")
      .then(({ getCurrentWebview }) => getCurrentWebview().setZoom(this.size))
      .catch(() => { (root.style as unknown as { zoom: string }).zoom = String(this.size); });
    const resolved = this.current === "system" ? (media?.matches ? "gnome-dark" : "gnome-light") : this.current;
    document.documentElement.dataset.theme = resolved;
  }
}

export const theme = new ThemeState();
