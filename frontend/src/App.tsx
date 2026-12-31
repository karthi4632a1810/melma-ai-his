import React, { useEffect } from "react";
import {
  Activity,
  BookOpen,
  Image as ImageIcon,
  LogOut,
  Menu,
  MessageSquare,
  Moon,
  Shield,
  Sparkles,
  Sun,
  Wrench,
  X,
} from "lucide-react";
import { useAppStore, type ActiveView, type StaffUser } from "./store/appStore";
import { apiFetch } from "./lib/api";
import { MelmaMark } from "./components/MelmaMark";
import { LiquidBackdrop } from "./components/LiquidBackdrop";
import { LoginPage } from "./pages/LoginPage";
import { AiAssistantPage } from "./pages/AiAssistantPage";
import { StaffChatPage } from "./pages/StaffChatPage";
import { PatientExplorerPage } from "./pages/PatientExplorerPage";
import { KnowledgePage } from "./pages/KnowledgePage";
import { ImageStudioPage } from "./pages/ImageStudioPage";
import { ToolRegistryPage } from "./pages/ToolRegistryPage";
import { AdminAuditPage } from "./pages/AdminAuditPage";
import { cn } from "./lib/utils";

const NAV_ITEMS: { id: ActiveView; label: string; icon: any; adminOnly?: boolean }[] = [
  { id: "assistant", label: "AI Assistant", icon: Sparkles },
  { id: "staff_chat", label: "Staff Chat", icon: MessageSquare },
  { id: "patients", label: "OP / IP Explorer", icon: Activity },
  { id: "images", label: "Image Studio", icon: ImageIcon },
  { id: "knowledge", label: "AI Knowledge", icon: BookOpen },
  { id: "tools", label: "Tools", icon: Wrench, adminOnly: true },
  { id: "admin", label: "Admin & Audit", icon: Shield, adminOnly: true },
];

function initialsOf(name: string) {
  const letters = String(name || "")
    .trim()
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .map((part) => part[0]?.toUpperCase() || "");
  return letters.join("") || "U";
}

export default function App() {
  const {
    user,
    theme,
    activeView,
    sidebarOpen,
    toggleTheme,
    setActiveView,
    setSidebarOpen,
    setSession,
    clearSession,
  } = useAppStore();

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);

  // Verify HttpOnly session cookie on load so expired/revoked cookies clear UI state immediately.
  useEffect(() => {
    if (!user) return;
    apiFetch<StaffUser>("/api/v1/auth/me")
      .then((me) => setSession(me))
      .catch(() => clearSession());
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const handleSignOut = async () => {
    try {
      await apiFetch("/api/v1/auth/logout", { method: "POST" });
    } catch {
      // clear local state even if network call fails
    }
    clearSession();
  };

  if (!user) {
    return <LoginPage />;
  }

  const visibleNav = NAV_ITEMS.filter((item) => !item.adminOnly || user.role === "admin");

  return (
    <div className="relative flex h-dvh w-full overflow-hidden bg-canvas text-ink">
      <LiquidBackdrop />

      {/* Mobile backdrop */}
      {sidebarOpen && (
        <button
          type="button"
          aria-label="Close navigation"
          className="fade-enter fixed inset-0 z-30 bg-[#07131f]/40 backdrop-blur-[3px] md:hidden"
          onClick={() => setSidebarOpen(false)}
        />
      )}

      {/* Navigation Rail */}
      <aside
        className={cn(
          "glass-panel fixed inset-y-3 left-3 z-40 flex w-[264px] flex-col rounded-[30px] p-3 transition-[transform,opacity] duration-500 [transition-timing-function:cubic-bezier(.22,1,.36,1)] md:relative md:inset-auto md:z-10 md:m-3 md:mr-0 md:translate-x-0 md:opacity-100",
          sidebarOpen ? "translate-x-0 opacity-100" : "-translate-x-[112%] opacity-0"
        )}
      >
        <div className="flex items-center gap-3 px-1.5 pb-4 pt-1.5">
          <div className="brand-tile flex h-10 w-10 shrink-0 items-center justify-center rounded-[15px]">
            <MelmaMark size={23} />
          </div>
          <div className="min-w-0 flex-1">
            <div className="text-[13.5px] font-bold leading-none tracking-[-0.01em]">Melma AI</div>
            <div className="mt-1.5 text-[11px] leading-none text-subtle">Melma workspace</div>
          </div>
          <button
            type="button"
            aria-label="Close menu"
            onClick={() => setSidebarOpen(false)}
            className="icon-button flex h-8 w-8 items-center justify-center rounded-xl text-muted hover:bg-hover hover:text-ink md:hidden"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="px-2 pb-2 text-[10px] font-semibold uppercase tracking-[0.18em] text-subtle">
          Workspace
        </div>

        <nav className="flex-1 space-y-1.5 overflow-y-auto pr-0.5">
          {visibleNav.map((item, index) => {
            const Icon = item.icon;
            const active = activeView === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => setActiveView(item.id)}
                style={{ animationDelay: `${60 + index * 35}ms` }}
                className={cn(
                  "soft-enter group relative flex w-full items-center gap-3 rounded-[18px] border px-3 py-2.5 text-left text-[13px] font-semibold transition-all duration-300",
                  active
                    ? "nav-active"
                    : "border-transparent text-muted hover:bg-white/45 hover:text-ink dark:hover:bg-white/[0.06]"
                )}
              >
                <span
                  className={cn(
                    "flex h-7 w-7 shrink-0 items-center justify-center rounded-[10px] transition-all duration-300",
                    active
                      ? "bg-accent-soft text-accent shadow-[inset_0_1px_0_rgba(255,255,255,.5)]"
                      : "text-subtle group-hover:text-ink"
                  )}
                >
                  <Icon className="h-[16px] w-[16px]" />
                </span>
                <span className="truncate">{item.label}</span>
                {active && <span className="ml-auto h-1.5 w-1.5 shrink-0 rounded-full bg-accent shadow-[0_0_0_4px_color-mix(in_srgb,var(--accent)_16%,transparent)]" />}
              </button>
            );
          })}
        </nav>

        <div className="mt-3 space-y-2 border-t border-line/70 pt-3">
          <div className="glass-chip flex items-center gap-2.5 rounded-[18px] p-2">
            <div className="brand-tile flex h-8 w-8 shrink-0 items-center justify-center rounded-[11px] text-[11px] font-bold">
              {initialsOf(user.full_name)}
            </div>
            <div className="min-w-0 flex-1">
              <div className="truncate text-xs font-semibold text-ink">{user.full_name}</div>
              <div className="mt-0.5 truncate text-[10.5px] capitalize text-subtle">
                {user.role.replace(/_/g, " ")}
              </div>
            </div>
          </div>
          <div className="flex items-center gap-1.5">
            <button
              type="button"
              onClick={toggleTheme}
              className="glass-chip flex h-9 flex-1 items-center gap-2 rounded-[14px] px-3 text-xs font-medium text-muted transition-all duration-300 hover:text-ink"
            >
              {theme === "dark" ? <Sun className="h-3.5 w-3.5" /> : <Moon className="h-3.5 w-3.5" />}
              {theme === "dark" ? "Light mode" : "Dark mode"}
            </button>
            <button
              type="button"
              aria-label="Sign out"
              title="Sign out"
              onClick={() => void handleSignOut()}
              className="glass-chip icon-button flex h-9 w-9 items-center justify-center rounded-[14px] text-muted hover:text-ink"
            >
              <LogOut className="h-4 w-4" />
            </button>
          </div>
        </div>
      </aside>

      {/* Main Content */}
      <div className="relative z-10 flex min-w-0 flex-1 flex-col">
        <header className="glass-panel relative z-10 mx-3 mt-3 flex h-14 shrink-0 items-center gap-2.5 rounded-[22px] px-2.5 md:hidden">
          <button
            type="button"
            onClick={() => setSidebarOpen(true)}
            aria-label="Open menu"
            className="icon-button flex h-9 w-9 items-center justify-center rounded-[13px] text-muted hover:bg-hover hover:text-ink"
          >
            <Menu className="h-[18px] w-[18px]" />
          </button>
          <div className="brand-tile flex h-8 w-8 items-center justify-center rounded-[11px]">
            <MelmaMark size={18} />
          </div>
          <span className="text-sm font-semibold tracking-[-0.01em]">Melma AI</span>
        </header>

        <main className="relative min-h-0 flex-1">
          {activeView === "assistant" && <AiAssistantPage />}
          {activeView === "staff_chat" && <StaffChatPage />}
          {activeView === "patients" && <PatientExplorerPage />}
          {activeView === "images" && <ImageStudioPage />}
          {activeView === "knowledge" && <KnowledgePage />}
          {activeView === "tools" && user.role === "admin" && <ToolRegistryPage />}
          {activeView === "admin" && user.role === "admin" && <AdminAuditPage />}
        </main>
      </div>
    </div>
  );
}
