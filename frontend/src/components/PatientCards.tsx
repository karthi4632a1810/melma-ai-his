import React, { useState } from "react";
import { BarChart3, Building2, Clock, Download, ExternalLink, FileSpreadsheet, FileText, FlaskConical, Loader2, Pill, Receipt, SlidersHorizontal, User } from "lucide-react";
import { Badge, Button, Card } from "./ui/primitives";
import { sanitizeHisHtml } from "../lib/sanitize";
import { downloadExportFile, generateCustomExport } from "../lib/api";
import { EXPORT_FORMATS, ExportModal, extractCardRows, type ExportFormat } from "./ExportModal";
import { ReportPreviewModal, type ReportPreviewTarget } from "./ReportPreviewModal";
import { MessageAttachmentList } from "./AttachmentChip";
import { GeneratedImageJobCard } from "./GeneratedImageJobCard";

function FlagBadge({ flag }: { flag?: string | null }) {
  if (!flag) return null;
  const f = flag.toLowerCase();
  if (f === "high") return <Badge tone="danger">H</Badge>;
  if (f === "low") return <Badge tone="warn">L</Badge>;
  if (f === "normal") return <Badge tone="success">Normal</Badge>;
  return <Badge>{flag}</Badge>;
}

export function StructuredHospitalCard({
  card,
  onQuickAsk,
}: {
  card: any;
  onQuickAsk?: (q: string) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const [customOpen, setCustomOpen] = useState(false);
  const [busyFmt, setBusyFmt] = useState<string | null>(null);
  const [exportErr, setExportErr] = useState<string | null>(null);
  const [reportTarget, setReportTarget] = useState<ReportPreviewTarget | null>(null);

  if (!card || !card.type) return null;

  // Live image generation job card emitted by Melma's unified generate_image tool.
  if (card.type === "generated_image_job" && card.data) {
    return (
      <GeneratedImageJobCard
        initialJob={card.data}
        resultNumber={card.resultNumber}
        compact
      />
    );
  }

  // Generated image card emitted by Melma's image_generate tool (supports full-screen preview).
  if (card.type === "generated_image" && card.data) {
    const d = card.data;
    return (
      <Card className="overflow-hidden border-accent/40 p-3">
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
          <div className="flex flex-wrap items-center gap-1.5 text-xs font-semibold text-ink">
            {card.resultNumber && <Badge tone="accent">#{card.resultNumber}</Badge>}
            <span>Generated image</span>
            {d.size && <Badge tone="neutral">{d.size}</Badge>}
          </div>
          {d.model && <span className="truncate text-[10.5px] text-subtle">{d.model}</span>}
        </div>
        <MessageAttachmentList
          align="start"
          items={[
            {
              id: d.id,
              original_name: d.original_name || "generated.jpg",
              mime_type: d.mime_type || "image/jpeg",
              size_bytes: Number(d.size_bytes || 0),
              download_url: d.download_url,
              is_image: true,
            },
          ]}
        />
        {d.prompt && (
          <p className="mt-2 line-clamp-2 text-[11px] leading-relaxed text-muted" title={d.prompt}>
            {d.prompt}
          </p>
        )}
      </Card>
    );
  }

  // Dedicated downloadable export file card emitted by Melma's export_data tool.
  if (card.type === "export_file" && card.data) {
    const d = card.data;
    const sizeKb = typeof d.size_bytes === "number" ? Math.max(0.1, d.size_bytes / 1024).toFixed(1) : "—";
    const preview: any[] = Array.isArray(d.preview_rows) ? d.preview_rows : [];
    const cols: string[] = Array.isArray(d.columns) ? d.columns : [];
    const handleDl = async () => {
      setExportErr(null);
      setBusyFmt("dl");
      try {
        await downloadExportFile(d.download_url, d.filename || `export.${d.format || "pdf"}`);
      } catch (e: any) {
        setExportErr(e?.message || "Download failed.");
      } finally {
        setBusyFmt(null);
      }
    };
    return (
      <Card className="overflow-hidden border-accent/40">
        <div className="flex flex-wrap items-center justify-between gap-3 bg-accent-soft/60 px-4 py-3">
          <div className="flex items-center gap-2.5 min-w-0">
            <FileSpreadsheet className="h-5 w-5 shrink-0 text-accent" />
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-1.5 text-sm font-semibold text-ink">
                {card.resultNumber && <Badge tone="accent">#{card.resultNumber}</Badge>}
                <span className="truncate">{d.filename}</span>
              </div>
              <div className="mt-0.5 flex flex-wrap items-center gap-2 text-[11px] text-muted">
                <Badge tone="neutral">{String(d.format || "").toUpperCase()}</Badge>
                <span className="tabular-nums">{d.row_count ?? 0} rows</span>
                <span className="tabular-nums">{sizeKb} KB</span>
                {d.date_format_applied && (
                  <span className="font-mono text-accent">Date: {d.date_format_applied}</span>
                )}
              </div>
            </div>
          </div>
          <Button size="sm" onClick={handleDl} disabled={busyFmt === "dl"}>
            {busyFmt === "dl" ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Download className="h-3.5 w-3.5" />}
            Download
          </Button>
        </div>
        {cols.length > 0 && (
          <div className="flex flex-wrap gap-1 border-b border-line px-4 py-2 text-[11px]">
            <span className="mr-1 text-subtle">Columns:</span>
            {cols.map((c) => (
              <Badge key={c} tone="neutral">{c}</Badge>
            ))}
          </div>
        )}
        {preview.length > 0 && cols.length > 0 && (
          <div className="overflow-x-auto px-4 py-2">
            <table className="w-full border-collapse text-left text-[11px]">
              <thead>
                <tr className="border-b border-line text-subtle">
                  {cols.slice(0, 8).map((c) => (
                    <th key={c} className="whitespace-nowrap py-1 pr-3 font-medium">{c}</th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {preview.slice(0, 4).map((r, ri) => (
                  <tr key={ri} className="border-b border-line/60 last:border-b-0">
                    {cols.slice(0, 8).map((c) => (
                      <td key={c} className="max-w-[180px] truncate py-1 pr-3 text-ink">{formatCellValue(r[c])}</td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        {exportErr && <div className="px-4 py-2 text-xs text-red-600 dark:text-red-300">{exportErr}</div>}
      </Card>
    );
  }

  const quickExport = async (fmt: ExportFormat) => {
    const rows = extractCardRows(card);
    if (rows.length === 0) return;
    setExportErr(null);
    setBusyFmt(fmt);
    try {
      const meta = await generateCustomExport({
        format: fmt,
        title: card.title || "APH_HIS_Export",
        rows,
      });
      await downloadExportFile(meta.download_url, meta.filename);
    } catch (e: any) {
      setExportErr(e?.message || "Export failed.");
    } finally {
      setBusyFmt(null);
    }
  };

  const canExport = extractCardRows(card).length > 0;

  const wrap = (inner: React.ReactNode) => (
    <div className="space-y-1">
      {inner}
      {canExport && (
        <div className="flex flex-wrap items-center gap-1 rounded-lg border border-line/80 bg-canvas/80 px-2.5 py-1.5 text-[11px]">
          <span className="mr-1 inline-flex items-center gap-1 font-medium text-subtle">
            <Download className="h-3 w-3" />
            Export:
          </span>
          {EXPORT_FORMATS.map((f) => (
            <button
              key={f.id}
              type="button"
              disabled={busyFmt !== null}
              onClick={() => quickExport(f.id)}
              className="rounded border border-line bg-surface px-1.5 py-0.5 font-medium text-ink transition-colors hover:border-accent hover:text-accent disabled:opacity-45"
              title={`Download as ${f.label} (${f.ext})`}
            >
              {busyFmt === f.id ? "…" : f.label.replace(" / Docs", "")}
            </button>
          ))}
          <button
            type="button"
            onClick={() => setCustomOpen(true)}
            className="ml-auto inline-flex items-center gap-1 rounded border border-accent/40 bg-accent-soft/70 px-2 py-0.5 font-medium text-accent transition-colors hover:bg-accent-soft"
            title="Customize columns, rename headers, and format dates"
          >
            <SlidersHorizontal className="h-3 w-3" />
            Customize
          </button>
        </div>
      )}
      {exportErr && <div className="text-[11px] text-red-600 dark:text-red-300">{exportErr}</div>}
      {customOpen && <ExportModal card={card} onClose={() => setCustomOpen(false)} />}
    </div>
  );

  const innerCard = (() => {

  if ((card.type === "discharge_report" || card.type === "ip_admissions") && Array.isArray(card.data)) {
    const isDischarge = card.type === "discharge_report";
    return (
      <Card className="p-3">
        <div className="mb-2 flex items-center justify-between gap-2 text-xs font-semibold text-muted">
          <span className="inline-flex items-center gap-1.5">
            {card.resultNumber && <Badge tone="accent">#{card.resultNumber}</Badge>}
            <span>{card.title}</span>
          </span>
          <span>{card.data.length} shown</span>
        </div>
        {card.data.length === 0 ? (
          <p className="text-xs text-subtle">No records found for this date range.</p>
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full border-collapse text-left text-xs">
              <thead>
                <tr className="border-b border-line text-subtle">
                  <th className="py-1.5 pr-3 font-medium">Patient</th>
                  <th className="py-1.5 pr-3 font-medium">UHID / IP</th>
                  <th className="py-1.5 pr-3 font-medium">Dept / Ward</th>
                  <th className="py-1.5 pr-3 font-medium">{isDischarge ? "Discharged" : "Admitted"}</th>
                  <th className="py-1.5 font-medium">Action</th>
                </tr>
              </thead>
              <tbody>
                {card.data.slice(0, 25).map((r: any, idx: number) => (
                  <tr key={r.ip_no || idx} className="border-b border-line/60 last:border-b-0">
                    <td className="py-1.5 pr-3">
                      <div className="font-semibold text-ink">{r.patient_name}</div>
                      <div className="text-[11px] text-subtle">{r.age} · {r.gender}</div>
                    </td>
                    <td className="py-1.5 pr-3 font-mono text-[11px]">
                      <div>{r.reg_no}</div>
                      <div className="text-muted">{r.ip_no}</div>
                    </td>
                    <td className="py-1.5 pr-3 text-muted">
                      <div>{r.department}</div>
                      <div className="text-[11px] text-subtle">{r.ward}{r.bed_no ? ` · Bed ${r.bed_no}` : ""}</div>
                    </td>
                    <td className="py-1.5 pr-3 text-muted">
                      <div>{isDischarge ? (r.discharge_date || "—") : (r.admission_date || "—")}</div>
                      {isDischarge && r.discharge_type && <div className="text-[11px] text-subtle">{r.discharge_type}</div>}
                    </td>
                    <td className="py-1.5">
                      {onQuickAsk && r.reg_no && (
                        <button
                          type="button"
                          onClick={() => onQuickAsk(`Show all details about UHID ${r.reg_no}`)}
                          className="font-medium text-accent hover:underline"
                        >
                          Details
                        </button>
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Card>
    );
  }

  if (card.type === "op_history" && Array.isArray(card.data)) {
    return (
      <Card className="p-3">
        <div className="mb-2 flex items-center justify-between gap-2 text-xs font-semibold text-muted">
          <span className="inline-flex items-center gap-1.5">
            {card.resultNumber && <Badge tone="accent">#{card.resultNumber}</Badge>}
            <span>{card.title}</span>
          </span>
          <span>{card.data.length} shown</span>
        </div>
        <div className="overflow-x-auto">
          <table className="w-full border-collapse text-left text-xs">
            <thead>
              <tr className="border-b border-line text-subtle">
                <th className="py-1.5 pr-3 font-medium">Patient</th>
                <th className="py-1.5 pr-3 font-medium">UHID</th>
                <th className="py-1.5 pr-3 font-medium">Dept / Doctor</th>
                <th className="py-1.5 pr-3 font-medium">Visit</th>
                <th className="py-1.5 font-medium">Action</th>
              </tr>
            </thead>
            <tbody>
              {card.data.slice(0, 25).map((r: any, idx: number) => (
                <tr key={`${r.reg_no}-${r.token_no}-${idx}`} className="border-b border-line/60 last:border-b-0">
                  <td className="py-1.5 pr-3">
                    <div className="font-semibold text-ink">{r.name}</div>
                    <div className="text-[11px] text-subtle">{r.age} · {r.gender}</div>
                  </td>
                  <td className="py-1.5 pr-3 font-mono text-[11px]">{r.reg_no}</td>
                  <td className="py-1.5 pr-3 text-muted">
                    <div>{r.department}</div>
                    <div className="text-[11px] text-subtle">{r.doctor}</div>
                  </td>
                  <td className="py-1.5 pr-3 text-muted">
                    <div>{r.visit_type}</div>
                    <div className="text-[11px] text-subtle">{r.visit_date}</div>
                  </td>
                  <td className="py-1.5">
                    {onQuickAsk && r.reg_no && (
                      <button
                        type="button"
                        onClick={() => onQuickAsk(`Show all details about UHID ${r.reg_no}`)}
                        className="font-medium text-accent hover:underline"
                      >
                        Details
                      </button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </Card>
    );
  }

  if (card.type === "patient_matches" && Array.isArray(card.data)) {
    return (
      <Card className="p-3">
        <div className="mb-2 flex items-center gap-2 text-xs font-semibold text-muted">
          <User className="h-3.5 w-3.5 text-accent" />
          <span>{card.title}</span>
        </div>
        {card.data.length === 0 ? (
          <p className="text-xs text-subtle">No matching patients found.</p>
        ) : (
          <div className="grid gap-2 sm:grid-cols-2">
            {card.data.slice(0, 8).map((p: any) => (
              <div
                key={p.uhid}
                className="flex flex-col gap-1.5 rounded-lg border border-line bg-canvas p-2.5 text-xs"
              >
                <div className="flex items-start justify-between gap-2">
                  <div>
                    <div className="font-semibold text-ink">{p.patient_name}</div>
                    <div className="font-mono text-[11px] text-muted">UHID: {p.uhid}</div>
                  </div>
                  <Badge tone={p.currently_admitted ? "accent" : "neutral"}>
                    {p.currently_admitted ? "Admitted" : "OP / Past"}
                  </Badge>
                </div>
                <div className="flex flex-wrap gap-1 text-[11px] text-muted">
                  <span>{p.classification}</span>
                  {p.department && <span>{p.department}</span>}
                  {p.ward && <span>Ward: {p.ward}</span>}
                </div>
                {onQuickAsk && (
                  <button
                    type="button"
                    onClick={() => onQuickAsk(`Show all details about UHID ${p.uhid}`)}
                    className="self-start text-[11.5px] font-medium text-accent hover:underline"
                  >
                    Open full profile
                  </button>
                )}
              </div>
            ))}
          </div>
        )}
      </Card>
    );
  }

  if (card.type === "patient_profile" && card.data) {
    const p = card.data;
    return (
      <Card className="overflow-hidden">
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-line bg-accent-soft/60 px-4 py-2.5">
          <div>
            <div className="text-sm font-semibold text-ink">{p.patient_name}</div>
            <div className="font-mono text-xs text-muted">
              UHID: {p.uhid} · {p.age} · {p.gender}
            </div>
          </div>
          <div className="flex gap-1.5">
            <Badge tone={p.classification === "ZPATIENT" ? "warn" : "neutral"}>
              {p.patient_type || p.classification}
            </Badge>
            <Badge tone={p.currently_admitted ? "accent" : "neutral"}>
              {p.currently_admitted ? "Currently admitted" : "Not currently admitted"}
            </Badge>
          </div>
        </div>
        <div className="grid gap-3 p-4 text-xs sm:grid-cols-3">
          <div className="rounded-lg bg-canvas p-2.5">
            <div className="text-subtle">OP visits (180d)</div>
            <div className="mt-0.5 text-lg font-semibold tabular-nums">{p.op_history?.length ?? 0}</div>
          </div>
          <div className="rounded-lg bg-canvas p-2.5">
            <div className="text-subtle">IP admissions (180d)</div>
            <div className="mt-0.5 text-lg font-semibold tabular-nums">{p.ip_history?.length ?? 0}</div>
          </div>
          <div className="rounded-lg bg-canvas p-2.5">
            <div className="text-subtle">Lab orders (30d)</div>
            <div className="mt-0.5 text-lg font-semibold tabular-nums">{p.lab_orders?.length ?? 0}</div>
          </div>
        </div>
        {p.active_admission && (
          <div className="border-t border-line px-4 py-2.5 text-xs text-muted">
            Active IP <span className="font-mono text-ink">{p.active_admission.ip_no}</span> — {p.active_admission.department}, Ward {p.active_admission.ward || "N/A"}, Bed {p.active_admission.bed_no || "N/A"}
          </div>
        )}
      </Card>
    );
  }

  if ((card.type === "lab_results" || card.type === "lab_detail") && card.data) {
    const rows: any[] = card.data.results || card.data.analytes || [];
    const headerOrderId = card.data.order_id;
    return (
      <Card className="p-3">
        <div className="mb-2 flex flex-wrap items-center justify-between gap-2 text-xs font-semibold text-muted">
          <span className="inline-flex items-center gap-1.5">
            <FlaskConical className="h-3.5 w-3.5 text-accent" />
            {card.title}
          </span>
          <div className="flex items-center gap-2">
            {headerOrderId && (
              <button
                type="button"
                onClick={() =>
                  setReportTarget({
                    kind: "lab",
                    id: String(headerOrderId),
                    isCulture: Boolean(card.data.is_culture),
                    title: `Lab Report #${headerOrderId}`,
                  })
                }
                className="inline-flex items-center gap-1 rounded-full bg-accent-soft px-2 py-0.5 text-[11px] font-semibold text-accent transition-colors hover:bg-accent hover:text-white"
              >
                <FileText className="h-3 w-3" />
                Preview &amp; Download
              </button>
            )}
            <span>{rows.length} rows</span>
          </div>
        </div>
        {rows.length === 0 ? (
          <p className="text-xs text-subtle">{card.data.note || "No parsed numeric rows available."}</p>
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full border-collapse text-left text-xs">
              <thead>
                <tr className="border-b border-line text-subtle">
                  <th className="py-1.5 pr-3 font-medium">Test</th>
                  <th className="py-1.5 pr-3 font-medium">Result</th>
                  <th className="py-1.5 pr-3 font-medium">Reference</th>
                  <th className="py-1.5 pr-3 font-medium">Status</th>
                  <th className="py-1.5 font-medium">Patient / Date</th>
                </tr>
              </thead>
              <tbody>
                {rows.slice(0, 20).map((r, idx) => (
                  <tr key={idx} className="border-b border-line/60 last:border-b-0">
                    <td className="py-1.5 pr-3 font-medium text-ink">{r.test}</td>
                    <td className="py-1.5 pr-3 font-mono tabular-nums">{r.value}</td>
                    <td className="py-1.5 pr-3 text-muted">{r.reference_range || "—"}</td>
                    <td className="py-1.5 pr-3"><FlagBadge flag={r.flag} /></td>
                    <td className="py-1.5 text-muted">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span>
                          {r.patient_name ? `${r.patient_name} ` : ""}
                          {r.result_date || ""}
                        </span>
                        {r.order_id && !headerOrderId && (
                          <button
                            type="button"
                            onClick={() =>
                              setReportTarget({
                                kind: "lab",
                                id: String(r.order_id),
                                uhid: r.uhid || undefined,
                                ipNo: r.ip_no || undefined,
                                patientName: r.patient_name || undefined,
                                title: `Lab Report #${r.order_id} — ${r.test || ""}`,
                              })
                            }
                            className="inline-flex items-center gap-0.5 rounded-full bg-accent-soft px-1.5 py-0.5 text-[10px] font-semibold text-accent hover:bg-accent hover:text-white"
                          >
                            <FileText className="h-2.5 w-2.5" />
                            #{r.order_id}
                          </button>
                        )}
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        <ReportPreviewModal target={reportTarget} onClose={() => setReportTarget(null)} />
      </Card>
    );
  }

  if (card.type === "lab_orders" && Array.isArray(card.data)) {
    return (
      <Card className="p-3">
        <div className="mb-2 text-xs font-semibold text-muted">{card.title}</div>
        <div className="overflow-x-auto">
          <table className="w-full border-collapse text-left text-xs">
            <thead>
              <tr className="border-b border-line text-subtle">
                <th className="py-1.5 pr-3 font-medium">Scope</th>
                <th className="py-1.5 pr-3 font-medium">Procedure</th>
                <th className="py-1.5 pr-3 font-medium">Status</th>
                <th className="py-1.5 font-medium">Report</th>
              </tr>
            </thead>
            <tbody>
              {card.data.slice(0, 15).map((o: any, idx: number) => (
                <tr key={idx} className="border-b border-line/60 last:border-b-0">
                  <td className="py-1.5 pr-3"><Badge tone={o.scope === "IP" ? "accent" : "neutral"}>{o.scope}</Badge></td>
                  <td className="py-1.5 pr-3">{o.procedure_name}</td>
                  <td className="py-1.5 pr-3 text-muted">{o.status}</td>
                  <td className="py-1.5">
                    {o.order_id ? (
                      <div className="inline-flex flex-wrap items-center gap-1">
                        <button
                          type="button"
                          onClick={() =>
                            setReportTarget({
                              kind: "lab",
                              id: String(o.order_id),
                              isCulture: Boolean(o.is_culture),
                              uhid: o.reg_no || undefined,
                              ipNo: o.ip_no || undefined,
                              patientName: o.patient_name || undefined,
                              title: `Lab Report #${o.order_id} — ${o.procedure_name || o.patient_name || ""}`,
                            })
                          }
                          className="inline-flex items-center gap-1 rounded-full bg-accent-soft px-2 py-0.5 text-[11px] font-semibold text-accent transition-colors hover:bg-accent hover:text-white"
                        >
                          <FileText className="h-3 w-3" />
                          Preview
                        </button>
                        <button
                          type="button"
                          onClick={async () => {
                            try {
                              const r = await fetch(`/api/v1/reports/lab/${encodeURIComponent(String(o.order_id))}?is_culture=${o.is_culture ? "true" : "false"}&uhid=${encodeURIComponent(o.reg_no || "")}`, { credentials: "include" });
                              const j = await r.json();
                              if (j?.data?.download_base_url) {
                                await downloadExportFile(`${j.data.download_base_url}?format=pdf`, `Lab_Report_${o.order_id}.pdf`);
                              }
                            } catch {
                              // noop
                            }
                          }}
                          className="inline-flex items-center gap-1 rounded-full border border-line bg-surface px-2 py-0.5 text-[11px] font-semibold text-ink transition-colors hover:border-accent/60 hover:text-accent"
                        >
                          <Download className="h-3 w-3 text-accent" />
                          Download
                        </button>
                      </div>
                    ) : (
                      <span className="text-subtle">Pending</span>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <ReportPreviewModal target={reportTarget} onClose={() => setReportTarget(null)} />
      </Card>
    );
  }

  if (card.type === "op_stats" && card.data) {
    const s = card.data;
    return (
      <Card className="p-3">
        <div className="mb-2 flex items-center gap-2 text-xs font-semibold text-muted">
          <Building2 className="h-3.5 w-3.5 text-accent" />
          <span>{card.title}</span>
        </div>
        <div className="grid grid-cols-2 gap-2 text-xs sm:grid-cols-4">
          <div className="rounded-lg bg-canvas p-2"><div className="text-subtle">Original</div><div className="text-base font-semibold tabular-nums">{s.original_visits}</div></div>
          <div className="rounded-lg bg-canvas p-2"><div className="text-subtle">New / Review</div><div className="text-base font-semibold tabular-nums">{s.original_new} / {s.original_review}</div></div>
          <div className="rounded-lg bg-canvas p-2"><div className="text-subtle">ZPATIENT (62)</div><div className="text-base font-semibold tabular-nums">{s.zpatient_visits}</div></div>
          <div className="rounded-lg bg-canvas p-2"><div className="text-subtle">Total visits</div><div className="text-base font-semibold tabular-nums">{s.total_visits}</div></div>
        </div>
      </Card>
    );
  }

  if (card.type === "ip_census" && card.data) {
    const t = card.data.totals;
    return (
      <Card className="p-3">
        <div className="mb-2 flex items-center justify-between text-xs font-semibold text-muted">
          <span>{card.title}</span>
          <Badge tone={t?.accounting_verified ? "success" : "warn"}>
            {t?.accounting_verified ? "Verified: O+A−D=Active" : "Ward View"}
          </Badge>
        </div>
        <div className="grid grid-cols-2 gap-2 text-xs sm:grid-cols-4">
          <div className="rounded-lg bg-canvas p-2"><div className="text-subtle">Opening</div><div className="text-base font-semibold tabular-nums">{t?.opening}</div></div>
          <div className="rounded-lg bg-canvas p-2"><div className="text-subtle">Admissions</div><div className="text-base font-semibold tabular-nums">{t?.adm_total}</div></div>
          <div className="rounded-lg bg-canvas p-2"><div className="text-subtle">Discharges</div><div className="text-base font-semibold tabular-nums">{t?.dis_total}</div></div>
          <div className="rounded-lg bg-accent-soft p-2"><div className="text-accent">Active now</div><div className="text-base font-semibold tabular-nums text-accent">{t?.active_current}</div></div>
        </div>
      </Card>
    );
  }

  if (card.type === "discharge_summaries" && Array.isArray(card.data)) {
    return (
      <Card className="p-3 space-y-2">
        <div className="flex items-center gap-2 text-xs font-semibold text-muted">
          <FileText className="h-3.5 w-3.5 text-accent" />
          <span>{card.title}</span>
        </div>
        {card.data.length === 0 ? (
          <p className="text-xs text-subtle">Not available.</p>
        ) : (
          card.data.map((ds: any) => (
            <div key={ds.ip_no} className="rounded-lg border border-line bg-canvas p-3 text-xs space-y-1.5">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="font-semibold text-ink">
                  {ds.patient_name} ({ds.ip_no})
                </span>
                <Badge tone={ds.is_signed ? "success" : "warn"}>
                  {ds.is_signed ? "Signed" : "Draft / Unsigned"}
                </Badge>
              </div>
              {ds.final_diagnosis && <div><span className="text-subtle">Diagnosis: </span>{ds.final_diagnosis}</div>}
              {ds.major_procedure && <div><span className="text-subtle">Procedure: </span>{ds.major_procedure}</div>}
              {ds.discharge_date && <div><span className="text-subtle">Discharge date: </span>{ds.discharge_date}</div>}
              <div className="flex flex-wrap items-center gap-2 pt-1">
                {ds.ip_id && (
                  <>
                    <button
                      type="button"
                      onClick={() =>
                        setReportTarget({
                          kind: "discharge",
                          id: String(ds.ip_id),
                          uhid: ds.reg_no || undefined,
                          ipNo: ds.ip_no || undefined,
                          patientName: ds.patient_name || undefined,
                          title: `Discharge Summary — ${ds.patient_name || ""} (${ds.ip_no || ds.ip_id})`,
                        })
                      }
                      className="inline-flex items-center gap-1 rounded-full bg-accent-soft px-2.5 py-1 text-[11px] font-semibold text-accent transition-colors hover:bg-accent hover:text-white"
                    >
                      <FileText className="h-3 w-3" />
                      Preview
                    </button>
                    <button
                      type="button"
                      onClick={async () => {
                        try {
                          const r = await fetch(`/api/v1/reports/discharge/${encodeURIComponent(String(ds.ip_id))}?uhid=${encodeURIComponent(ds.reg_no || "")}&ip_no=${encodeURIComponent(ds.ip_no || "")}`, { credentials: "include" });
                          const j = await r.json();
                          if (j?.data?.download_base_url) {
                            await downloadExportFile(`${j.data.download_base_url}?format=pdf`, `Discharge_Summary_${ds.ip_no || ds.ip_id}.pdf`);
                          }
                        } catch {
                          // noop
                        }
                      }}
                      className="inline-flex items-center gap-1 rounded-full border border-line bg-surface px-2.5 py-1 text-[11px] font-semibold text-ink transition-colors hover:border-accent/60 hover:text-accent"
                    >
                      <Download className="h-3 w-3 text-accent" />
                      Download
                    </button>
                  </>
                )}
                {ds.summary_html_sanitized && (
                  <button
                    type="button"
                    onClick={() => setExpanded((v) => !v)}
                    className="font-medium text-accent hover:underline"
                  >
                    {expanded ? "Hide clinical summary" : "Quick view summary"}
                  </button>
                )}
              </div>
              {expanded && ds.summary_html_sanitized && (
                <div
                  className="mt-2 max-h-72 overflow-y-auto rounded border border-line bg-surface p-3 leading-relaxed"
                  dangerouslySetInnerHTML={{ __html: sanitizeHisHtml(ds.summary_html_sanitized) }}
                />
              )}
            </div>
          ))
        )}
        <ReportPreviewModal target={reportTarget} onClose={() => setReportTarget(null)} />
      </Card>
    );
  }

  if (card.type === "pharmacy_sales" && card.data) {
    const t = card.data.totals || {};
    const stores: any[] = Array.isArray(card.data.by_store) ? card.data.by_store : [];
    return (
      <Card className="p-3 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs font-semibold text-muted">
          <span className="inline-flex items-center gap-1.5">
            {card.resultNumber && <Badge tone="accent">#{card.resultNumber}</Badge>}
            <Pill className="h-3.5 w-3.5 text-accent" />
            <span>{card.title}</span>
          </span>
          <Badge tone="neutral">{card.data.classification || "original"}</Badge>
        </div>
        <div className="grid grid-cols-2 gap-2 text-xs sm:grid-cols-5">
          <div className="rounded-lg bg-canvas p-2"><div className="text-subtle">Bills</div><div className="text-base font-semibold tabular-nums">{formatCellValue(t.bill_count)}</div></div>
          <div className="rounded-lg bg-canvas p-2"><div className="text-subtle">Gross</div><div className="text-sm font-semibold tabular-nums">{inr(t.gross_sel_amt)}</div></div>
          <div className="rounded-lg bg-canvas p-2"><div className="text-subtle">Discount</div><div className="text-sm font-semibold tabular-nums">{inr(t.discount_amt)}</div></div>
          <div className="rounded-lg bg-canvas p-2"><div className="text-subtle">Tax</div><div className="text-sm font-semibold tabular-nums">{inr(t.tax_amt)}</div></div>
          <div className="rounded-lg bg-accent-soft p-2"><div className="text-accent">Net billed</div><div className="text-sm font-semibold tabular-nums text-accent">{inr(t.net_billed_amt)}</div></div>
        </div>
        {stores.length > 0 && (
          <div className="overflow-x-auto">
            <table className="w-full border-collapse text-left text-xs">
              <thead>
                <tr className="border-b border-line text-subtle">
                  <th className="py-1.5 pr-3 font-medium">Store</th>
                  <th className="py-1.5 pr-3 font-medium">Type</th>
                  <th className="py-1.5 pr-3 text-right font-medium">Bills</th>
                  <th className="py-1.5 pr-3 text-right font-medium">IP / OP</th>
                  <th className="py-1.5 text-right font-medium">Net</th>
                </tr>
              </thead>
              <tbody>
                {stores.slice(0, 20).map((s: any, idx: number) => (
                  <tr key={idx} className="border-b border-line/60 last:border-b-0">
                    <td className="py-1.5 pr-3 font-medium text-ink">{s.store_name || `Store ${s.store_id}`}</td>
                    <td className="py-1.5 pr-3 text-muted">{s.issue_type || "—"}</td>
                    <td className="py-1.5 pr-3 text-right tabular-nums">{formatCellValue(s.bill_count)}</td>
                    <td className="py-1.5 pr-3 text-right tabular-nums text-muted">{s.ip_linked_bills ?? 0} / {s.op_or_walkin_bills ?? 0}</td>
                    <td className="py-1.5 text-right tabular-nums font-medium">{inr(s.net_billed_amt)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Card>
    );
  }

  if (card.type === "billing_stats" && card.data) {
    const op = card.data.op_billing || {};
    const ip = card.data.ip_billing || {};
    const adv = card.data.advances || {};
    const cr = card.data.concessions_and_refunds || {};
    return (
      <Card className="p-3 space-y-2.5">
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs font-semibold text-muted">
          <span className="inline-flex items-center gap-1.5">
            {card.resultNumber && <Badge tone="accent">#{card.resultNumber}</Badge>}
            <Receipt className="h-3.5 w-3.5 text-accent" />
            <span>{card.title}</span>
          </span>
          <Badge tone="neutral">Live intraday</Badge>
        </div>
        <div className="grid gap-2 text-xs sm:grid-cols-2 lg:grid-cols-4">
          <div className="rounded-lg bg-canvas p-2.5 space-y-0.5">
            <div className="text-subtle">OP Billing ({op.bills ?? 0} bills)</div>
            <div className="text-base font-semibold tabular-nums">{inr(op.gross_amt)}</div>
            <div className="text-[11px] text-muted">Outstanding: {inr(op.outstanding_amt)}</div>
          </div>
          <div className="rounded-lg bg-canvas p-2.5 space-y-0.5">
            <div className="text-subtle">IP Billing ({ip.bills ?? 0} bills)</div>
            <div className="text-base font-semibold tabular-nums">{inr(ip.gross_amt ?? ip.net_amt)}</div>
            <div className="text-[11px] text-muted">Outstanding: {inr(ip.outstanding_amt)}</div>
          </div>
          <div className="rounded-lg bg-canvas p-2.5 space-y-0.5">
            <div className="text-subtle">Advances ({adv.receipts ?? adv.count ?? 0})</div>
            <div className="text-base font-semibold tabular-nums">{inr(adv.advance_amt ?? adv.total_amt)}</div>
            <div className="text-[11px] text-muted">Intraday deposits</div>
          </div>
          <div className="rounded-lg bg-canvas p-2.5 space-y-0.5">
            <div className="text-subtle">Concessions & Refunds</div>
            <div className="text-sm font-semibold tabular-nums">Conc: {inr(cr.concession_amt ?? cr.total_concession)}</div>
            <div className="text-[11px] text-muted">Refunds: {inr(cr.refund_amt ?? cr.total_refund)}</div>
          </div>
        </div>
      </Card>
    );
  }

  if (card.type === "active_inpatients" && Array.isArray(card.data)) {
    return (
      <Card className="p-3">
        <div className="mb-2 flex items-center justify-between gap-2 text-xs font-semibold text-muted">
          <span className="inline-flex items-center gap-1.5">
            {card.resultNumber && <Badge tone="accent">#{card.resultNumber}</Badge>}
            <span>{card.title}</span>
          </span>
          <span>{card.data.length} shown</span>
        </div>
        {card.data.length === 0 ? (
          <p className="text-xs text-subtle">No active inpatients match this filter.</p>
        ) : (
          <div className="overflow-x-auto">
            <table className="w-full border-collapse text-left text-xs">
              <thead>
                <tr className="border-b border-line text-subtle">
                  <th className="py-1.5 pr-3 font-medium">Patient</th>
                  <th className="py-1.5 pr-3 font-medium">UHID / IP</th>
                  <th className="py-1.5 pr-3 font-medium">Dept / Ward / Bed</th>
                  <th className="py-1.5 font-medium">Doctor</th>
                </tr>
              </thead>
              <tbody>
                {card.data.slice(0, 30).map((r: any, idx: number) => (
                  <tr key={r.ip_no || idx} className="border-b border-line/60 last:border-b-0">
                    <td className="py-1.5 pr-3 font-semibold text-ink">{r.patient_name || r.name || "—"}</td>
                    <td className="py-1.5 pr-3 font-mono text-[11px]">
                      <div>{r.reg_no || r.uhid || "—"}</div>
                      <div className="text-muted">{r.ip_no || "—"}</div>
                    </td>
                    <td className="py-1.5 pr-3 text-muted">
                      <div>{r.department || "—"}</div>
                      <div className="text-[11px] text-subtle">{r.ward || "—"}{r.bed_no ? ` · Bed ${r.bed_no}` : ""}</div>
                    </td>
                    <td className="py-1.5 text-muted">{r.doctor || r.consultant || "—"}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Card>
    );
  }

  if (card.type === "patient_journey" && Array.isArray(card.data)) {
    return (
      <Card className="p-3 space-y-2">
        <div className="flex items-center gap-1.5 text-xs font-semibold text-muted">
          {card.resultNumber && <Badge tone="accent">#{card.resultNumber}</Badge>}
          <Clock className="h-3.5 w-3.5 text-accent" />
          <span>{card.title}</span>
        </div>
        {card.data.length === 0 ? (
          <p className="text-xs text-subtle">No timeline events found.</p>
        ) : (
          <ol className="relative ml-2 border-l border-linestrong space-y-2.5 pl-4 text-xs">
            {card.data.slice(0, 30).map((ev: any, idx: number) => (
              <li key={idx} className="relative">
                <span className="absolute -left-[21px] top-1 h-2.5 w-2.5 rounded-full border-2 border-surface bg-accent" />
                <div className="flex flex-wrap items-center gap-2">
                  <Badge tone="neutral">{ev.event_type || ev.type || "Event"}</Badge>
                  <span className="font-mono text-[11px] text-subtle">{ev.timestamp || ev.date || ""}</span>
                </div>
                <div className="mt-0.5 text-ink">{ev.summary || ev.description || ev.title || formatCellValue(ev)}</div>
              </li>
            ))}
          </ol>
        )}
      </Card>
    );
  }

  if (card.type === "chart" && card.data) {
    const labels: string[] = Array.isArray(card.data.labels) ? card.data.labels.map(String) : [];
    const values: number[] = Array.isArray(card.data.values) ? card.data.values.map((v: any) => Number(v) || 0) : [];
    const chartType = (card.data.chart_type || "bar").toLowerCase();
    const count = Math.min(labels.length, values.length);
    const maxVal = Math.max(1, ...values.slice(0, count).map((v) => Math.abs(v)));
    const width = 620;
    const height = 220;
    const padL = 48;
    const padR = 16;
    const padT = 18;
    const padB = 42;
    const plotW = width - padL - padR;
    const plotH = height - padT - padB;
    const step = count > 0 ? plotW / count : plotW;

    if (chartType === "pie" || chartType === "donut") {
      const palette = ["#0f766e", "#0ea5e9", "#f59e0b", "#8b5cf6", "#ef4444", "#10b981", "#ec4899", "#64748b", "#14b8a6", "#f97316", "#6366f1", "#84cc16"];
      const total = values.slice(0, count).reduce((s, v) => s + Math.max(0, v), 0);
      const cx = 110;
      const cy = 110;
      const r = 90;
      const inner = chartType === "donut" ? 52 : 0;
      let angle = -Math.PI / 2;
      const slices = values.slice(0, count).map((v, i) => {
        const frac = total > 0 ? Math.max(0, v) / total : 0;
        const a0 = angle;
        const a1 = angle + frac * Math.PI * 2;
        angle = a1;
        const large = a1 - a0 > Math.PI ? 1 : 0;
        const x0 = cx + r * Math.cos(a0);
        const y0 = cy + r * Math.sin(a0);
        const x1 = cx + r * Math.cos(a1);
        const y1 = cy + r * Math.sin(a1);
        const d =
          inner > 0
            ? `M ${cx + inner * Math.cos(a1)} ${cy + inner * Math.sin(a1)} L ${x0} ${y0} A ${r} ${r} 0 ${large} 1 ${x1} ${y1} L ${cx + inner * Math.cos(a0)} ${cy + inner * Math.sin(a0)} A ${inner} ${inner} 0 ${large} 0 ${cx + inner * Math.cos(a1)} ${cy + inner * Math.sin(a1)} Z`
            : `M ${cx} ${cy} L ${x0} ${y0} A ${r} ${r} 0 ${large} 1 ${x1} ${y1} Z`;
        return { label: labels[i] ?? "", value: v, pct: total > 0 ? (Math.max(0, v) / total) * 100 : 0, d, color: palette[i % palette.length] };
      });
      return (
        <Card className="p-3 space-y-2">
          <div className="flex items-center justify-between gap-2 text-xs font-semibold text-muted">
            <span className="inline-flex items-center gap-1.5">
              {card.resultNumber && <Badge tone="accent">#{card.resultNumber}</Badge>}
              <BarChart3 className="h-3.5 w-3.5 text-accent" />
              <span>{card.title}</span>
            </span>
            <Badge tone="neutral">{chartType}</Badge>
          </div>
          {count === 0 || total <= 0 ? (
            <p className="text-xs text-subtle">No chart data points available.</p>
          ) : (
            <div className="flex flex-col gap-3 sm:flex-row sm:items-center">
              <svg viewBox="0 0 220 220" className="h-48 w-48 shrink-0" role="img" aria-label={card.title}>
                {slices
                  .filter((s) => s.pct > 0)
                  .map((s, i) => (
                    <path key={i} d={s.d} fill={s.color} stroke="white" strokeWidth={1}>
                      <title>{`${s.label}: ${s.value} (${s.pct.toFixed(1)}%)`}</title>
                    </path>
                  ))}
              </svg>
              <ul className="min-w-0 flex-1 space-y-1 text-xs text-ink">
                {slices.map((s, i) => (
                  <li key={i} className="flex items-center justify-between gap-2">
                    <span className="flex min-w-0 items-center gap-1.5">
                      <span className="h-2.5 w-2.5 shrink-0 rounded-sm" style={{ background: s.color }} />
                      <span className="truncate">{s.label}</span>
                    </span>
                    <span className="shrink-0 font-mono text-subtle">
                      {s.value} ({s.pct.toFixed(1)}%)
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </Card>
      );
    }

    const linePoints = values
      .slice(0, count)
      .map((v, i) => {
        const x = padL + i * step + step / 2;
        const y = padT + plotH - (Math.max(0, v) / maxVal) * plotH;
        return `${x},${y}`;
      })
      .join(" ");

    return (
      <Card className="p-3 space-y-2">
        <div className="flex items-center justify-between gap-2 text-xs font-semibold text-muted">
          <span className="inline-flex items-center gap-1.5">
            {card.resultNumber && <Badge tone="accent">#{card.resultNumber}</Badge>}
            <BarChart3 className="h-3.5 w-3.5 text-accent" />
            <span>{card.title}</span>
          </span>
          <Badge tone="neutral">{chartType}</Badge>
        </div>
        {count === 0 ? (
          <p className="text-xs text-subtle">No chart data points available.</p>
        ) : (
          <div className="overflow-x-auto">
            <svg viewBox={`0 0 ${width} ${height}`} className="h-52 w-full min-w-[360px]" role="img" aria-label={card.title}>
              {[0, 0.25, 0.5, 0.75, 1].map((frac) => {
                const y = padT + plotH - frac * plotH;
                return (
                  <g key={frac}>
                    <line x1={padL} y1={y} x2={width - padR} y2={y} stroke="currentColor" strokeOpacity={0.1} />
                    <text x={padL - 6} y={y + 3} textAnchor="end" fontSize="9.5" fill="currentColor" fillOpacity={0.55}>
                      {Math.round(maxVal * frac)}
                    </text>
                  </g>
                );
              })}

              {chartType === "line" ? (
                <>
                  <polyline fill="none" stroke="var(--accent, #0f766e)" strokeWidth="2.5" strokeLinejoin="round" points={linePoints} />
                  {values.slice(0, count).map((v, i) => {
                    const x = padL + i * step + step / 2;
                    const y = padT + plotH - (Math.max(0, v) / maxVal) * plotH;
                    return (
                      <circle key={i} cx={x} cy={y} r={3.5} fill="var(--accent, #0f766e)">
                        <title>{`${labels[i]}: ${v}`}</title>
                      </circle>
                    );
                  })}
                </>
              ) : (
                values.slice(0, count).map((v, i) => {
                  const barW = Math.max(8, step * 0.62);
                  const x = padL + i * step + (step - barW) / 2;
                  const h = (Math.max(0, v) / maxVal) * plotH;
                  const y = padT + plotH - h;
                  return (
                    <rect key={i} x={x} y={y} width={barW} height={h} rx={4} fill="var(--accent, #0f766e)" fillOpacity={0.85}>
                      <title>{`${labels[i]}: ${v}`}</title>
                    </rect>
                  );
                })
              )}

              {labels.slice(0, count).map((lbl, i) => {
                if (count > 12 && i % Math.ceil(count / 10) !== 0) return null;
                const x = padL + i * step + step / 2;
                const shortLbl = lbl.length > 10 ? `${lbl.slice(0, 9)}…` : lbl;
                return (
                  <text key={i} x={x} y={height - 14} textAnchor="middle" fontSize="9.5" fill="currentColor" fillOpacity={0.65}>
                    {shortLbl}
                  </text>
                );
              })}
            </svg>
          </div>
        )}
      </Card>
    );
  }

  if (card.type === "data_table" && Array.isArray(card.data)) {
    const rows = card.data.filter((r: any) => r && typeof r === "object");
    const columns: string[] =
      rows.length > 0
        ? Array.from(new Set<string>(rows.flatMap((r: Record<string, any>) => Object.keys(r)))).slice(0, 10)
        : [];
    return (
      <Card className="p-3">
        <div className="mb-2 flex items-center justify-between gap-2 text-xs font-semibold text-muted">
          <span className="inline-flex items-center gap-1.5">
            {card.resultNumber && <Badge tone="accent">#{card.resultNumber}</Badge>}
            <span>{card.title}</span>
          </span>
          <span className="tabular-nums">{rows.length} rows</span>
        </div>
        {rows.length === 0 ? (
          <p className="text-xs text-subtle">No rows returned.</p>
        ) : (
          <div className="max-h-72 overflow-auto">
            <table className="w-full border-collapse text-left text-xs">
              <thead className="sticky top-0 bg-surface">
                <tr className="border-b border-line text-subtle">
                  {columns.map((col) => (
                    <th key={col} className="whitespace-nowrap py-1.5 pr-3 font-medium">
                      {humanizeCol(col)}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {rows.slice(0, 30).map((row: any, rIdx: number) => (
                  <tr key={rIdx} className="border-b border-line/60 last:border-b-0">
                    {columns.map((col) => {
                      const val = row[col];
                      const isNum = typeof val === "number";
                      return (
                        <td
                          key={col}
                          className={`max-w-[200px] truncate py-1.5 pr-3 ${isNum ? "text-right font-mono tabular-nums" : "text-ink"}`}
                          title={typeof val === "object" ? JSON.stringify(val) : String(val ?? "")}
                        >
                          {formatCellValue(val)}
                        </td>
                      );
                    })}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Card>
    );
  }

  return null;
  })();

  if (!innerCard) return null;
  return wrap(innerCard);
}

function formatCellValue(v: any): string {
  if (v === null || v === undefined || v === "") return "—";
  if (typeof v === "boolean") return v ? "Yes" : "No";
  if (typeof v === "number") {
    return Number.isInteger(v)
      ? v.toLocaleString("en-IN")
      : v.toLocaleString("en-IN", { maximumFractionDigits: 2 });
  }
  if (typeof v === "object") return JSON.stringify(v);
  return String(v);
}

function humanizeCol(col: string): string {
  return col
    .replace(/_/g, " ")
    .replace(/\b\w/g, (c) => c.toUpperCase());
}

function inr(v: any): string {
  const n = Number(v);
  if (!Number.isFinite(n)) return "—";
  return `₹${n.toLocaleString("en-IN", { minimumFractionDigits: 2, maximumFractionDigits: 2 })}`;
}
