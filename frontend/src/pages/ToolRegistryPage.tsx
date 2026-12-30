import React, { useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  CheckCircle2,
  Clock,
  Lock,
  RefreshCw,
  Search,
  ShieldAlert,
  Wrench,
} from "lucide-react";
import { apiFetch } from "../lib/api";
import { Badge, Button, Card, Input } from "../components/ui/primitives";
import { formatTimeShort } from "../lib/utils";

interface ToolItem {
  tool_name: string;
  category: string;
  description: string;
  enabled: boolean;
  implementation_status: "implemented" | "needs_configuration" | "unsupported" | "disabled" | string;
  required_roles: string[];
  timeout_secs: number;
  audit_phi: boolean;
  requires_approval: boolean;
  status_note?: string | null;
}

interface ToolsResponse {
  status_counts: Record<string, number>;
  total: number;
  tools: ToolItem[];
}

interface ToolHistoryItem {
  id: string;
  tool_name: string;
  status: string;
  duration_ms?: number | null;
  error_code?: string | null;
  error_message?: string | null;
  created_at: string;
}

function statusBadgeTone(status: string): "success" | "warn" | "danger" | "neutral" {
  if (status === "implemented") return "success";
  if (status === "needs_configuration") return "warn";
  if (status === "unsupported") return "neutral";
  if (status === "disabled") return "danger";
  return "neutral";
}

function statusLabel(status: string): string {
  if (status === "needs_configuration") return "Needs config";
  if (status === "implemented") return "Implemented";
  if (status === "unsupported") return "Unsupported";
  if (status === "disabled") return "Disabled";
  return status;
}

export function ToolRegistryPage() {
  const queryClient = useQueryClient();
  const [search, setSearch] = useState("");
  const [category, setCategory] = useState("");
  const [statusFilter, setStatusFilter] = useState("");
  const [busyTool, setBusyTool] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);

  const allToolsQuery = useQuery({
    queryKey: ["tool-registry-all"],
    queryFn: () => apiFetch<ToolsResponse>("/api/v1/tools"),
  });

  const historyQuery = useQuery({
    queryKey: ["tool-registry-history"],
    queryFn: () => apiFetch<ToolHistoryItem[]>("/api/v1/tools/history"),
    refetchInterval: 15000,
  });

  const categories = useMemo(() => {
    const set = new Set<string>();
    for (const t of allToolsQuery.data?.tools || []) {
      set.add(t.category);
    }
    return Array.from(set).sort();
  }, [allToolsQuery.data]);

  const filteredTools = useMemo(() => {
    const q = search.trim().toLowerCase();
    return (allToolsQuery.data?.tools || []).filter((t) => {
      if (category && t.category !== category) return false;
      if (statusFilter && t.implementation_status !== statusFilter) return false;
      if (q) {
        const hay = `${t.tool_name} ${t.category} ${t.description} ${t.status_note || ""}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }, [allToolsQuery.data, category, statusFilter, search]);

  const counts = allToolsQuery.data?.status_counts || {};

  const toggleTool = async (tool: ToolItem) => {
    if (tool.implementation_status !== "implemented") return;
    setActionError(null);
    setBusyTool(tool.tool_name);
    try {
      await apiFetch(`/api/v1/tools/${encodeURIComponent(tool.tool_name)}`, {
        method: "PATCH",
        body: JSON.stringify({ enabled: !tool.enabled }),
      });
      await queryClient.invalidateQueries({ queryKey: ["tool-registry-all"] });
    } catch (err: any) {
      setActionError(err?.message || `Failed to update ${tool.tool_name}.`);
    } finally {
      setBusyTool(null);
    }
  };

  return (
    <div className="h-full overflow-y-auto px-4 py-6 sm:px-6">
      <div className="mx-auto max-w-6xl space-y-6">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="flex items-center gap-2 text-xl font-semibold tracking-tight">
              <Wrench className="h-5 w-5 text-accent" />
              Tool Registry & Execution Monitor
            </h2>
            <p className="mt-1 text-xs text-muted">
              Central catalog governing Melma&apos;s authorized backend tools across FreeAI, Groq, and Gemini. Non-implemented tools remain locked off.
            </p>
          </div>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => {
              queryClient.invalidateQueries({ queryKey: ["tool-registry-all"] });
              queryClient.invalidateQueries({ queryKey: ["tool-registry-history"] });
            }}
          >
            <RefreshCw className="h-3.5 w-3.5" />
            Refresh
          </Button>
        </div>

        {/* Status Summary Cards */}
        <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
          <Card className="p-3.5">
            <div className="flex items-center justify-between text-xs text-subtle">
              <span>Implemented</span>
              <CheckCircle2 className="h-4 w-4 text-emerald-600 dark:text-emerald-400" />
            </div>
            <div className="mt-1.5 text-2xl font-semibold tabular-nums">
              {counts.implemented ?? 0}
            </div>
          </Card>
          <Card className="p-3.5">
            <div className="flex items-center justify-between text-xs text-subtle">
              <span>Needs configuration</span>
              <AlertTriangle className="h-4 w-4 text-amber-600 dark:text-amber-400" />
            </div>
            <div className="mt-1.5 text-2xl font-semibold tabular-nums">
              {counts.needs_configuration ?? 0}
            </div>
          </Card>
          <Card className="p-3.5">
            <div className="flex items-center justify-between text-xs text-subtle">
              <span>Unsupported</span>
              <Lock className="h-4 w-4 text-muted" />
            </div>
            <div className="mt-1.5 text-2xl font-semibold tabular-nums">
              {counts.unsupported ?? 0}
            </div>
          </Card>
          <Card className="p-3.5">
            <div className="flex items-center justify-between text-xs text-subtle">
              <span>Disabled by policy</span>
              <ShieldAlert className="h-4 w-4 text-red-600 dark:text-red-400" />
            </div>
            <div className="mt-1.5 text-2xl font-semibold tabular-nums">
              {counts.disabled ?? 0}
            </div>
          </Card>
        </div>

        {actionError && (
          <div className="rounded-lg border border-red-300 bg-red-50 px-3 py-2 text-xs text-red-700 dark:border-red-900 dark:bg-red-950/50 dark:text-red-300">
            {actionError}
          </div>
        )}

        {/* Filter Bar */}
        <Card className="p-3">
          <div className="grid gap-2.5 sm:grid-cols-[1fr_180px_180px]">
            <div className="relative">
              <Search className="pointer-events-none absolute left-3 top-2.5 h-4 w-4 text-subtle" />
              <Input
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder="Search tool name, category, or description..."
                className="pl-9"
              />
            </div>
            <select
              value={category}
              onChange={(e) => setCategory(e.target.value)}
              aria-label="Filter by category"
              className="h-9 rounded-lg border border-linestrong bg-surface px-2.5 text-xs text-ink"
            >
              <option value="">All categories ({categories.length})</option>
              {categories.map((c) => (
                <option key={c} value={c}>{c}</option>
              ))}
            </select>
            <select
              value={statusFilter}
              onChange={(e) => setStatusFilter(e.target.value)}
              aria-label="Filter by implementation status"
              className="h-9 rounded-lg border border-linestrong bg-surface px-2.5 text-xs text-ink"
            >
              <option value="">All statuses ({allToolsQuery.data?.total ?? 0})</option>
              <option value="implemented">Implemented</option>
              <option value="needs_configuration">Needs config</option>
              <option value="unsupported">Unsupported</option>
              <option value="disabled">Disabled</option>
            </select>
          </div>
        </Card>

        {/* Tool Table */}
        <Card className="overflow-hidden">
          <div className="flex items-center justify-between border-b border-line px-4 py-2.5 text-xs font-semibold text-muted">
            <span>Registered Tools</span>
            <span className="tabular-nums">{filteredTools.length} shown</span>
          </div>
          {allToolsQuery.isLoading ? (
            <div className="p-6 text-center text-xs text-subtle">Loading tool registry...</div>
          ) : filteredTools.length === 0 ? (
            <div className="p-6 text-center text-xs text-subtle">No tools match your current filters.</div>
          ) : (
            <div className="max-h-[520px] overflow-auto">
              <table className="w-full border-collapse text-left text-xs">
                <thead className="sticky top-0 z-10 border-b border-line bg-surface text-subtle">
                  <tr>
                    <th className="py-2 pl-4 pr-3 font-medium">Tool</th>
                    <th className="py-2 pr-3 font-medium">Category</th>
                    <th className="py-2 pr-3 font-medium">Status</th>
                    <th className="py-2 pr-3 font-medium">Roles & Controls</th>
                    <th className="py-2 pr-3 font-medium">Timeout</th>
                    <th className="py-2 pr-4 text-right font-medium">Enabled</th>
                  </tr>
                </thead>
                <tbody>
                  {filteredTools.map((t) => {
                    const canToggle = t.implementation_status === "implemented";
                    const isBusy = busyTool === t.tool_name;
                    return (
                      <tr key={t.tool_name} className="border-b border-line/60 last:border-b-0 hover:bg-hover/40">
                        <td className="py-2.5 pl-4 pr-3 align-top">
                          <div className="font-mono text-[11.5px] font-semibold text-ink">
                            {t.tool_name}
                          </div>
                          <div className="mt-0.5 max-w-md text-[11px] leading-snug text-muted">
                            {t.description}
                          </div>
                          {t.status_note && (
                            <div className="mt-1 text-[10.5px] text-amber-700 dark:text-amber-300">
                              {t.status_note}
                            </div>
                          )}
                        </td>
                        <td className="py-2.5 pr-3 align-top whitespace-nowrap text-muted">
                          {t.category}
                        </td>
                        <td className="py-2.5 pr-3 align-top">
                          <Badge tone={statusBadgeTone(t.implementation_status)}>
                            {statusLabel(t.implementation_status)}
                          </Badge>
                        </td>
                        <td className="py-2.5 pr-3 align-top">
                          <div className="flex max-w-[220px] flex-wrap gap-1">
                            {(t.required_roles || []).map((r) => (
                              <Badge key={r} tone="neutral">{r}</Badge>
                            ))}
                            {t.audit_phi && <Badge tone="warn">PHI Audit</Badge>}
                            {t.requires_approval && <Badge tone="danger">Approval</Badge>}
                          </div>
                        </td>
                        <td className="py-2.5 pr-3 align-top tabular-nums whitespace-nowrap text-subtle">
                          {t.timeout_secs}s
                        </td>
                        <td className="py-2.5 pr-4 align-top text-right">
                          <button
                            type="button"
                            role="switch"
                            aria-checked={t.enabled}
                            aria-label={`Toggle ${t.tool_name}`}
                            disabled={!canToggle || isBusy}
                            onClick={() => toggleTool(t)}
                            title={canToggle ? (t.enabled ? "Disable tool" : "Enable tool") : `Locked: ${statusLabel(t.implementation_status)}`}
                            className={`relative inline-flex h-5 w-9 shrink-0 items-center rounded-full border transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent disabled:cursor-not-allowed disabled:opacity-40 ${
                              t.enabled
                                ? "border-accent bg-accent"
                                : "border-linestrong bg-hover"
                            }`}
                          >
                            <span
                              className={`inline-block h-3.5 w-3.5 transform rounded-full bg-white shadow transition-transform ${
                                t.enabled ? "translate-x-4" : "translate-x-0.5"
                              }`}
                            />
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </Card>

        {/* Recent Tool Execution History */}
        <Card className="p-4 space-y-3">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2 text-sm font-semibold">
              <Clock className="h-4 w-4 text-accent" />
              Recent Tool Execution History
            </div>
            <span className="text-[11px] text-subtle">Last 100 calls · auto-refresh 15s</span>
          </div>
          {(historyQuery.data || []).length === 0 ? (
            <p className="text-xs text-subtle">No tool executions recorded yet.</p>
          ) : (
            <div className="max-h-80 overflow-auto">
              <table className="w-full border-collapse text-left text-xs">
                <thead className="sticky top-0 border-b border-line bg-surface text-subtle">
                  <tr>
                    <th className="py-1.5 pr-3 font-medium">Tool</th>
                    <th className="py-1.5 pr-3 font-medium">Status</th>
                    <th className="py-1.5 pr-3 font-medium">Latency</th>
                    <th className="py-1.5 pr-3 font-medium">Error</th>
                    <th className="py-1.5 font-medium">Time</th>
                  </tr>
                </thead>
                <tbody>
                  {(historyQuery.data || []).map((h) => (
                    <tr key={h.id} className="border-b border-line/60 last:border-b-0">
                      <td className="py-1.5 pr-3 font-mono text-[11px] font-medium text-ink">
                        {h.tool_name}
                      </td>
                      <td className="py-1.5 pr-3">
                        <Badge tone={h.status === "ok" || h.status === "success" ? "success" : "danger"}>
                          {h.status}
                        </Badge>
                      </td>
                      <td className="py-1.5 pr-3 tabular-nums text-muted">
                        {typeof h.duration_ms === "number" ? `${h.duration_ms} ms` : "—"}
                      </td>
                      <td className="py-1.5 pr-3 max-w-xs truncate text-[11px] text-red-600 dark:text-red-300">
                        {h.error_code ? `${h.error_code}: ${h.error_message || ""}` : "—"}
                      </td>
                      <td className="py-1.5 whitespace-nowrap text-subtle">
                        {formatTimeShort(h.created_at)}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </Card>
      </div>
    </div>
  );
}
