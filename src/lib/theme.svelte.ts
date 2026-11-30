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

  constructor() {
    media?.addEventListener("change", () => this.apply());
  }

  set(id: ThemeId) {
    this.current = id;
    try { localStorage.setItem(KEY, id); } catch {}
    this.apply();
  }

  apply() {
    const resolved = this.current === "system" ? (media?.matches ? "gnome-dark" : "gnome-light") : this.current;
    document.documentElement.dataset.theme = resolved;
  }
}

export const theme = new ThemeState();
