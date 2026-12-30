import React from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { apiFetch } from "../lib/api";
import { Badge, Card } from "../components/ui/primitives";
import { formatTimeShort } from "../lib/utils";

export function AdminAuditPage() {
  const queryClient = useQueryClient();

  const usersQuery = useQuery({
    queryKey: ["admin-users"],
    queryFn: () => apiFetch<any[]>("/api/v1/admin/users"),
  });

  const auditQuery = useQuery({
    queryKey: ["admin-audit"],
    queryFn: () => apiFetch<any[]>("/api/v1/admin/audit-logs?limit=50"),
  });

  const usageQuery = useQuery({
    queryKey: ["admin-ai-usage"],
    queryFn: () => apiFetch<any[]>("/api/v1/admin/ai-usage?limit=50"),
  });

  const updateRole = async (id: string, role: string) => {
    await apiFetch(`/api/v1/admin/users/${id}`, {
      method: "PATCH",
      body: JSON.stringify({ role }),
    });
    queryClient.invalidateQueries({ queryKey: ["admin-users"] });
  };

  return (
    <div className="h-full overflow-y-auto px-4 py-6 sm:px-6">
      <div className="mx-auto max-w-6xl space-y-6">
        <h2 className="text-xl font-semibold">Administration, RBAC & Audit Logs</h2>

        <Card className="p-4 space-y-3">
          <div className="text-sm font-semibold">Staff accounts & RBAC roles</div>
          <div className="overflow-x-auto">
            <table className="w-full border-collapse text-left text-xs">
              <thead>
                <tr className="border-b border-line text-subtle">
                  <th className="py-2 pr-3">Name</th>
                  <th className="py-2 pr-3">Username</th>
                  <th className="py-2 pr-3">Role</th>
                  <th className="py-2 pr-3">Sensitive PHI</th>
                  <th className="py-2">Status</th>
                </tr>
              </thead>
              <tbody>
                {(usersQuery.data || []).map((u) => (
                  <tr key={u.id} className="border-b border-line/60 last:border-b-0">
                    <td className="py-2 pr-3 font-medium">{u.full_name}</td>
                    <td className="py-2 pr-3 font-mono text-muted">{u.username}</td>
                    <td className="py-2 pr-3">
                      <select
                        value={u.role}
                        onChange={(e) => updateRole(u.id, e.target.value)}
                        className="rounded border border-linestrong bg-canvas px-2 py-1 text-xs"
                      >
                        {["admin", "doctor", "nurse", "lab_tech", "front_office", "staff"].map((r) => (
                          <option key={r} value={r}>{r}</option>
                        ))}
                      </select>
                    </td>
                    <td className="py-2 pr-3"><Badge tone={u.can_view_sensitive_phi ? "warn" : "neutral"}>{u.can_view_sensitive_phi ? "Allowed" : "Masked"}</Badge></td>
                    <td className="py-2"><Badge tone={u.is_active ? "success" : "danger"}>{u.is_active ? "Active" : "Disabled"}</Badge></td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </Card>

        <div className="grid gap-4 lg:grid-cols-2">
          <Card className="p-4 space-y-2">
            <div className="text-sm font-semibold">Recent PHI & Security Audit Logs</div>
            <div className="max-h-96 overflow-y-auto space-y-1.5 text-xs">
              {(auditQuery.data || []).map((a) => (
                <div key={a.id} className="flex items-center justify-between gap-2 rounded-lg bg-canvas px-3 py-2">
                  <div className="min-w-0">
                    <div className="font-mono text-[11.5px] font-medium truncate">{a.action}</div>
                    <div className="text-[11px] text-subtle">
                      {a.actor_role || "system"} {a.patient_ref ? `· ref ${a.patient_ref}` : ""} · {formatTimeShort(a.created_at)}
                    </div>
                  </div>
                  <div className="flex items-center gap-1.5">
                    {a.phi_accessed && <Badge tone="warn">PHI</Badge>}
                    <Badge tone={a.outcome === "success" ? "success" : "danger"}>{a.outcome}</Badge>
                  </div>
                </div>
              ))}
            </div>
          </Card>

          <Card className="p-4 space-y-2">
            <div className="text-sm font-semibold">AI Usage & Failover Telemetry</div>
            <div className="max-h-96 overflow-y-auto space-y-1.5 text-xs">
              {(usageQuery.data || []).map((l) => (
                <div key={l.id} className="flex items-center justify-between gap-2 rounded-lg bg-canvas px-3 py-2">
                  <div>
                    <div className="font-medium">{l.provider_id} ({l.model_name})</div>
                    <div className="text-[11px] text-subtle">
                      {l.total_tokens} tokens · {l.tool_iterations} step(s) · {l.latency_ms}ms
                    </div>
                  </div>
                  {l.switched_from?.length > 0 && <Badge tone="warn">Fallback</Badge>}
                </div>
              ))}
            </div>
          </Card>
        </div>
      </div>
    </div>
  );
}
