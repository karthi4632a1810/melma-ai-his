import React from "react";
import { CheckCircle2, Loader2, ShieldAlert, XCircle } from "lucide-react";

export interface ToolTraceItem {
  tool_call_id: string;
  tool_name: string;
  label: string;
  status: "running" | "ok" | "denied" | "error" | "timeout";
  duration_ms?: number;
}

export function ToolTrace({ items }: { items: ToolTraceItem[] }) {
  if (!items.length) return null;
  return (
    <div className="flex flex-wrap gap-2" aria-label="Data retrieval steps">
      {items.map((item, idx) => (
        <span
          key={item.tool_call_id}
          style={{ "--enter-delay": `${idx * 70}ms` } as React.CSSProperties}
          className={`soft-enter inline-flex items-center gap-1.5 rounded-full border px-3 py-1.5 text-[11.5px] font-medium backdrop-blur-md ${
            item.status === "running"
              ? "border-accent/25 bg-accent-soft/75 text-ink shadow-[0_0_0_3px_color-mix(in_srgb,var(--accent)_8%,transparent)]"
              : item.status === "ok"
                ? "border-emerald-500/15 bg-emerald-500/[0.07] text-muted"
                : item.status === "denied"
                  ? "border-amber-500/20 bg-amber-500/10 text-amber-800 dark:text-amber-300"
                  : "border-red-500/20 bg-red-500/[0.08] text-red-700 dark:text-red-300"
          }`}
        >
          {item.status === "running" && <Loader2 className="h-3 w-3 animate-spin text-accent" />}
          {item.status === "ok" && (
            <CheckCircle2 className="h-3 w-3 text-emerald-600 dark:text-emerald-400" />
          )}
          {item.status === "denied" && <ShieldAlert className="h-3 w-3 text-amber-600 dark:text-amber-400" />}
          {(item.status === "error" || item.status === "timeout") && (
            <XCircle className="h-3 w-3 text-red-600 dark:text-red-400" />
          )}
          <span className="min-w-0">{item.label}</span>
          {typeof item.duration_ms === "number" && (
            <span className="shrink-0 whitespace-nowrap rounded-full bg-black/[0.045] px-1.5 py-0.5 text-[10px] tabular-nums text-subtle dark:bg-white/[0.07]">
              {item.duration_ms} ms
            </span>
          )}
        </span>
      ))}
    </div>
  );
}
