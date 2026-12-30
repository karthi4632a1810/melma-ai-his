import React from "react";
import { cn } from "../../lib/utils";

export function Button({
  className,
  variant = "primary",
  size = "md",
  ...props
}: React.ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: "primary" | "secondary" | "ghost" | "danger";
  size?: "sm" | "md" | "icon";
}) {
  return (
    <button
      className={cn(
        "inline-flex select-none items-center justify-center gap-2 whitespace-nowrap rounded-2xl font-semibold tracking-[-0.01em] transition-all duration-300 focus-visible:outline-none focus-visible:ring-4 focus-visible:ring-accent/25 active:scale-[0.97] disabled:pointer-events-none disabled:opacity-45",
        variant === "primary" && "btn-liquid focus-visible:ring-accent/35",
        variant === "secondary" &&
          "glass-soft text-ink hover:-translate-y-px hover:border-accent/35 hover:text-accent",
        variant === "ghost" && "bg-transparent text-muted hover:bg-hover hover:text-ink",
        variant === "danger" && "bg-red-600 text-white shadow-[0_10px_22px_-12px_rgba(220,38,38,.7)] hover:bg-red-700",
        size === "sm" && "h-8 rounded-xl px-3 text-xs",
        size === "md" && "h-10 px-4 text-sm",
        size === "icon" && "h-10 w-10 rounded-2xl p-0",
        className
      )}
      {...props}
    />
  );
}

export const Input = React.forwardRef<
  HTMLInputElement,
  React.InputHTMLAttributes<HTMLInputElement>
>(({ className, ...props }, ref) => {
  return (
    <input
      ref={ref}
      className={cn(
        "h-10 w-full rounded-2xl border border-linestrong bg-surface/70 px-3.5 text-sm text-ink shadow-[inset_0_1px_0_var(--glass-inset)] backdrop-blur-xl transition-all duration-300 placeholder:text-subtle hover:border-accent/35 focus:border-accent focus:bg-surface focus:outline-none focus:ring-4 focus:ring-accent/15",
        className
      )}
      {...props}
    />
  );
});
Input.displayName = "Input";

export function Badge({
  className,
  tone = "neutral",
  children,
}: {
  className?: string;
  tone?: "neutral" | "accent" | "success" | "warn" | "danger";
  children: React.ReactNode;
}) {
  return (
    <span
      className={cn(
        "inline-flex items-center gap-1 whitespace-nowrap rounded-full px-2.5 py-[3px] text-[11px] font-semibold leading-none tracking-[0.01em] ring-1 ring-inset backdrop-blur-sm",
        tone === "neutral" && "bg-hover text-muted ring-line",
        tone === "accent" && "bg-accent-soft text-accent ring-accent/20",
        tone === "success" && "bg-emerald-500/12 text-emerald-700 ring-emerald-500/20 dark:text-emerald-300",
        tone === "warn" && "bg-amber-500/14 text-amber-800 ring-amber-500/25 dark:text-amber-300",
        tone === "danger" && "bg-red-500/12 text-red-700 ring-red-500/20 dark:text-red-300",
        className
      )}
    >
      {children}
    </span>
  );
}

export function Card({ className, children }: { className?: string; children: React.ReactNode }) {
  return <div className={cn("glass-soft rounded-[24px]", className)}>{children}</div>;
}
