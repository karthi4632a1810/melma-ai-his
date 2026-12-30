import React, { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Activity, Search } from "lucide-react";
import { apiFetch } from "../lib/api";
import { todayIstIso } from "../lib/utils";
import { Badge, Button, Card, Input } from "../components/ui/primitives";
import { StructuredHospitalCard } from "../components/PatientCards";

export function PatientExplorerPage() {
  const today = todayIstIso();
  const [patType, setPatType] = useState<"original" | "all" | "zpatient">("original");
  const [query, setQuery] = useState("");
  const [submittedQuery, setSubmittedQuery] = useState("");
  const [selectedUhid, setSelectedUhid] = useState<string | null>(null);

  const opStatsQuery = useQuery({
    queryKey: ["op-stats", today, patType],
    queryFn: () => apiFetch<any>(`/api/v1/op/statistics?from=${today}&to=${today}&patient_type=${patType}`),
  });

  const ipCensusQuery = useQuery({
    queryKey: ["ip-census", today, patType],
    queryFn: () => apiFetch<any>(`/api/v1/ip/census?from=${today}&to=${today}&patient_type=${patType}`),
  });

  const searchQuery = useQuery({
    queryKey: ["patient-search", submittedQuery],
    queryFn: () => apiFetch<{ matches: any[] }>(`/api/v1/patients/search?q=${encodeURIComponent(submittedQuery)}`),
    enabled: submittedQuery.length >= 2,
  });

  const profileQuery = useQuery({
    queryKey: ["patient-profile", selectedUhid],
    queryFn: () => apiFetch<any>(`/api/v1/patients/${encodeURIComponent(selectedUhid!)}`),
    enabled: Boolean(selectedUhid),
  });

  return (
    <div className="h-full overflow-y-auto px-4 py-6 sm:px-6">
      <div className="mx-auto max-w-5xl space-y-6">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-xl font-semibold">Live Hospital Census & Patient Explorer</h2>
            <p className="text-xs text-muted">
              Authoritative read-only AOSTA HIS snapshot for {today} (IST)
            </p>
          </div>
          <div className="flex gap-1 rounded-lg bg-sidebar p-1 text-xs">
            {(["original", "all", "zpatient"] as const).map((t) => (
              <button
                key={t}
                type="button"
                onClick={() => setPatType(t)}
                className={`rounded-md px-3 py-1.5 font-medium capitalize ${
                  patType === t ? "bg-surface text-ink shadow-sm" : "text-muted hover:text-ink"
                }`}
              >
                {t === "zpatient" ? "ZPATIENT (62)" : t}
              </button>
            ))}
          </div>
        </div>

        <div className="grid gap-4 md:grid-cols-2">
          <Card className="p-4 space-y-3">
            <div className="flex items-center justify-between">
              <span className="text-sm font-semibold">OP Statistics Today</span>
              <Badge tone="accent">OPStatisticsView</Badge>
            </div>
            {opStatsQuery.isLoading ? (
              <div className="text-xs text-subtle">Loading live OP counts...</div>
            ) : opStatsQuery.data ? (
              <div className="grid grid-cols-2 gap-2.5 text-xs">
                <div className="rounded-lg bg-canvas p-3">
                  <div className="text-subtle">Original OP</div>
                  <div className="text-2xl font-semibold tabular-nums">{opStatsQuery.data.original_visits}</div>
                  <div className="text-[11px] text-muted">New {opStatsQuery.data.original_new} / Review {opStatsQuery.data.original_review}</div>
                </div>
                <div className="rounded-lg bg-canvas p-3">
                  <div className="text-subtle">ZPATIENT (62)</div>
                  <div className="text-2xl font-semibold tabular-nums">{opStatsQuery.data.zpatient_visits}</div>
                  <div className="text-[11px] text-muted">Grand total {opStatsQuery.data.total_visits}</div>
                </div>
              </div>
            ) : (
              <div className="text-xs text-red-600">Could not load OP statistics.</div>
            )}
          </Card>

          <Card className="p-4 space-y-3">
            <div className="flex items-center justify-between">
              <span className="text-sm font-semibold">IP Daily Census</span>
              <Badge tone={ipCensusQuery.data?.totals?.accounting_verified ? "success" : "neutral"}>
                O + A − D = Active
              </Badge>
            </div>
            {ipCensusQuery.isLoading ? (
              <div className="text-xs text-subtle">Loading live IP census...</div>
            ) : ipCensusQuery.data ? (
              <div className="grid grid-cols-4 gap-2 text-xs">
                <div className="rounded-lg bg-canvas p-2.5">
                  <div className="text-subtle">Opening</div>
                  <div className="text-lg font-semibold tabular-nums">{ipCensusQuery.data.totals.opening}</div>
                </div>
                <div className="rounded-lg bg-canvas p-2.5">
                  <div className="text-subtle">Adm</div>
                  <div className="text-lg font-semibold tabular-nums">{ipCensusQuery.data.totals.adm_total}</div>
                </div>
                <div className="rounded-lg bg-canvas p-2.5">
                  <div className="text-subtle">Dis</div>
                  <div className="text-lg font-semibold tabular-nums">{ipCensusQuery.data.totals.dis_total}</div>
                </div>
                <div className="rounded-lg bg-accent-soft p-2.5">
                  <div className="text-accent">Active</div>
                  <div className="text-lg font-semibold tabular-nums text-accent">{ipCensusQuery.data.totals.active_current}</div>
                </div>
              </div>
            ) : (
              <div className="text-xs text-red-600">Could not load IP census.</div>
            )}
          </Card>
        </div>

        <Card className="p-4 space-y-4">
          <div className="flex items-center gap-2 text-sm font-semibold">
            <Activity className="h-4 w-4 text-accent" />
            Search patient by Name, UHID, or IP Number
          </div>
          <form
            onSubmit={(e) => {
              e.preventDefault();
              setSubmittedQuery(query.trim());
              setSelectedUhid(null);
            }}
            className="flex gap-2"
          >
            <Input
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              placeholder="e.g. UHID, IP number, or patient name"
            />
            <Button type="submit" disabled={query.trim().length < 2}>
              <Search className="h-4 w-4" />
              Search
            </Button>
          </form>

          {searchQuery.isLoading && <div className="text-xs text-subtle">Searching HIS...</div>}
          {searchQuery.error && (
            <div className="text-xs text-red-600">{(searchQuery.error as Error).message}</div>
          )}

          {searchQuery.data && (
            <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
              {searchQuery.data.matches.map((m) => (
                <button
                  key={m.uhid}
                  type="button"
                  onClick={() => setSelectedUhid(m.uhid)}
                  className={`flex flex-col items-start gap-1 rounded-lg border p-3 text-left text-xs transition-colors ${
                    selectedUhid === m.uhid
                      ? "border-accent bg-accent-soft/60"
                      : "border-line bg-canvas hover:border-linestrong"
                  }`}
                >
                  <div className="font-semibold text-ink">{m.patient_name}</div>
                  <div className="font-mono text-[11px] text-muted">UHID: {m.uhid}</div>
                  <div className="flex flex-wrap gap-1 pt-0.5">
                    <Badge tone={m.currently_admitted ? "accent" : "neutral"}>
                      {m.currently_admitted ? "Admitted" : "Not admitted"}
                    </Badge>
                    <Badge>{m.classification}</Badge>
                  </div>
                </button>
              ))}
            </div>
          )}

          {profileQuery.data && (
            <StructuredHospitalCard
              card={{ type: "patient_profile", title: profileQuery.data.patient_name, data: profileQuery.data }}
            />
          )}
        </Card>
      </div>
    </div>
  );
}
