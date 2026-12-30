import React, { useMemo, useState } from "react";
import { ArrowDown, ArrowUp, Download, Loader2, X } from "lucide-react";
import {
  downloadExportFile,
  generateCustomExport,
  type ExportColumnConfig,
} from "../lib/api";
import { Badge, Button, Input } from "./ui/primitives";

export type ExportFormat = "pdf" | "xlsx" | "docx" | "csv" | "json" | "txt" | "xml";

export const EXPORT_FORMATS: { id: ExportFormat; label: string; ext: string }[] = [
  { id: "pdf", label: "PDF", ext: ".pdf" },
  { id: "xlsx", label: "Excel", ext: ".xlsx" },
  { id: "docx", label: "Word / Docs", ext: ".docx" },
  { id: "csv", label: "CSV", ext: ".csv" },
  { id: "json", label: "JSON", ext: ".json" },
  { id: "txt", label: "Plain TXT", ext: ".txt" },
  { id: "xml", label: "XML", ext: ".xml" },
];

const DATE_PRESETS: { label: string; value: string }[] = [
  { label: "Keep original", value: "" },
  { label: "India (DD-MM-YYYY)", value: "DD-MM-YYYY" },
  { label: "India 12h (DD-MM-YYYY hh:mm A)", value: "DD-MM-YYYY hh:mm A" },
  { label: "India 24h (DD-MM-YYYY HH:mm)", value: "DD-MM-YYYY HH:mm" },
  { label: "Short Year (DD-MM-YY)", value: "DD-MM-YY" },
  { label: "Short Year + Time (DD-MM-YY HH:mm)", value: "DD-MM-YY HH:mm" },
  { label: "ISO Date-Time (YYYY-MM-DD HH:mm)", value: "YYYY-MM-DD HH:mm" },
  { label: "ISO Date (YYYY-MM-DD)", value: "YYYY-MM-DD" },
  { label: "Day & Time Only (DD HH:mm)", value: "DD HH:mm" },
  { label: "Day & 12h Time (DD hh:mm A)", value: "DD hh:mm A" },
  { label: "Month Name (DD MMM YY)", value: "DD MMM YY" },
  { label: "Time Only (hh:mm A)", value: "hh:mm A" },
  { label: "2-Digit Year Only (YY)", value: "YY" },
];

function humanize(col: string): string {
  return col
    .split("_")
    .filter(Boolean)
    .map((w) => {
      const low = w.toLowerCase();
      if (["uhid", "ip", "op", "id", "no", "tat", "gst", "po", "grn", "mrp"].includes(low)) {
        return low.toUpperCase();
      }
      return w[0].toUpperCase() + w.slice(1);
    })
    .join(" ");
}

function isDateLikeCol(col: string): boolean {
  const low = col.toLowerCase();
  return (
    low.includes("date") ||
    low.includes("time") ||
    low.endsWith("_dt") ||
    low.includes("discharg") ||
    low.includes("admiss") ||
    low.includes("visit")
  );
}

const MONTHS_SHORT = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const MONTHS_LONG = [
  "January", "February", "March", "April", "May", "June",
  "July", "August", "September", "October", "November", "December",
];

function parsePreviewDate(raw: string): Date | null {
  const s = (raw || "").trim();
  if (!s || /^\d+$/.test(s)) return null;
  let m = s.match(/^(\d{4})-(\d{2})-(\d{2})(?:[T ](\d{2}):(\d{2})(?::(\d{2}))?)?/);
  if (m) {
    return new Date(+m[1], +m[2] - 1, +m[3], +(m[4] || 0), +(m[5] || 0), +(m[6] || 0));
  }
  m = s.match(/^(\d{2})[-/](\d{2})[-/](\d{2,4})(?:\s+(\d{1,2}):(\d{2})(?::(\d{2}))?\s*(AM|PM|am|pm)?)?/);
  if (m) {
    let yr = +m[3];
    if (yr < 100) yr += 2000;
    let hr = +(m[4] || 0);
    const ap = (m[7] || "").toUpperCase();
    if (ap === "PM" && hr < 12) hr += 12;
    if (ap === "AM" && hr === 12) hr = 0;
    return new Date(yr, +m[2] - 1, +m[1], hr, +(m[5] || 0), +(m[6] || 0));
  }
  return null;
}

function previewFormatDate(raw: string, pattern: string): string {
  if (!pattern.trim()) return raw;
  const dt = parsePreviewDate(raw);
  if (!dt || Number.isNaN(dt.getTime())) return raw;
  const p2 = (n: number) => String(n).padStart(2, "0");
  const hr24 = dt.getHours();
  const hr12 = hr24 % 12 || 12;
  const ampm = hr24 >= 12 ? "PM" : "AM";
  return pattern.replace(
    /YYYY|yyyy|YY|yy|MMMM|mmmm|MMM|mmm|MM|DD|dd|HH|hh|mm|ss|M|D|H|h|A|a/g,
    (tok) => {
      switch (tok) {
        case "YYYY":
        case "yyyy": return String(dt.getFullYear());
        case "YY":
        case "yy": return String(dt.getFullYear()).slice(-2);
        case "MMMM":
        case "mmmm": return MONTHS_LONG[dt.getMonth()];
        case "MMM":
        case "mmm": return MONTHS_SHORT[dt.getMonth()];
        case "MM": return p2(dt.getMonth() + 1);
        case "M": return String(dt.getMonth() + 1);
        case "DD":
        case "dd": return p2(dt.getDate());
        case "D": return String(dt.getDate());
        case "HH": return p2(hr24);
        case "H": return String(hr24);
        case "hh": return p2(hr12);
        case "h": return String(hr12);
        case "mm": return p2(dt.getMinutes());
        case "ss": return p2(dt.getSeconds());
        case "A": return ampm;
        case "a": return ampm.toLowerCase();
        default: return tok;
      }
    }
  );
}

export function extractCardRows(card: any): Record<string, any>[] {
  if (!card) return [];
  const d = card.data;
  if (Array.isArray(d)) return d.filter((r) => r && typeof r === "object");
  if (!d || typeof d !== "object") return [];
  if (card.type === "patient_profile") {
    return [
      {
        uhid: d.uhid ?? "",
        patient_name: d.patient_name ?? "",
        age: d.age ?? "",
        gender: d.gender ?? "",
        patient_type: d.patient_type ?? d.classification ?? "",
        currently_admitted: Boolean(d.currently_admitted),
        op_visits: Array.isArray(d.op_history) ? d.op_history.length : 0,
        ip_admissions: Array.isArray(d.ip_history) ? d.ip_history.length : 0,
        lab_orders: Array.isArray(d.lab_orders) ? d.lab_orders.length : 0,
      },
    ];
  }
  if (card.type === "lab_results" || card.type === "lab_detail") {
    return d.results || d.analytes || [];
  }
  if (card.type === "op_stats") {
    return Array.isArray(d.by_department) && d.by_department.length > 0 ? d.by_department : [d];
  }
  if (card.type === "ip_census") {
    return Array.isArray(d.rows) && d.rows.length > 0 ? d.rows : d.totals ? [d.totals] : [];
  }
  if (card.type === "pharmacy_sales") {
    return Array.isArray(d.by_store) ? d.by_store : d.totals ? [d.totals] : [];
  }
  if (card.type === "billing_stats") {
    return ["op_billing", "ip_billing", "advances", "concessions_and_refunds"]
      .filter((k) => d[k] && typeof d[k] === "object")
      .map((k) => ({ section: k, ...d[k] }));
  }
  if (card.type === "chart") {
    const labels: any[] = Array.isArray(d.labels) ? d.labels : [];
    const values: any[] = Array.isArray(d.values) ? d.values : [];
    return labels.map((l, i) => ({ label: l, value: values[i] ?? "" }));
  }
  return [d];
}

interface ColState {
  source: string;
  label: string;
  enabled: boolean;
  date_format: string;
}

export function ExportModal({
  card,
  onClose,
}: {
  card: any;
  onClose: () => void;
}) {
  const rows = useMemo(() => extractCardRows(card), [card]);
  const allKeys = useMemo(() => {
    const set: string[] = [];
    for (const r of rows) {
      for (const k of Object.keys(r)) {
        if (!set.includes(k)) set.push(k);
      }
    }
    return set;
  }, [rows]);

  const [format, setFormat] = useState<ExportFormat>("xlsx");
  const [title, setTitle] = useState<string>(card?.title || "APH_HIS_Export");
  const [globalDateFormat, setGlobalDateFormat] = useState<string>("");
  const [cols, setCols] = useState<ColState[]>(() =>
    allKeys.map((k) => ({
      source: k,
      label: humanize(k),
      enabled: true,
      date_format: "",
    }))
  );
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const move = (idx: number, dir: -1 | 1) => {
    setCols((prev) => {
      const next = [...prev];
      const swap = idx + dir;
      if (swap < 0 || swap >= next.length) return prev;
      [next[idx], next[swap]] = [next[swap], next[idx]];
      return next;
    });
  };

  const activeCols = cols.filter((c) => c.enabled);

  const handleDownload = async () => {
    if (activeCols.length === 0) {
      setErr("Select at least one column to export.");
      return;
    }
    setErr(null);
    setBusy(true);
    try {
      const columnSpecs: ExportColumnConfig[] = activeCols.map((c) => ({
        source: c.source,
        label: c.label.trim() || humanize(c.source),
        ...(c.date_format.trim() ? { date_format: c.date_format.trim() } : {}),
      }));
      const meta = await generateCustomExport({
        format,
        title: title.trim() || "APH_HIS_Export",
        rows,
        columns: columnSpecs,
        ...(globalDateFormat.trim() ? { date_format: globalDateFormat.trim() } : {}),
      });
      await downloadExportFile(meta.download_url, meta.filename);
      onClose();
    } catch (e: any) {
      setErr(e?.message || "Failed to generate export file.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4"
      role="dialog"
      aria-modal="true"
      aria-label="Customize export"
    >
      <div className="flex max-h-[90dvh] w-full max-w-3xl flex-col overflow-hidden rounded-2xl border border-line bg-surface shadow-xl">
        <div className="flex items-center justify-between border-b border-line px-5 py-3.5">
          <div>
            <h3 className="text-sm font-semibold text-ink">Customize & Export Table</h3>
            <p className="text-[11px] text-muted">
              Choose format, pick/rename/reorder columns, and format dates in any India or custom pattern ({rows.length} rows).
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg p-1.5 text-muted hover:bg-hover hover:text-ink"
            aria-label="Close"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="flex-1 overflow-y-auto px-5 py-4 space-y-4 text-xs">
          {/* Format Picker */}
          <div className="space-y-1.5">
            <label className="font-semibold text-ink">File format</label>
            <div className="flex flex-wrap gap-1.5">
              {EXPORT_FORMATS.map((f) => (
                <button
                  key={f.id}
                  type="button"
                  onClick={() => setFormat(f.id)}
                  className={`rounded-lg border px-3 py-1.5 font-medium transition-colors ${
                    format === f.id
                      ? "border-accent bg-accent text-accent-ink"
                      : "border-linestrong bg-canvas text-ink hover:bg-hover"
                  }`}
                >
                  {f.label} <span className="opacity-70">{f.ext}</span>
                </button>
              ))}
            </div>
          </div>

          {/* Title + Global Date Format */}
          <div className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1">
              <label className="font-semibold text-ink">Title / filename</label>
              <Input value={title} onChange={(e) => setTitle(e.target.value)} />
            </div>
            <div className="space-y-1">
              <label className="font-semibold text-ink">Date & time format (all date columns)</label>
              <div className="flex gap-1.5">
                <select
                  value={DATE_PRESETS.some((p) => p.value === globalDateFormat) ? globalDateFormat : "__custom__"}
                  onChange={(e) => {
                    if (e.target.value !== "__custom__") setGlobalDateFormat(e.target.value);
                  }}
                  className="h-9 flex-1 rounded-lg border border-linestrong bg-surface px-2 text-xs text-ink"
                >
                  {DATE_PRESETS.map((p) => (
                    <option key={p.label} value={p.value}>{p.label}</option>
                  ))}
                  {!DATE_PRESETS.some((p) => p.value === globalDateFormat) && (
                    <option value="__custom__">Custom pattern</option>
                  )}
                </select>
              </div>
              <Input
                value={globalDateFormat}
                onChange={(e) => setGlobalDateFormat(e.target.value)}
                placeholder="Or type custom e.g. YYYY-MM-DD HH:mm, DD-MM-YY, DD HH:mm"
                className="h-8 font-mono text-[11px]"
              />
            </div>
          </div>

          {/* Column Selection / Order / Rename */}
          <div className="space-y-1.5">
            <div className="flex items-center justify-between">
              <label className="font-semibold text-ink">Columns (include, reorder, rename, date override)</label>
              <div className="flex gap-2 text-[11px]">
                <button
                  type="button"
                  onClick={() => setCols((prev) => prev.map((c) => ({ ...c, enabled: true })))}
                  className="text-accent hover:underline"
                >
                  All
                </button>
                <button
                  type="button"
                  onClick={() => setCols((prev) => prev.map((c) => ({ ...c, enabled: false })))}
                  className="text-muted hover:underline"
                >
                  None
                </button>
              </div>
            </div>
            <div className="max-h-52 overflow-y-auto rounded-xl border border-line bg-canvas divide-y divide-line">
              {cols.map((col, idx) => (
                <div key={col.source} className="grid grid-cols-[auto_1fr_1fr_1fr_auto] items-center gap-2 px-3 py-1.5">
                  <input
                    type="checkbox"
                    checked={col.enabled}
                    onChange={(e) =>
                      setCols((prev) => prev.map((c, i) => (i === idx ? { ...c, enabled: e.target.checked } : c)))
                    }
                    className="h-3.5 w-3.5 accent-[var(--accent)]"
                  />
                  <span className="truncate font-mono text-[11px] text-muted" title={col.source}>
                    {col.source}
                    {isDateLikeCol(col.source) && <Badge tone="accent" className="ml-1.5 text-[10px]">date</Badge>}
                  </span>
                  <Input
                    value={col.label}
                    onChange={(e) =>
                      setCols((prev) => prev.map((c, i) => (i === idx ? { ...c, label: e.target.value } : c)))
                    }
                    placeholder="Header name"
                    className="h-7 text-[11px]"
                  />
                  <Input
                    value={col.date_format}
                    onChange={(e) =>
                      setCols((prev) => prev.map((c, i) => (i === idx ? { ...c, date_format: e.target.value } : c)))
                    }
                    placeholder={isDateLikeCol(col.source) ? "Date fmt override" : "Optional date fmt"}
                    className="h-7 font-mono text-[10.5px]"
                  />
                  <div className="flex items-center gap-0.5">
                    <button
                      type="button"
                      onClick={() => move(idx, -1)}
                      disabled={idx === 0}
                      className="rounded p-1 text-muted hover:bg-hover disabled:opacity-30"
                      aria-label="Move column up"
                    >
                      <ArrowUp className="h-3 w-3" />
                    </button>
                    <button
                      type="button"
                      onClick={() => move(idx, 1)}
                      disabled={idx === cols.length - 1}
                      className="rounded p-1 text-muted hover:bg-hover disabled:opacity-30"
                      aria-label="Move column down"
                    >
                      <ArrowDown className="h-3 w-3" />
                    </button>
                  </div>
                </div>
              ))}
            </div>
          </div>

          {/* Live Preview */}
          <div className="space-y-1.5">
            <div className="text-[11px] font-semibold text-muted">Live preview (first 5 rows)</div>
            <div className="overflow-x-auto rounded-xl border border-line bg-canvas">
              <table className="w-full border-collapse text-left text-[11px]">
                <thead>
                  <tr className="border-b border-line bg-accent-soft/60">
                    {activeCols.map((c) => (
                      <th key={c.source} className="whitespace-nowrap px-2.5 py-1.5 font-semibold text-ink">
                        {c.label.trim() || humanize(c.source)}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {rows.slice(0, 5).map((r, ri) => (
                    <tr key={ri} className="border-b border-line/60 last:border-b-0">
                      {activeCols.map((c) => {
                        let val = r[c.source] === null || r[c.source] === undefined ? "" : String(r[c.source]);
                        const fmt = c.date_format.trim() || (isDateLikeCol(c.source) ? globalDateFormat.trim() : "");
                        if (fmt) val = previewFormatDate(val, fmt);
                        return (
                          <td key={c.source} className="max-w-[180px] truncate px-2.5 py-1.5 text-ink">
                            {val || "—"}
                          </td>
                        );
                      })}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>

          {err && (
            <div className="rounded-lg border border-red-300 bg-red-50 px-3 py-2 text-xs text-red-700 dark:border-red-900 dark:bg-red-950/50 dark:text-red-300">
              {err}
            </div>
          )}
        </div>

        <div className="flex items-center justify-end gap-2 border-t border-line px-5 py-3">
          <Button variant="secondary" size="sm" onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button size="sm" onClick={handleDownload} disabled={busy || activeCols.length === 0}>
            {busy ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Download className="h-3.5 w-3.5" />}
            Download {EXPORT_FORMATS.find((f) => f.id === format)?.label}
          </Button>
        </div>
      </div>
    </div>
  );
}
