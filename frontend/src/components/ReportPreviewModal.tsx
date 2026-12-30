import React, { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import {
  Database,
  Download,
  FileCode2,
  FileSpreadsheet,
  FileText,
  FlaskConical,
  Loader2,
  RefreshCw,
  Table2,
  X,
} from "lucide-react";
import { apiFetch, downloadExportFile } from "../lib/api";
import { Badge, Button } from "./ui/primitives";
import { cn } from "../lib/utils";

export interface ReportPreviewTarget {
  kind: "lab" | "discharge";
  id: string;
  isCulture?: boolean;
  uhid?: string;
  ipNo?: string;
  patientName?: string;
  title?: string;
}

interface StoredReportResponse {
  report_id: string;
  report_kind: "lab" | "discharge";
  order_id?: string;
  ip_id?: string;
  title: string;
  cached: boolean;
  storage_backend: string;
  sha256_hex: string;
  size_bytes: number;
  updated_at: string;
  preview_pdf_url: string;
  preview_html_url: string;
  download_base_url: string;
  formats: string[];
  payload: any;
}

const FORMAT_LABELS: { key: string; label: string; icon: any }[] = [
  { key: "pdf", label: "PDF", icon: FileText },
  { key: "docx", label: "Word", icon: FileText },
  { key: "xlsx", label: "Excel", icon: FileSpreadsheet },
  { key: "csv", label: "CSV", icon: Table2 },
  { key: "json", label: "JSON", icon: FileCode2 },
  { key: "txt", label: "TXT", icon: FileText },
  { key: "xml", label: "XML", icon: FileCode2 },
  { key: "html", label: "HTML", icon: FileCode2 },
];

export function ReportPreviewModal({
  target,
  onClose,
}: {
  target: ReportPreviewTarget | null;
  onClose: () => void;
}) {
  const [data, setData] = useState<StoredReportResponse | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [viewTab, setViewTab] = useState<"html" | "pdf" | "data">("html");
  const [busyFmt, setBusyFmt] = useState<string | null>(null);

  const loadReport = async (t: ReportPreviewTarget, refresh = false) => {
    setLoading(true);
    setError(null);
    try {
      const qs = new URLSearchParams();
      if (t.uhid) qs.set("uhid", t.uhid);
      if (t.ipNo) qs.set("ip_no", t.ipNo);
      if (t.patientName) qs.set("patient_name", t.patientName);
      if (t.kind === "lab" && t.isCulture) qs.set("is_culture", "true");
      if (refresh) qs.set("refresh", "true");
      const endpoint =
        t.kind === "lab"
          ? `/api/v1/reports/lab/${encodeURIComponent(t.id)}?${qs.toString()}`
          : `/api/v1/reports/discharge/${encodeURIComponent(t.id)}?${qs.toString()}`;
      const res = await apiFetch<StoredReportResponse>(endpoint);
      setData(res);
    } catch (err: any) {
      setError(err?.message || "Failed to fetch report into application storage.");
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (!target) {
      setData(null);
      setError(null);
      return;
    }
    setViewTab("html");
    void loadReport(target, false);
  }, [target?.kind, target?.id]);

  useEffect(() => {
    if (!target) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [target, onClose]);

  if (!target) return null;

  const handleDownload = async (fmt: string) => {
    if (!data) return;
    setBusyFmt(fmt);
    setError(null);
    try {
      const prefix = target.kind === "lab" ? `Lab_Report_${target.id}` : `Discharge_Summary_${target.id}`;
      await downloadExportFile(`${data.download_base_url}?format=${fmt}`, `${prefix}.${fmt}`);
    } catch (err: any) {
      setError(err?.message || `Failed downloading ${fmt.toUpperCase()}.`);
    } finally {
      setBusyFmt(null);
    }
  };

  const analytes: any[] = Array.isArray(data?.payload?.analytes) ? data!.payload.analytes : [];
  const ds = data?.payload?.discharge_summary;
  const sizeKb = data ? Math.max(0.1, data.size_bytes / 1024).toFixed(1) : null;

  return createPortal(
    <div
      className="fixed inset-0 z-[80] flex items-center justify-center p-2 sm:p-5"
      role="dialog"
      aria-modal="true"
      aria-label="Report preview"
    >
      <button
        type="button"
        aria-label="Close preview"
        onClick={onClose}
        className="fade-enter absolute inset-0 bg-[#04101a]/65 backdrop-blur-sm"
      />
      <div className="glass-panel relative z-10 flex h-[min(92vh,860px)] w-full max-w-5xl flex-col overflow-hidden rounded-[26px] border border-line/80 shadow-2xl">
        {/* Top bar */}
        <header className="flex flex-wrap items-center justify-between gap-2.5 border-b border-line/70 px-4 py-3 sm:px-5">
          <div className="flex min-w-0 items-center gap-2.5">
            <span className="starter-icon flex h-9 w-9 shrink-0 items-center justify-center rounded-[12px]">
              {target.kind === "lab" ? <FlaskConical className="h-4 w-4" /> : <FileText className="h-4 w-4" />}
            </span>
            <div className="min-w-0">
              <div className="truncate text-sm font-semibold text-ink">
                {data?.title || target.title || (target.kind === "lab" ? `Lab Report #${target.id}` : `Discharge Summary #${target.id}`)}
              </div>
              <div className="mt-0.5 flex flex-wrap items-center gap-1.5 text-[11px] text-subtle">
                <span className="inline-flex items-center gap-1 font-medium text-accent">
                  <Database className="h-3 w-3" />
                  MinIO S3 Vault
                </span>
                {sizeKb && <span>· {sizeKb} KB</span>}
                {data && (
                  <Badge tone={data.cached ? "neutral" : "success"}>
                    {data.cached ? "Cached in S3" : "Freshly stored"}
                  </Badge>
                )}
              </div>
            </div>
          </div>

          <div className="flex shrink-0 items-center gap-1.5">
            <Button
              size="sm"
              variant="secondary"
              disabled={loading}
              onClick={() => loadReport(target, true)}
              title="Re-fetch latest report from AOSTA HIS and update MinIO S3"
            >
              <RefreshCw className={cn("h-3.5 w-3.5", loading && "animate-spin")} />
              <span className="hidden sm:inline">Refresh</span>
            </Button>
            <button
              type="button"
              onClick={onClose}
              aria-label="Close"
              className="icon-button flex h-8 w-8 items-center justify-center rounded-full text-muted hover:bg-hover hover:text-ink"
            >
              <X className="h-4 w-4" />
            </button>
          </div>
        </header>

        {/* View tabs */}
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-line/60 bg-hover/25 px-4 py-2 sm:px-5">
          <div className="flex items-center gap-1">
            {([
              { id: "html", label: "Formatted Preview" },
              { id: "pdf", label: "PDF Preview" },
              { id: "data", label: "Structured Data" },
            ] as const).map((tab) => (
              <button
                key={tab.id}
                type="button"
                onClick={() => setViewTab(tab.id)}
                className={cn(
                  "rounded-full px-3 py-1.5 text-[11.5px] font-semibold transition-colors",
                  viewTab === tab.id
                    ? "bg-accent text-white shadow-sm"
                    : "text-muted hover:bg-hover hover:text-ink"
                )}
              >
                {tab.label}
              </button>
            ))}
          </div>
          {data?.sha256_hex && (
            <span className="hidden font-mono text-[10px] text-subtle md:inline">
              SHA-256: {data.sha256_hex.slice(0, 18)}…
            </span>
          )}
        </div>

        {/* Content body */}
        <div className="relative min-h-0 flex-1 overflow-hidden bg-canvas/50">
          {loading ? (
            <div className="flex h-full flex-col items-center justify-center gap-2.5 text-sm text-muted">
              <Loader2 className="h-6 w-6 animate-spin text-accent" />
              <span>Fetching from AOSTA HIS &amp; storing securely in MinIO S3…</span>
            </div>
          ) : error && !data ? (
            <div className="flex h-full flex-col items-center justify-center gap-3 p-6 text-center">
              <div className="text-sm font-semibold text-red-500">Could not load report</div>
              <p className="max-w-md text-xs text-muted">{error}</p>
              <Button size="sm" onClick={() => loadReport(target, true)}>
                Retry
              </Button>
            </div>
          ) : data && viewTab === "html" ? (
            <iframe
              key={`${data.report_id}-${data.updated_at}-html`}
              title="Report formatted preview"
              src={`${data.preview_html_url}&t=${encodeURIComponent(data.updated_at)}`}
              sandbox=""
              className="h-full w-full border-0 bg-white"
            />
          ) : data && viewTab === "pdf" ? (
            <iframe
              key={`${data.report_id}-${data.updated_at}-pdf`}
              title="Report PDF preview"
              src={`${data.preview_pdf_url}&t=${encodeURIComponent(data.updated_at)}`}
              className="h-full w-full border-0 bg-white"
            />
          ) : data && viewTab === "data" ? (
            <div className="scroll-area h-full overflow-y-auto p-4 sm:p-5">
              {target.kind === "lab" ? (
                analytes.length === 0 ? (
                  <p className="text-xs text-muted">No finalized analyte values recorded yet.</p>
                ) : (
                  <div className="overflow-x-auto rounded-xl border border-line bg-surface">
                    <table className="w-full border-collapse text-left text-xs">
                      <thead>
                        <tr className="border-b border-line bg-hover/40 text-subtle">
                          <th className="px-3 py-2 font-semibold">Section</th>
                          <th className="px-3 py-2 font-semibold">Test</th>
                          <th className="px-3 py-2 font-semibold">Result</th>
                          <th className="px-3 py-2 font-semibold">Reference</th>
                          <th className="px-3 py-2 font-semibold">Flag</th>
                          <th className="px-3 py-2 font-semibold">Date</th>
                        </tr>
                      </thead>
                      <tbody>
                        {analytes.map((a, idx) => (
                          <tr key={idx} className="border-b border-line/60 last:border-b-0">
                            <td className="px-3 py-2 text-muted">{a.section || "—"}</td>
                            <td className="px-3 py-2 font-medium text-ink">{a.test}</td>
                            <td className="px-3 py-2 font-mono tabular-nums">{a.value} {a.unit || ""}</td>
                            <td className="px-3 py-2 text-muted">{a.reference_range || "—"}</td>
                            <td className="px-3 py-2">
                              {a.flag === "high" ? (
                                <Badge tone="danger">H</Badge>
                              ) : a.flag === "low" ? (
                                <Badge tone="warn">L</Badge>
                              ) : a.flag === "normal" ? (
                                <Badge tone="success">Normal</Badge>
                              ) : (
                                "—"
                              )}
                            </td>
                            <td className="px-3 py-2 text-muted">{a.result_date || "—"}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )
              ) : ds ? (
                <div className="space-y-3 text-xs">
                  {[
                    ["Patient", `${ds.patient_name || "—"} (UHID: ${ds.reg_no || "—"})`],
                    ["IP Number", ds.ip_no || "—"],
                    ["Admission / Discharge", `${ds.admission_date || "—"} → ${ds.discharge_date || "—"}`],
                    ["Status", ds.is_signed ? "Signed" : "Draft / Unsigned"],
                    ["Final Diagnosis", ds.final_diagnosis || "Not available"],
                    ["Major Procedure", ds.major_procedure || "Not available"],
                    ["Medications", ds.medications || "Not available"],
                    ["Summary", ds.summary_text || "Not available"],
                  ].map(([k, v]) => (
                    <div key={k} className="rounded-xl border border-line bg-surface p-3">
                      <div className="text-[10px] font-bold uppercase tracking-wider text-accent">{k}</div>
                      <div className="mt-1 whitespace-pre-wrap text-ink">{v}</div>
                    </div>
                  ))}
                </div>
              ) : null}
            </div>
          ) : null}
        </div>

        {/* Multi-format download bar */}
        <footer className="flex flex-wrap items-center justify-between gap-2 border-t border-line/70 px-4 py-3 sm:px-5">
          <div className="flex items-center gap-1.5 text-[11px] font-semibold text-muted">
            <Download className="h-3.5 w-3.5 text-accent" />
            <span>Download as:</span>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {FORMAT_LABELS.map(({ key, label, icon: Icon }) => (
              <button
                key={key}
                type="button"
                disabled={!data || busyFmt !== null}
                onClick={() => handleDownload(key)}
                className="glass-chip inline-flex items-center gap-1 rounded-full px-2.5 py-1.5 text-[11px] font-semibold text-ink transition-colors hover:border-accent/50 hover:text-accent disabled:opacity-50"
              >
                {busyFmt === key ? (
                  <Loader2 className="h-3 w-3 animate-spin" />
                ) : (
                  <Icon className="h-3 w-3 text-accent" />
                )}
                {label}
              </button>
            ))}
          </div>
          {error && data && <span className="w-full text-[11px] text-red-500">{error}</span>}
        </footer>
      </div>
    </div>,
    document.body
  );
}
