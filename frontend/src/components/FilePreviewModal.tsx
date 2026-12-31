import React, { useEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import {
  Check,
  ChevronLeft,
  ChevronRight,
  Copy,
  Download,
  ExternalLink,
  File,
  FileArchive,
  FileAudio,
  FileCode2,
  FileSpreadsheet,
  FileText,
  FileVideo,
  Image as ImageIcon,
  Loader2,
  Maximize2,
  Presentation,
  RotateCw,
  Search,
  X,
  ZoomIn,
  ZoomOut,
} from "lucide-react";
import { apiFetch } from "../lib/api";
import { cn } from "../lib/utils";
import type { ChatAttachmentItem } from "./AttachmentChip";

interface SheetData {
  name: string;
  row_count: number;
  rows: string[][];
}

interface SlideData {
  slide?: number;
  text: string;
}

interface PreviewPayload {
  kind: "image" | "pdf" | "audio" | "video" | "sheets" | "document" | "slides" | "text" | "unsupported";
  filename?: string;
  mime_type?: string;
  size_bytes?: number;
  sha256?: string | null;
  language?: string;
  text?: string;
  note?: string;
  message?: string;
  sheets?: SheetData[];
  sheet_count?: number;
  total_rows?: number;
  slides?: SlideData[];
  slide_count?: number;
  download_url?: string;
}

function fmtSize(bytes?: number): string {
  if (!bytes || !Number.isFinite(bytes) || bytes <= 0) return "";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(bytes < 10240 ? 1 : 0)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function guessKind(item: ChatAttachmentItem): PreviewPayload["kind"] {
  const ext = (item.original_name.split(".").pop() || "").toLowerCase();
  const mime = (item.mime_type || "").toLowerCase();
  if (["image/png", "image/jpeg", "image/webp", "image/gif"].includes(mime) || ["png", "jpg", "jpeg", "webp", "gif"].includes(ext)) {
    return "image";
  }
  if (ext === "pdf" || mime === "application/pdf") return "pdf";
  if (["audio/mpeg", "audio/wav", "audio/x-wav", "audio/ogg", "audio/mp4", "audio/x-m4a", "audio/webm"].includes(mime) || ["mp3", "wav", "m4a", "ogg"].includes(ext)) {
    return "audio";
  }
  if (["video/mp4", "video/webm"].includes(mime) || ["mp4", "webm"].includes(ext)) return "video";
  if (["xlsx", "xlsm", "csv", "tsv"].includes(ext)) return "sheets";
  if (["docx", "odt", "ods", "odp"].includes(ext)) return "document";
  if (ext === "pptx") return "slides";
  if (["txt", "md", "markdown", "json", "xml", "yaml", "yml", "toml", "ini", "cfg", "conf", "log", "sql", "py", "ts", "tsx", "jsx", "rs", "java", "c", "cpp", "h", "go", "css", "html", "htm", "rtf", "tex", "svg"].includes(ext) || mime.startsWith("text/")) {
    return "text";
  }
  return "unsupported";
}

function kindMeta(name: string, mime: string) {
  const ext = (name.split(".").pop() || "").toLowerCase();
  const m = (mime || "").toLowerCase();
  if (m.startsWith("image/") || ["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "heic", "heif", "avif", "svg"].includes(ext)) {
    return { Icon: ImageIcon, label: ext.toUpperCase() || "IMAGE", badge: "bg-sky-500/20 text-sky-200 border-sky-400/30" };
  }
  if (ext === "pdf" || m === "application/pdf") {
    return { Icon: FileText, label: "PDF", badge: "bg-rose-500/20 text-rose-200 border-rose-400/30" };
  }
  if (["xlsx", "xls", "xlsm", "ods", "csv", "tsv"].includes(ext) || m.includes("spreadsheet") || m.includes("excel")) {
    return { Icon: FileSpreadsheet, label: ext.toUpperCase() || "SHEET", badge: "bg-emerald-500/20 text-emerald-200 border-emerald-400/30" };
  }
  if (["doc", "docx", "odt", "rtf"].includes(ext) || m.includes("word")) {
    return { Icon: FileText, label: ext.toUpperCase() || "DOC", badge: "bg-blue-500/20 text-blue-200 border-blue-400/30" };
  }
  if (["ppt", "pptx", "odp"].includes(ext) || m.includes("presentation")) {
    return { Icon: Presentation, label: ext.toUpperCase() || "PPT", badge: "bg-amber-500/20 text-amber-200 border-amber-400/30" };
  }
  if (m.startsWith("audio/") || ["mp3", "wav", "m4a", "ogg", "flac", "aac"].includes(ext)) {
    return { Icon: FileAudio, label: ext.toUpperCase() || "AUDIO", badge: "bg-violet-500/20 text-violet-200 border-violet-400/30" };
  }
  if (m.startsWith("video/") || ["mp4", "mov", "avi", "mkv", "webm"].includes(ext)) {
    return { Icon: FileVideo, label: ext.toUpperCase() || "VIDEO", badge: "bg-fuchsia-500/20 text-fuchsia-200 border-fuchsia-400/30" };
  }
  if (["zip", "7z", "tar", "gz", "rar"].includes(ext)) {
    return { Icon: FileArchive, label: ext.toUpperCase() || "ARCHIVE", badge: "bg-amber-500/20 text-amber-200 border-amber-400/30" };
  }
  if (["json", "xml", "yaml", "yml", "sql", "py", "ts", "tsx", "jsx", "rs", "java", "c", "cpp", "go", "html", "css", "md", "txt", "log"].includes(ext) || m.startsWith("text/")) {
    return { Icon: FileCode2, label: ext.toUpperCase() || "TEXT", badge: "bg-teal-500/20 text-teal-200 border-teal-400/30" };
  }
  return { Icon: File, label: ext ? ext.toUpperCase().slice(0, 6) : "FILE", badge: "bg-white/10 text-white/80 border-white/20" };
}

function derivePreviewEndpoint(downloadUrl: string): string | null {
  if (!downloadUrl || downloadUrl.startsWith("blob:") || downloadUrl.startsWith("data:")) return null;
  const clean = downloadUrl.split("?")[0];
  if (clean.endsWith("/download")) {
    return clean.slice(0, -"/download".length) + "/preview";
  }
  return null;
}

export function FilePreviewModal({
  items,
  index,
  onIndexChange,
  onClose,
}: {
  items: ChatAttachmentItem[];
  index: number | null;
  onIndexChange: (next: number) => void;
  onClose: () => void;
}) {
  const item = index !== null ? items[index] ?? null : null;
  const [payload, setPayload] = useState<PreviewPayload | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [zoom, setZoom] = useState(1);
  const [rotation, setRotation] = useState(0);
  const [sheetIdx, setSheetIdx] = useState(0);
  const [tableFilter, setTableFilter] = useState("");
  const [copied, setCopied] = useState(false);

  const canPrev = index !== null && index > 0;
  const canNext = index !== null && index < items.length - 1;

  // Lock page scroll while full-screen modal is open.
  useEffect(() => {
    if (!item) return;
    const prevOverflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      document.body.style.overflow = prevOverflow;
    };
  }, [Boolean(item)]);

  // Reset image/table controls and fetch preview metadata when the active file changes.
  useEffect(() => {
    if (!item) {
      setPayload(null);
      setError(null);
      return;
    }
    setZoom(1);
    setRotation(0);
    setSheetIdx(0);
    setTableFilter("");
    setCopied(false);
    setError(null);

    const localKind = guessKind(item);
    // Images, PDFs, audio, and video render straight from download_url (or blob:).
    if (localKind === "image" || localKind === "pdf" || localKind === "audio" || localKind === "video") {
      setPayload({
        kind: localKind,
        filename: item.original_name,
        mime_type: item.mime_type,
        size_bytes: item.size_bytes,
        download_url: item.download_url,
      });
      setLoading(false);
      return;
    }

    const previewEndpoint = derivePreviewEndpoint(item.download_url);
    let cancelled = false;
    setLoading(true);
    setPayload(null);

    if (previewEndpoint) {
      apiFetch<PreviewPayload>(previewEndpoint)
        .then((res) => {
          if (!cancelled) setPayload(res);
        })
        .catch((err: any) => {
          if (!cancelled) setError(err?.message || "Failed to load file preview.");
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });
    } else if (item.download_url.startsWith("blob:") && (localKind === "text" || item.original_name.toLowerCase().endsWith(".csv") || item.original_name.toLowerCase().endsWith(".tsv"))) {
      fetch(item.download_url)
        .then((r) => r.text())
        .then((txt) => {
          if (cancelled) return;
          setPayload({
            kind: "text",
            filename: item.original_name,
            mime_type: item.mime_type,
            size_bytes: item.size_bytes,
            text: txt.slice(0, 100000),
          });
        })
        .catch(() => {
          if (!cancelled) setError("Could not read local file preview.");
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });
    } else {
      setPayload({
        kind: "unsupported",
        filename: item.original_name,
        mime_type: item.mime_type,
        size_bytes: item.size_bytes,
        message: "Send this message or wait for upload to complete to preview rich Office documents.",
      });
      setLoading(false);
    }

    return () => {
      cancelled = true;
    };
  }, [item?.id, item?.download_url]);

  // Keyboard shortcuts: Esc close, arrows navigate, +/-/0/R for images.
  useEffect(() => {
    if (!item || index === null) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
      else if (e.key === "ArrowLeft" && canPrev) onIndexChange(index - 1);
      else if (e.key === "ArrowRight" && canNext) onIndexChange(index + 1);
      else if (payload?.kind === "image") {
        if (e.key === "+" || e.key === "=") setZoom((z) => Math.min(4, +(z + 0.25).toFixed(2)));
        else if (e.key === "-") setZoom((z) => Math.max(0.25, +(z - 0.25).toFixed(2)));
        else if (e.key === "0") {
          setZoom(1);
          setRotation(0);
        } else if (e.key.toLowerCase() === "r") {
          setRotation((r) => (r + 90) % 360);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [item, index, canPrev, canNext, onClose, onIndexChange, payload?.kind]);

  const activeSheet = payload?.sheets?.[sheetIdx];
  const filteredRows = useMemo(() => {
    const rows = activeSheet?.rows || [];
    const q = tableFilter.trim().toLowerCase();
    if (!q || rows.length <= 1) return rows;
    return [rows[0], ...rows.slice(1).filter((r) => r.some((c) => String(c || "").toLowerCase().includes(q)))];
  }, [activeSheet, tableFilter]);

  if (!item || index === null) return null;

  const { Icon, label, badge } = kindMeta(item.original_name, item.mime_type);
  const dlHref = item.download_url.startsWith("blob:")
    ? item.download_url
    : `${item.download_url}${item.download_url.includes("?") ? "&" : "?"}download=1`;
  const canOpenTab = !item.download_url.startsWith("blob:") && (payload?.kind === "pdf" || payload?.kind === "image");
  const copyText = payload?.text || (payload?.slides ? payload.slides.map((s) => `Slide ${s.slide ?? ""}\n${s.text}`).join("\n\n") : "");

  const handleCopy = async () => {
    if (!copyText) return;
    try {
      await navigator.clipboard.writeText(copyText);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    } catch {
      // ignore clipboard errors
    }
  };

  return createPortal(
    <div
      className="fixed inset-0 z-[9999] flex h-screen w-screen flex-col bg-[#050c14]/95 text-white backdrop-blur-md"
      role="dialog"
      aria-modal="true"
      aria-label={`Preview ${item.original_name}`}
    >
      {/* Top toolbar */}
      <header className="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b border-white/10 bg-[#081320]/90 px-3 py-2.5 sm:px-5">
        <div className="flex min-w-0 items-center gap-2.5">
          <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-white/15 bg-white/10 text-white">
            <Icon className="h-4 w-4" />
          </span>
          <div className="min-w-0">
            <div className="truncate text-sm font-semibold text-white">{item.original_name}</div>
            <div className="mt-0.5 flex flex-wrap items-center gap-1.5 text-[11px] text-white/60">
              <span className={cn("inline-flex items-center rounded-full border px-2 py-0.5 text-[9.5px] font-bold tracking-wider", badge)}>
                {label}
              </span>
              {item.size_bytes > 0 && <span>{fmtSize(item.size_bytes)}</span>}
              {items.length > 1 && (
                <span>· File {index + 1} of {items.length}</span>
              )}
            </div>
          </div>
        </div>

        <div className="flex shrink-0 flex-wrap items-center gap-1.5">
          {payload?.kind === "image" && (
            <div className="mr-1 flex items-center gap-1 rounded-full border border-white/15 bg-white/5 px-1.5 py-1">
              <button
                type="button"
                onClick={() => setZoom((z) => Math.max(0.25, +(z - 0.25).toFixed(2)))}
                className="flex h-7 w-7 items-center justify-center rounded-full text-white/80 hover:bg-white/15 hover:text-white"
                title="Zoom out (-)"
                aria-label="Zoom out"
              >
                <ZoomOut className="h-3.5 w-3.5" />
              </button>
              <span className="min-w-[42px] text-center text-[11px] font-semibold tabular-nums text-white/90">
                {Math.round(zoom * 100)}%
              </span>
              <button
                type="button"
                onClick={() => setZoom((z) => Math.min(4, +(z + 0.25).toFixed(2)))}
                className="flex h-7 w-7 items-center justify-center rounded-full text-white/80 hover:bg-white/15 hover:text-white"
                title="Zoom in (+)"
                aria-label="Zoom in"
              >
                <ZoomIn className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                onClick={() => { setZoom(1); setRotation(0); }}
                className="flex h-7 w-7 items-center justify-center rounded-full text-white/80 hover:bg-white/15 hover:text-white"
                title="Fit to screen (0)"
                aria-label="Fit to screen"
              >
                <Maximize2 className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                onClick={() => setRotation((r) => (r + 90) % 360)}
                className="flex h-7 w-7 items-center justify-center rounded-full text-white/80 hover:bg-white/15 hover:text-white"
                title="Rotate 90° (R)"
                aria-label="Rotate"
              >
                <RotateCw className="h-3.5 w-3.5" />
              </button>
            </div>
          )}

          {copyText && (
            <button
              type="button"
              onClick={handleCopy}
              className="inline-flex h-8 items-center gap-1.5 rounded-full border border-white/15 bg-white/10 px-3 text-xs font-medium text-white transition-colors hover:bg-white/20"
            >
              {copied ? <Check className="h-3.5 w-3.5 text-emerald-400" /> : <Copy className="h-3.5 w-3.5" />}
              <span className="hidden sm:inline">{copied ? "Copied" : "Copy text"}</span>
            </button>
          )}

          {canOpenTab && (
            <a
              href={item.download_url}
              target="_blank"
              rel="noopener noreferrer"
              className="inline-flex h-8 items-center gap-1.5 rounded-full border border-white/15 bg-white/10 px-3 text-xs font-medium text-white transition-colors hover:bg-white/20"
              title="Open in new browser tab"
            >
              <ExternalLink className="h-3.5 w-3.5" />
              <span className="hidden sm:inline">Open tab</span>
            </a>
          )}

          <a
            href={dlHref}
            download={item.original_name}
            className="inline-flex h-8 items-center gap-1.5 rounded-full bg-teal-500 px-3.5 text-xs font-semibold text-white transition-colors hover:bg-teal-400"
          >
            <Download className="h-3.5 w-3.5" />
            <span className="hidden sm:inline">Download</span>
          </a>

          <button
            type="button"
            onClick={onClose}
            aria-label="Close preview"
            title="Close (Esc)"
            className="ml-1 flex h-8 w-8 items-center justify-center rounded-full border border-white/15 bg-white/10 text-white transition-colors hover:bg-red-500/80"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </header>

      {/* Main full-screen preview stage */}
      <div className="relative flex min-h-0 flex-1 overflow-hidden">
        {canPrev && (
          <button
            type="button"
            onClick={() => onIndexChange(index - 1)}
            aria-label="Previous file"
            className="absolute left-3 top-1/2 z-20 flex h-11 w-11 -translate-y-1/2 items-center justify-center rounded-full border border-white/20 bg-black/55 text-white backdrop-blur-sm transition-colors hover:bg-black/80"
          >
            <ChevronLeft className="h-5 w-5" />
          </button>
        )}
        {canNext && (
          <button
            type="button"
            onClick={() => onIndexChange(index + 1)}
            aria-label="Next file"
            className="absolute right-3 top-1/2 z-20 flex h-11 w-11 -translate-y-1/2 items-center justify-center rounded-full border border-white/20 bg-black/55 text-white backdrop-blur-sm transition-colors hover:bg-black/80"
          >
            <ChevronRight className="h-5 w-5" />
          </button>
        )}

        {loading && (
          <div className="flex flex-1 flex-col items-center justify-center gap-3 text-white/75">
            <Loader2 className="h-8 w-8 animate-spin text-teal-400" />
            <span className="text-sm font-medium">Loading preview...</span>
          </div>
        )}

        {!loading && error && (
          <div className="flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center">
            <p className="text-sm font-semibold text-red-300">{error}</p>
            <a
              href={dlHref}
              download={item.original_name}
              className="inline-flex items-center gap-1.5 rounded-full bg-teal-500 px-4 py-2 text-xs font-semibold text-white hover:bg-teal-400"
            >
              <Download className="h-3.5 w-3.5" />
              Download original file
            </a>
          </div>
        )}

        {!loading && !error && payload?.kind === "image" && (
          <div
            className="flex flex-1 items-center justify-center overflow-auto p-4 sm:p-8"
            onClick={(e) => {
              if (e.target === e.currentTarget) onClose();
            }}
          >
            <img
              src={item.download_url}
              alt={item.original_name}
              onClick={() => setZoom((z) => (z === 1 ? 2 : 1))}
              style={{
                transform: `scale(${zoom}) rotate(${rotation}deg)`,
                transformOrigin: "center center",
              }}
              className="max-h-full max-w-full cursor-zoom-in rounded-lg object-contain shadow-2xl transition-transform duration-200"
            />
          </div>
        )}

        {!loading && !error && payload?.kind === "pdf" && (
          <div className="flex flex-1 flex-col bg-[#1b2430]">
            <iframe
              src={`${item.download_url}${item.download_url.includes("#") ? "" : "#view=FitH&toolbar=1"}`}
              title={item.original_name}
              className="h-full w-full flex-1 border-0 bg-white"
            />
          </div>
        )}

        {!loading && !error && payload?.kind === "audio" && (
          <div className="flex flex-1 items-center justify-center p-6">
            <div className="flex w-full max-w-lg flex-col items-center gap-5 rounded-3xl border border-white/15 bg-white/5 p-8 text-center shadow-2xl">
              <span className="flex h-20 w-20 items-center justify-center rounded-3xl bg-violet-500/20 text-violet-300">
                <FileAudio className="h-10 w-10" />
              </span>
              <div className="min-w-0">
                <div className="truncate text-base font-semibold text-white">{item.original_name}</div>
                <div className="mt-1 text-xs text-white/60">{item.mime_type} · {fmtSize(item.size_bytes)}</div>
              </div>
              <audio controls src={item.download_url} className="w-full" />
            </div>
          </div>
        )}

        {!loading && !error && payload?.kind === "video" && (
          <div className="flex flex-1 items-center justify-center p-4 sm:p-8">
            <video
              controls
              playsInline
              src={item.download_url}
              className="max-h-full max-w-full rounded-2xl bg-black shadow-2xl"
            />
          </div>
        )}

        {!loading && !error && payload?.kind === "sheets" && (
          <div className="flex min-h-0 flex-1 flex-col bg-[#0b1521]">
            <div className="flex flex-wrap items-center justify-between gap-2 border-b border-white/10 bg-[#0d1a29] px-4 py-2.5">
              <div className="flex flex-wrap items-center gap-1.5">
                {(payload.sheets || []).map((s, idx) => (
                  <button
                    key={`${s.name}-${idx}`}
                    type="button"
                    onClick={() => { setSheetIdx(idx); setTableFilter(""); }}
                    className={cn(
                      "rounded-full px-3 py-1 text-xs font-semibold transition-colors",
                      sheetIdx === idx
                        ? "bg-emerald-500 text-white"
                        : "bg-white/10 text-white/75 hover:bg-white/20 hover:text-white"
                    )}
                  >
                    {s.name} ({s.row_count})
                  </button>
                ))}
              </div>
              <div className="relative w-full sm:w-64">
                <Search className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-white/45" />
                <input
                  value={tableFilter}
                  onChange={(e) => setTableFilter(e.target.value)}
                  placeholder="Filter rows..."
                  className="h-8 w-full rounded-full border border-white/15 bg-white/5 pl-8 pr-3 text-xs text-white placeholder:text-white/40 focus:border-emerald-400 focus:outline-none"
                />
              </div>
            </div>
            <div className="flex-1 overflow-auto p-3 sm:p-5">
              {filteredRows.length === 0 ? (
                <div className="flex h-full items-center justify-center text-sm text-white/60">No rows found in this sheet.</div>
              ) : (
                <table className="min-w-full border-collapse overflow-hidden rounded-xl border border-white/15 text-left text-xs">
                  <thead className="sticky top-0 z-10 bg-[#12263a] text-white">
                    <tr>
                      <th className="border border-white/10 px-2.5 py-2 text-right font-semibold text-white/50">#</th>
                      {filteredRows[0].map((col, ci) => (
                        <th key={ci} className="whitespace-nowrap border border-white/10 px-3 py-2 font-semibold">
                          {col || `Col ${ci + 1}`}
                        </th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {filteredRows.slice(1).map((row, ri) => (
                      <tr key={ri} className={ri % 2 === 0 ? "bg-white/[0.02]" : "bg-white/[0.05]"}>
                        <td className="border border-white/10 px-2.5 py-1.5 text-right tabular-nums text-white/45">{ri + 1}</td>
                        {filteredRows[0].map((_, ci) => (
                          <td key={ci} className="whitespace-nowrap border border-white/10 px-3 py-1.5 text-white/90">
                            {row[ci] ?? ""}
                          </td>
                        ))}
                      </tr>
                    ))}
                  </tbody>
                </table>
              )}
            </div>
          </div>
        )}

        {!loading && !error && payload?.kind === "document" && (
          <div className="flex-1 overflow-auto bg-[#0f1a26] p-4 sm:p-8">
            <article className="mx-auto min-h-[70vh] max-w-4xl rounded-2xl bg-white p-6 text-slate-900 shadow-2xl sm:p-10">
              <div className="mb-4 border-b border-slate-200 pb-3 text-xs font-semibold uppercase tracking-wider text-slate-500">
                {item.original_name} · Document preview
              </div>
              <pre className="whitespace-pre-wrap break-words font-sans text-[14px] leading-relaxed text-slate-800">
                {payload.text}
              </pre>
            </article>
          </div>
        )}

        {!loading && !error && payload?.kind === "slides" && (
          <div className="flex-1 overflow-auto bg-[#0f1a26] p-4 sm:p-8">
            <div className="mx-auto max-w-4xl space-y-5">
              {(payload.slides || []).map((slide, idx) => (
                <section
                  key={idx}
                  className="rounded-2xl border border-white/15 bg-white p-6 text-slate-900 shadow-xl sm:p-8"
                >
                  <div className="mb-3 inline-flex items-center rounded-full bg-amber-100 px-3 py-0.5 text-[11px] font-bold text-amber-800">
                    Slide {slide.slide ?? idx + 1}
                  </div>
                  <pre className="whitespace-pre-wrap break-words font-sans text-[14px] leading-relaxed text-slate-800">
                    {slide.text || "(No text on this slide)"}
                  </pre>
                </section>
              ))}
            </div>
          </div>
        )}

        {!loading && !error && payload?.kind === "text" && (
          <div className="flex flex-1 flex-col overflow-hidden bg-[#0a131f]">
            {payload.note && (
              <div className="border-b border-amber-400/25 bg-amber-500/10 px-4 py-1.5 text-[11px] text-amber-200">
                {payload.note}
              </div>
            )}
            <div className="flex-1 overflow-auto p-4 sm:p-6">
              <pre className="mx-auto max-w-6xl whitespace-pre-wrap break-words rounded-2xl border border-white/10 bg-[#0d1928] p-5 font-mono text-[12.5px] leading-relaxed text-teal-50 shadow-inner">
                {payload.text}
              </pre>
            </div>
          </div>
        )}

        {!loading && !error && payload?.kind === "unsupported" && (
          <div className="flex flex-1 items-center justify-center p-6">
            <div className="flex w-full max-w-md flex-col items-center gap-4 rounded-3xl border border-white/15 bg-white/5 p-8 text-center shadow-2xl">
              <span className="flex h-16 w-16 items-center justify-center rounded-2xl bg-white/10 text-white">
                <Icon className="h-8 w-8" />
              </span>
              <div>
                <div className="break-all text-base font-semibold text-white">{item.original_name}</div>
                <div className="mt-1 text-xs text-white/60">
                  {payload.mime_type || item.mime_type} {item.size_bytes > 0 ? `· ${fmtSize(item.size_bytes)}` : ""}
                </div>
              </div>
              <p className="text-xs leading-relaxed text-white/75">
                {payload.message || "Preview is not available for this binary format."}
              </p>
              {payload.sha256 && (
                <div className="w-full truncate rounded-xl border border-white/10 bg-black/30 px-3 py-1.5 font-mono text-[10px] text-white/55">
                  SHA-256: {payload.sha256}
                </div>
              )}
              <a
                href={dlHref}
                download={item.original_name}
                className="mt-1 inline-flex items-center gap-2 rounded-full bg-teal-500 px-5 py-2.5 text-xs font-semibold text-white transition-colors hover:bg-teal-400"
              >
                <Download className="h-4 w-4" />
                Download file
              </a>
            </div>
          </div>
        )}
      </div>
    </div>,
    document.body
  );
}
