import React, { useState } from "react";
import {
  Download,
  Eye,
  File,
  FileArchive,
  FileAudio,
  FileCode2,
  FileSpreadsheet,
  FileText,
  FileVideo,
  Image as ImageIcon,
  Loader2,
  Presentation,
  X,
} from "lucide-react";
import { cn } from "../lib/utils";
import { FilePreviewModal } from "./FilePreviewModal";

export interface ChatAttachmentItem {
  id: string;
  original_name: string;
  mime_type: string;
  size_bytes: number;
  download_url: string;
  is_image?: boolean;
  extracted_kind?: string;
  char_count?: number;
}

export function formatFileSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(bytes < 10240 ? 1 : 0)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function isPreviewableImage(mime?: string, name?: string): boolean {
  const m = (mime || "").toLowerCase();
  if (["image/png", "image/jpeg", "image/webp", "image/gif"].includes(m)) return true;
  const ext = (name || "").split(".").pop()?.toLowerCase() || "";
  return ["png", "jpg", "jpeg", "webp", "gif"].includes(ext) && (!m || m === "application/octet-stream");
}

function fileBadge(name: string, mime: string) {
  const ext = (name.split(".").pop() || "").toLowerCase();
  const m = (mime || "").toLowerCase();
  if (m.startsWith("image/") || ["png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "heic", "heif", "avif", "svg"].includes(ext)) {
    return { Icon: ImageIcon, label: ext.toUpperCase() || "IMG", tone: "text-sky-500 bg-sky-500/10" };
  }
  if (ext === "pdf" || m === "application/pdf") {
    return { Icon: FileText, label: "PDF", tone: "text-rose-500 bg-rose-500/10" };
  }
  if (["xlsx", "xls", "xlsm", "ods", "csv", "tsv"].includes(ext) || m.includes("spreadsheet") || m.includes("excel") || m === "text/csv") {
    return { Icon: FileSpreadsheet, label: ext.toUpperCase() || "XLS", tone: "text-emerald-600 bg-emerald-500/10 dark:text-emerald-400" };
  }
  if (["doc", "docx", "odt", "rtf"].includes(ext) || m.includes("word")) {
    return { Icon: FileText, label: ext.toUpperCase() || "DOC", tone: "text-blue-600 bg-blue-500/10 dark:text-blue-400" };
  }
  if (["ppt", "pptx", "odp"].includes(ext) || m.includes("presentation")) {
    return { Icon: Presentation, label: ext.toUpperCase() || "PPT", tone: "text-amber-600 bg-amber-500/10 dark:text-amber-400" };
  }
  if (m.startsWith("audio/") || ["mp3", "wav", "m4a", "ogg", "flac", "aac"].includes(ext)) {
    return { Icon: FileAudio, label: ext.toUpperCase() || "AUDIO", tone: "text-violet-500 bg-violet-500/10" };
  }
  if (m.startsWith("video/") || ["mp4", "mov", "avi", "mkv", "webm"].includes(ext)) {
    return { Icon: FileVideo, label: ext.toUpperCase() || "VIDEO", tone: "text-fuchsia-500 bg-fuchsia-500/10" };
  }
  if (["zip", "7z", "tar", "gz", "rar"].includes(ext)) {
    return { Icon: FileArchive, label: ext.toUpperCase() || "ZIP", tone: "text-amber-600 bg-amber-500/10" };
  }
  if (["json", "xml", "yaml", "yml", "sql", "py", "ts", "tsx", "jsx", "rs", "java", "c", "cpp", "go", "html", "css", "md", "txt", "log"].includes(ext) || m.startsWith("text/")) {
    return { Icon: FileCode2, label: ext.toUpperCase() || "TXT", tone: "text-accent bg-accent-soft" };
  }
  return { Icon: File, label: ext ? ext.toUpperCase().slice(0, 5) : "FILE", tone: "text-muted bg-hover" };
}

export function PendingAttachmentChip({
  name,
  mime,
  size,
  previewUrl,
  uploading,
  error,
  onRemove,
  onPreview,
}: {
  name: string;
  mime: string;
  size: number;
  previewUrl?: string;
  uploading?: boolean;
  error?: string;
  onRemove: () => void;
  onPreview?: () => void;
}) {
  const { Icon, label, tone } = fileBadge(name, mime);
  return (
    <div
      onClick={() => {
        if (!error && onPreview) onPreview();
      }}
      className={cn(
        "glass-chip group relative flex max-w-[230px] items-center gap-2 rounded-[14px] border px-2 py-1.5 text-left transition-all",
        error ? "border-red-400/50 bg-red-500/10" : "border-line/70",
        !error && onPreview && "cursor-pointer hover:border-accent/50"
      )}
      title={error || (onPreview ? `Click to preview ${name}` : name)}
    >
      {previewUrl ? (
        <img
          src={previewUrl}
          alt={name}
          className="h-9 w-9 shrink-0 rounded-[10px] border border-line/50 object-cover"
        />
      ) : (
        <span className={cn("flex h-9 w-9 shrink-0 items-center justify-center rounded-[10px]", tone)}>
          {uploading ? <Loader2 className="h-4 w-4 animate-spin" /> : <Icon className="h-4 w-4" />}
        </span>
      )}
      <div className="min-w-0 flex-1 pr-4">
        <div className="truncate text-[11.5px] font-semibold leading-tight text-ink">{name}</div>
        <div className={cn("mt-0.5 truncate text-[10px] leading-none", error ? "text-red-500" : "text-subtle")}>
          {error ? error : uploading ? "Uploading..." : `${label} · ${formatFileSize(size)}`}
        </div>
      </div>
      <button
        type="button"
        onClick={(e) => {
          e.stopPropagation();
          onRemove();
        }}
        aria-label={`Remove ${name}`}
        className="absolute right-1 top-1 flex h-5 w-5 items-center justify-center rounded-full bg-surface/80 text-subtle transition-colors hover:bg-red-500/15 hover:text-red-500"
      >
        <X className="h-3 w-3" />
      </button>
    </div>
  );
}

export function MessageAttachmentList({
  items,
  align = "end",
}: {
  items: ChatAttachmentItem[];
  align?: "start" | "end";
}) {
  const [previewIdx, setPreviewIdx] = useState<number | null>(null);
  if (!items || items.length === 0) return null;

  return (
    <>
      <div className={cn("flex flex-wrap gap-2", align === "end" ? "justify-end" : "justify-start")}>
        {items.map((item, idx) => {
          const isImg = item.is_image ?? isPreviewableImage(item.mime_type, item.original_name);
          const { Icon, label, tone } = fileBadge(item.original_name, item.mime_type);
          const dlHref = `${item.download_url}${item.download_url.includes("?") ? "&" : "?"}download=1`;

          if (isImg) {
            return (
              <div
                key={item.id}
                className="group relative overflow-hidden rounded-[16px] border border-line/70 bg-surface/70 shadow-sm"
              >
                <button
                  type="button"
                  onClick={() => setPreviewIdx(idx)}
                  className="block focus:outline-none"
                  title={`Open full-screen preview: ${item.original_name}`}
                >
                  <img
                    src={item.download_url}
                    alt={item.original_name}
                    loading="lazy"
                    className="max-h-44 max-w-[220px] object-cover transition-transform duration-300 group-hover:scale-[1.03]"
                  />
                  <span className="pointer-events-none absolute inset-0 flex items-center justify-center bg-black/0 transition-colors group-hover:bg-black/25">
                    <span className="flex h-8 w-8 items-center justify-center rounded-full bg-black/60 text-white opacity-0 backdrop-blur-sm transition-opacity group-hover:opacity-100">
                      <Eye className="h-4 w-4" />
                    </span>
                  </span>
                </button>
                <a
                  href={dlHref}
                  download={item.original_name}
                  onClick={(e) => e.stopPropagation()}
                  className="absolute bottom-1.5 right-1.5 flex items-center gap-1 rounded-full bg-black/65 px-2 py-1 text-[10px] font-medium text-white backdrop-blur-sm transition-opacity hover:bg-black/85 sm:opacity-0 sm:group-hover:opacity-100"
                  title={`Download ${item.original_name}`}
                >
                  <Download className="h-3 w-3" />
                  {formatFileSize(item.size_bytes)}
                </a>
              </div>
            );
          }

          return (
            <div
              key={item.id}
              onClick={() => setPreviewIdx(idx)}
              role="button"
              tabIndex={0}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.preventDefault();
                  setPreviewIdx(idx);
                }
              }}
              className="glass-chip group flex max-w-[280px] cursor-pointer items-center gap-2.5 rounded-[16px] border border-line/70 px-3 py-2 text-left transition-all hover:border-accent/60 hover:shadow-md"
              title={`Click to preview ${item.original_name}`}
            >
              <span className={cn("flex h-9 w-9 shrink-0 items-center justify-center rounded-[11px]", tone)}>
                <Icon className="h-4 w-4" />
              </span>
              <div className="min-w-0 flex-1">
                <div className="truncate text-[12px] font-semibold text-ink group-hover:text-accent">
                  {item.original_name}
                </div>
                <div className="mt-0.5 flex items-center gap-1.5 text-[10px] text-subtle">
                  <span>{label} · {formatFileSize(item.size_bytes)}</span>
                  <span className="font-semibold text-accent opacity-80 group-hover:opacity-100">· Preview</span>
                </div>
              </div>
              <a
                href={dlHref}
                download={item.original_name}
                onClick={(e) => e.stopPropagation()}
                aria-label={`Download ${item.original_name}`}
                title={`Download ${item.original_name}`}
                className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full text-subtle transition-colors hover:bg-accent-soft hover:text-accent"
              >
                <Download className="h-3.5 w-3.5" />
              </a>
            </div>
          );
        })}
      </div>

      <FilePreviewModal
        items={items}
        index={previewIdx}
        onIndexChange={(next) => setPreviewIdx(next)}
        onClose={() => setPreviewIdx(null)}
      />
    </>
  );
}
