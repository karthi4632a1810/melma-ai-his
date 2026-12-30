import React, { useState } from "react";
import { useForm } from "react-hook-form";
import { z } from "zod";
import { zodResolver } from "@hookform/resolvers/zod";
import { Activity, Loader2, Lock, ShieldCheck, Sparkles } from "lucide-react";
import { MelmaMark } from "../components/MelmaMark";
import { LiquidBackdrop } from "../components/LiquidBackdrop";
import { Button, Input } from "../components/ui/primitives";
import { apiFetch } from "../lib/api";
import { useAppStore, type StaffUser } from "../store/appStore";

const loginSchema = z.object({
  identifier: z.string().min(2, "Enter your username or email."),
  password: z.string().min(1, "Enter your password."),
});

const registerSchema = z.object({
  full_name: z.string().min(2, "Enter your full name."),
  username: z.string().min(3, "Username must be at least 3 characters."),
  email: z.string().email("Enter a valid email address."),
  department_name: z.string().optional(),
  password: z.string().min(8, "Password must be at least 8 characters."),
});

type LoginData = z.infer<typeof loginSchema>;
type RegisterData = z.infer<typeof registerSchema>;

const HIGHLIGHTS = [
  {
    icon: Sparkles,
    title: "Live hospital intelligence",
    text: "Ask in plain language. Melma reads AOSTA HIS with validated, read-only tools.",
  },
  {
    icon: ShieldCheck,
    title: "Patient context stays protected",
    text: "ZPATIENT separation, masked PHI, and role-based access are built into every answer.",
  },
  {
    icon: Activity,
    title: "Clear answers, audited end to end",
    text: "See each retrieval step as it happens, with a full audit trail for every query.",
  },
];

const FIELD_ERROR = "mt-1.5 text-[11px] font-medium text-red-600 dark:text-red-300";

export function LoginPage() {
  const setSession = useAppStore((s) => s.setSession);
  const [mode, setMode] = useState<"login" | "register">("login");
  const [serverError, setServerError] = useState<string | null>(null);

  const loginForm = useForm<LoginData>({ resolver: zodResolver(loginSchema) });
  const registerForm = useForm<RegisterData>({ resolver: zodResolver(registerSchema) });

  const onLogin = async (values: LoginData) => {
    setServerError(null);
    try {
      const data = await apiFetch<{ user: StaffUser }>("/api/v1/auth/login", {
        method: "POST",
        body: JSON.stringify(values),
      });
      setSession(data.user);
    } catch (err: any) {
      setServerError(err.message || "Sign-in failed.");
    }
  };

  const onRegister = async (values: RegisterData) => {
    setServerError(null);
    try {
      const data = await apiFetch<{ user: StaffUser }>("/api/v1/auth/register", {
        method: "POST",
        body: JSON.stringify(values),
      });
      setSession(data.user);
    } catch (err: any) {
      setServerError(err.message || "Registration failed.");
    }
  };

  const isRegister = mode === "register";

  return (
    <div className="relative flex min-h-dvh items-center justify-center overflow-hidden bg-canvas px-4 py-8 sm:px-6 lg:py-12">
      <LiquidBackdrop />

      <div className="relative z-10 grid w-full max-w-[1080px] items-center gap-10 lg:grid-cols-[1.04fr_0.96fr] lg:gap-16">
        {/* Brand story (desktop) */}
        <section className="hidden flex-col lg:flex">
          <div className="soft-enter flex items-center gap-3">
            <div className="brand-tile flex h-11 w-11 items-center justify-center rounded-[16px]">
              <MelmaMark size={25} />
            </div>
            <div>
              <div className="text-sm font-bold leading-none tracking-[-0.01em]">Melma AI</div>
              <div className="mt-1.5 text-[11px] leading-none text-subtle">Melma workspace</div>
            </div>
          </div>

          <div className="soft-enter mt-8" style={{ "--enter-delay": "90ms" } as React.CSSProperties}>
            <span className="glass-chip inline-flex items-center gap-2 rounded-full px-3.5 py-1.5 text-[11px] font-semibold text-muted">
              <span className="hero-kicker-dot h-1.5 w-1.5 rounded-full bg-accent" />
              Hospital intelligence, made calm
            </span>
            <h1 className="mt-5 font-display text-[60px] leading-[0.98] tracking-[-0.02em] text-ink xl:text-[68px]">
              Clarity for every
              <br />
              <span className="bg-gradient-to-r from-accent via-[#2b8bcb] to-[#5b6ee8] bg-clip-text italic text-transparent">
                care decision.
              </span>
            </h1>
            <p className="mt-6 max-w-[470px] text-[15px] leading-relaxed text-muted">
              One calm place for staff messages and live, read-only answers across OP, IP, labs, pharmacy, and
              billing.
            </p>
          </div>

          <div className="mt-9 space-y-3">
            {HIGHLIGHTS.map((item, index) => {
              const Icon = item.icon;
              return (
                <div
                  key={item.title}
                  className="glass-soft soft-enter flex items-center gap-3.5 rounded-[22px] px-4 py-3.5"
                  style={{ "--enter-delay": `${180 + index * 90}ms` } as React.CSSProperties}
                >
                  <span className="starter-icon flex h-10 w-10 shrink-0 items-center justify-center rounded-[14px]">
                    <Icon className="h-[18px] w-[18px]" />
                  </span>
                  <div className="min-w-0">
                    <div className="text-[13px] font-semibold text-ink">{item.title}</div>
                    <div className="mt-0.5 text-xs leading-relaxed text-muted">{item.text}</div>
                  </div>
                </div>
              );
            })}
          </div>

          <div
            className="soft-enter mt-7 flex items-center gap-2 text-[11px] text-subtle"
            style={{ "--enter-delay": "460ms" } as React.CSSProperties}
          >
            <ShieldCheck className="h-3.5 w-3.5 text-accent" />
            AOSTA HIS · Read-only by design
          </div>
        </section>

        {/* Access card */}
        <section
          className="soft-enter mx-auto w-full max-w-md"
          style={{ "--enter-delay": "120ms" } as React.CSSProperties}
        >
          <div className="mb-6 flex items-center gap-3 lg:hidden">
            <div className="brand-tile flex h-10 w-10 items-center justify-center rounded-[15px]">
              <MelmaMark size={23} />
            </div>
            <div>
              <div className="text-sm font-bold leading-none tracking-[-0.01em]">Melma AI</div>
              <div className="mt-1.5 text-[11px] leading-none text-subtle">Melma workspace</div>
            </div>
          </div>

          <div className="glass-panel relative overflow-hidden rounded-[32px] p-5 sm:p-7">
            <div className="pointer-events-none absolute -right-16 -top-24 h-56 w-56 rounded-full bg-accent/25 blur-3xl" />
            <div className="pointer-events-none absolute -bottom-24 -left-20 h-52 w-52 rounded-full bg-[#7c8cf8]/20 blur-3xl" />

            <div className="relative">
              <div className="mb-6 flex items-start justify-between gap-3">
                <div>
                  <h2 className="text-[23px] font-semibold tracking-[-0.025em] text-ink">
                    {isRegister ? "Join your care team" : "Welcome back"}
                  </h2>
                  <p className="mt-1.5 text-[13px] leading-relaxed text-muted">
                    {isRegister
                      ? "Create a staff account for secure hospital AI access."
                      : "Sign in to continue to your Melma workspace."}
                  </p>
                </div>
                <div className="liquid-orb hidden h-11 w-11 sm:grid">
                  <MelmaMark size={20} />
                </div>
              </div>

              <div className="relative mb-5 flex gap-1 rounded-[18px] bg-sidebar/75 p-1 ring-1 ring-line/70 backdrop-blur-xl">
                <span
                  aria-hidden="true"
                  className={`absolute inset-y-1 left-1 w-[calc(50%-4px)] rounded-[14px] bg-surface shadow-[0_6px_18px_-8px_rgba(15,53,78,.35),inset_0_1px_0_rgba(255,255,255,.9)] transition-transform duration-500 [transition-timing-function:cubic-bezier(.22,1,.36,1)] ${
                    isRegister ? "translate-x-full" : "translate-x-0"
                  }`}
                />
                <button
                  type="button"
                  onClick={() => {
                    setMode("login");
                    setServerError(null);
                  }}
                  className={`relative z-10 flex-1 rounded-[14px] py-2 text-[13px] font-semibold transition-colors duration-300 ${
                    !isRegister ? "text-ink" : "text-muted hover:text-ink"
                  }`}
                >
                  Sign in
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setMode("register");
                    setServerError(null);
                  }}
                  className={`relative z-10 flex-1 rounded-[14px] py-2 text-[13px] font-semibold transition-colors duration-300 ${
                    isRegister ? "text-ink" : "text-muted hover:text-ink"
                  }`}
                >
                  Register staff
                </button>
              </div>

              {serverError && (
                <div className="fade-enter mb-4 rounded-2xl border border-red-400/30 bg-red-500/10 px-3.5 py-2.5 text-xs font-medium text-red-700 dark:text-red-300">
                  {serverError}
                </div>
              )}

              {!isRegister ? (
                <form key="login" onSubmit={loginForm.handleSubmit(onLogin)} className="fade-enter space-y-4" noValidate>
                  <div className="space-y-1.5">
                    <label className="ml-1 text-xs font-semibold text-muted" htmlFor="identifier">
                      Username or email
                    </label>
                    <Input
                      id="identifier"
                      placeholder="admin"
                      autoComplete="username"
                      className="h-11 rounded-[16px]"
                      {...loginForm.register("identifier")}
                    />
                    {loginForm.formState.errors.identifier && (
                      <p className={FIELD_ERROR}>{loginForm.formState.errors.identifier.message}</p>
                    )}
                  </div>

                  <div className="space-y-1.5">
                    <label className="ml-1 text-xs font-semibold text-muted" htmlFor="password">
                      Password
                    </label>
                    <Input
                      id="password"
                      type="password"
                      autoComplete="current-password"
                      className="h-11 rounded-[16px]"
                      {...loginForm.register("password")}
                    />
                    {loginForm.formState.errors.password && (
                      <p className={FIELD_ERROR}>{loginForm.formState.errors.password.message}</p>
                    )}
                  </div>

                  <Button
                    type="submit"
                    className="mt-1 h-11 w-full rounded-[16px] text-sm"
                    disabled={loginForm.formState.isSubmitting}
                  >
                    {loginForm.formState.isSubmitting ? (
                      <Loader2 className="h-4 w-4 animate-spin" />
                    ) : (
                      <Lock className="h-4 w-4" />
                    )}
                    {loginForm.formState.isSubmitting ? "Signing in..." : "Sign in"}
                  </Button>
                </form>
              ) : (
                <form
                  key="register"
                  onSubmit={registerForm.handleSubmit(onRegister)}
                  className="fade-enter space-y-3.5"
                  noValidate
                >
                  <div className="space-y-1.5">
                    <label className="ml-1 text-xs font-semibold text-muted" htmlFor="full_name">
                      Full name
                    </label>
                    <Input
                      id="full_name"
                      placeholder="Dr. Asha Menon"
                      autoComplete="name"
                      className="h-11 rounded-[16px]"
                      {...registerForm.register("full_name")}
                    />
                    {registerForm.formState.errors.full_name && (
                      <p className={FIELD_ERROR}>{registerForm.formState.errors.full_name.message}</p>
                    )}
                  </div>
                  <div className="grid grid-cols-2 gap-3">
                    <div className="space-y-1.5">
                      <label className="ml-1 text-xs font-semibold text-muted" htmlFor="username">
                        Username
                      </label>
                      <Input
                        id="username"
                        autoComplete="username"
                        className="h-11 rounded-[16px]"
                        {...registerForm.register("username")}
                      />
                      {registerForm.formState.errors.username && (
                        <p className={FIELD_ERROR}>{registerForm.formState.errors.username.message}</p>
                      )}
                    </div>
                    <div className="space-y-1.5">
                      <label className="ml-1 text-xs font-semibold text-muted" htmlFor="dept">
                        Department
                      </label>
                      <Input
                        id="dept"
                        placeholder="Optional"
                        className="h-11 rounded-[16px]"
                        {...registerForm.register("department_name")}
                      />
                    </div>
                  </div>
                  <div className="space-y-1.5">
                    <label className="ml-1 text-xs font-semibold text-muted" htmlFor="email">
                      Email
                    </label>
                    <Input
                      id="email"
                      type="email"
                      autoComplete="email"
                      placeholder="name@hospital.org"
                      className="h-11 rounded-[16px]"
                      {...registerForm.register("email")}
                    />
                    {registerForm.formState.errors.email && (
                      <p className={FIELD_ERROR}>{registerForm.formState.errors.email.message}</p>
                    )}
                  </div>
                  <div className="space-y-1.5">
                    <label className="ml-1 text-xs font-semibold text-muted" htmlFor="reg_pw">
                      Password
                    </label>
                    <Input
                      id="reg_pw"
                      type="password"
                      autoComplete="new-password"
                      placeholder="At least 8 characters"
                      className="h-11 rounded-[16px]"
                      {...registerForm.register("password")}
                    />
                    {registerForm.formState.errors.password && (
                      <p className={FIELD_ERROR}>{registerForm.formState.errors.password.message}</p>
                    )}
                  </div>
                  <Button
                    type="submit"
                    className="mt-1 h-11 w-full rounded-[16px] text-sm"
                    disabled={registerForm.formState.isSubmitting}
                  >
                    {registerForm.formState.isSubmitting ? (
                      <Loader2 className="h-4 w-4 animate-spin" />
                    ) : (
                      <Sparkles className="h-4 w-4" />
                    )}
                    {registerForm.formState.isSubmitting ? "Creating account..." : "Create staff account"}
                  </Button>
                </form>
              )}

              <div className="mt-5 flex items-center justify-center gap-2 border-t border-line/70 pt-4 text-center text-[11px] leading-relaxed text-subtle">
                <ShieldCheck className="h-3.5 w-3.5 shrink-0 text-accent" />
                <span>Role-based access control and read-only HIS audit logging enabled</span>
              </div>
            </div>
          </div>
        </section>
      </div>
    </div>
  );
}
