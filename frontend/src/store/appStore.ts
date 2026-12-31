import { create } from "zustand";

export interface StaffUser {
  id: string;
  username: string;
  email: string;
  full_name: string;
  role: "admin" | "doctor" | "nurse" | "lab_tech" | "front_office" | "staff";
  can_view_sensitive_phi: boolean;
  department_ids?: number[];
}

export type ActiveView = "assistant" | "staff_chat" | "patients" | "images" | "knowledge" | "tools" | "admin";

const LEGACY_TOKEN_KEY = "aph.auth.token";
const USER_KEY = "aph.auth.user";
const THEME_KEY = "aph.ui.theme";

// Purge any legacy bearer JWT previously stored in localStorage.
try {
  localStorage.removeItem(LEGACY_TOKEN_KEY);
} catch {
  // ignore storage errors
}

function readInitialTheme(): "light" | "dark" {
  const saved = localStorage.getItem(THEME_KEY);
  if (saved === "light" || saved === "dark") return saved;
  return window.matchMedia?.("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

function readInitialUser(): StaffUser | null {
  try {
    const raw = localStorage.getItem(USER_KEY);
    return raw ? (JSON.parse(raw) as StaffUser) : null;
  } catch {
    return null;
  }
}

interface AppStore {
  user: StaffUser | null;
  theme: "light" | "dark";
  activeView: ActiveView;
  wsConnected: boolean;
  selectedProvider: string;
  sidebarOpen: boolean;
  setSession: (user: StaffUser) => void;
  clearSession: () => void;
  toggleTheme: () => void;
  setActiveView: (v: ActiveView) => void;
  setWsConnected: (ok: boolean) => void;
  setSelectedProvider: (p: string) => void;
  setSidebarOpen: (open: boolean) => void;
}

export const useAppStore = create<AppStore>((set) => ({
  user: readInitialUser(),
  theme: readInitialTheme(),
  activeView: "assistant",
  wsConnected: false,
  selectedProvider: "auto",
  sidebarOpen: false,

  setSession: (user) => {
    try {
      localStorage.removeItem(LEGACY_TOKEN_KEY);
      localStorage.setItem(USER_KEY, JSON.stringify(user));
    } catch {
      // ignore storage errors
    }
    set({ user });
  },

  clearSession: () => {
    try {
      localStorage.removeItem(LEGACY_TOKEN_KEY);
      localStorage.removeItem(USER_KEY);
    } catch {
      // ignore storage errors
    }
    set({ user: null, wsConnected: false });
  },

  toggleTheme: () =>
    set((state) => {
      const next = state.theme === "dark" ? "light" : "dark";
      localStorage.setItem(THEME_KEY, next);
      document.documentElement.dataset.theme = next;
      return { theme: next };
    }),

  setActiveView: (activeView) => set({ activeView, sidebarOpen: false }),
  setWsConnected: (wsConnected) => set({ wsConnected }),
  setSelectedProvider: (selectedProvider) => set({ selectedProvider }),
  setSidebarOpen: (sidebarOpen) => set({ sidebarOpen }),
}));
