import React, { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  AlertCircle,
  CheckCircle2,
  Clock,
  Download,
  ExternalLink,
  Image as ImageIcon,
  Loader2,
  RefreshCw,
  Square,
  Upload,
  X,
} from "lucide-react";
import { Badge, Card } from "./ui/primitives";
import { apiFetch, readCsrfToken } from "../lib/api";
import { useAppStore } from "../store/appStore";
import { cn } from "../lib/utils";

export interface ImageJob {
  id: string;
  conversation_id?: string | null;
  user_id?: string;
  provider_id: string;
  prompt: string;
  width: number;
  height: number;
  count: number;
  status: "queued" | "waiting_for_user" | "running" | "completed" | "failed" | "cancelled";
  progress_message?: string | null;
  error_code?: string | null;
  error_message?: string | null;
  attempts?: number;
  image_id?: string | null;
  image_ids?: string[];
  image_url?: string | null;
  download_url?: string | null;
  image_filename?: string | null;
  image_size_bytes?: number | null;
  metadata?: {
    experimental?: boolean;
    requires_user_action?: boolean;
    viewer_url?: string | null;
    browser_status?: string;
  };
  created_at?: string;
  completed_at?: string | null;
}

const PROVIDER_LABELS: Record<string, string> = {
  pollinations: "Pollinations AI",
  "gemini-api": "Gemini Image API",
  "flow-experimental": "Google Flow (Experimental)",
};

const STATUS_META: Record<
  ImageJob["status"],
  { label: string; tone: "neutral" | "accent" | "success" | "danger" | "warn"; spin?: boolean }
> = {
  queued: { label: "Queued", tone: "neutral", spin: true },
  waiting_for_user: { label: "Waiting for user", tone: "warn" },
  running: { label: "Generating", tone: "accent", spin: true },
  completed: { label: "Completed", tone: "success" },
  failed: { label: "Failed", tone: "danger" },
  cancelled: { label: "Cancelled", tone: "neutral" },
};

function fmtKb(bytes?: number | null) {
  if (!bytes || bytes <= 0) return "";
  return bytes < 1024 * 1024
    ? `${Math.max(1, Math.round(bytes / 1024))} KB`
    : `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export const GeneratedImageJobCard: React.FC<{
  initialJob: ImageJob;
  resultNumber?: number;
  onJobUpdated?: (job: ImageJob) => void;
  onRegenerate?: (job: ImageJob) => void;
  compact?: boolean;
}> = ({ initialJob, resultNumber, onJobUpdated, onRegenerate, compact = false }) => {
  const [job, setJob] = useState<ImageJob>(initialJob);
  const [busy, setBusy] = useState<"cancel" | "regen" | "import" | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [previewOpen, setPreviewOpen] = useState(false);
  const fileRef = useRef<HTMLInputElement | null>(null);
  const setActiveView = useAppStore((s) => s.setActiveView);

  useEffect(() => {
    setJob(initialJob);
  }, [initialJob]);

  const isTerminal = job.status === "completed" || job.status === "failed" || job.status === "cancelled";

  // Live SSE progress subscription while job is active.
  useEffect(() => {
    if (!job?.id || isTerminal) return;
    const es = new EventSource(`/api/images/jobs/${encodeURIComponent(job.id)}/events`, {
      withCredentials: true,
    });
    const handleJob = (ev: MessageEvent) => {
      try {
        const next = JSON.parse(ev.data) as ImageJob;
        setJob(next);
        onJobUpdated?.(next);
        if (["completed", "failed", "cancelled"].includes(next.status)) {
          es.close();
        }
      } catch {
        // ignore malformed event chunk
      }
    };
    es.addEventListener("job", handleJob as EventListener);
    es.onerror = () => {
      // EventSource retries automatically; ignore transient disconnects.
    };
    return () => {
      es.removeEventListener("job", handleJob as EventListener);
      es.close();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [job.id, isTerminal]);

  const handleCancel = async () => {
    setBusy("cancel");
    setActionError(null);
    try {
      const updated = await apiFetch<ImageJob>(`/api/images/jobs/${encodeURIComponent(job.id)}/cancel`, {
        method: "POST",
      });
      setJob(updated);
      onJobUpdated?.(updated);
    } catch (e: any) {
      setActionError(e?.message || "Could not cancel job.");
    } finally {
      setBusy(null);
    }
  };

  const handleRegenerate = async () => {
    if (onRegenerate) {
      onRegenerate(job);
      return;
    }
    setBusy("regen");
    setActionError(null);
    try {
      const next = await apiFetch<ImageJob>("/api/images/generate", {
        method: "POST",
        body: JSON.stringify({
          prompt: job.prompt,
          provider: job.provider_id,
          conversation_id: job.conversation_id || undefined,
          width: job.width || 1024,
          height: job.height || 1024,
          count: job.count || 1,
        }),
      });
      setJob(next);
      onJobUpdated?.(next);
    } catch (e: any) {
      setActionError(e?.message || "Regeneration failed.");
    } finally {
      setBusy(null);
    }
  };

  const handleImportFile = async (file: File) => {
    setBusy("import");
    setActionError(null);
    try {
      const fd = new FormData();
      fd.append("file", file);
      const headers = new Headers();
      const csrf = readCsrfToken();
      if (csrf) headers.set("X-CSRF-Token", csrf);
      const res = await fetch(`/api/images/jobs/${encodeURIComponent(job.id)}/import`, {
        method: "POST",
        body: fd,
        headers,
        credentials: "include",
      });
      const json = await res.json();
      if (!res.ok || !json?.success) {
        throw new Error(json?.error?.message || "Image import failed.");
      }
      setJob(json.data as ImageJob);
      onJobUpdated?.(json.data as ImageJob);
    } catch (e: any) {
      setActionError(e?.message || "Image import failed.");
    } finally {
      setBusy(null);
      if (fileRef.current) fileRef.current.value = "";
    }
  };

  const sm = STATUS_META[job.status] || STATUS_META.queued;
  const provLabel = PROVIDER_LABELS[job.provider_id] || job.provider_id;
  const viewerUrl = job.metadata?.viewer_url || null;

  return (
    <Card className={cn("overflow-hidden border-accent/35 p-3.5", compact && "p-3")}>
      <div className="mb-2.5 flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap items-center gap-1.5 text-xs font-semibold text-ink">
          {resultNumber && <Badge tone="accent">#{resultNumber}</Badge>}
          <ImageIcon className="h-3.5 w-3.5 text-accent" />
          <span>{provLabel}</span>
          {job.provider_id === "flow-experimental" && <Badge tone="warn">Experimental</Badge>}
          <Badge tone={sm.tone}>
            <span className="inline-flex items-center gap-1">
              {sm.spin && <Loader2 className="h-3 w-3 animate-spin" />}
              {job.status === "completed" && <CheckCircle2 className="h-3 w-3" />}
              {job.status === "waiting_for_user" && <Clock className="h-3 w-3" />}
              {job.status === "failed" && <AlertCircle className="h-3 w-3" />}
              {sm.label}
            </span>
          </Badge>
        </div>
        <span className="text-[10.5px] tabular-nums text-subtle">
          {job.width}×{job.height}
          {job.image_size_bytes ? ` · ${fmtKb(job.image_size_bytes)}` : ""}
        </span>
      </div>

      {job.status === "completed" && job.image_url && (
        <div className="mb-2.5 overflow-hidden rounded-xl border border-line/70 bg-black/10">
          <button
            type="button"
            onClick={() => setPreviewOpen(true)}
            className="group relative block w-full cursor-zoom-in overflow-hidden"
            title="Click for full-screen preview"
          >
            <img
              src={job.image_url}
              alt={job.prompt}
              className={cn(
                "mx-auto w-full object-contain transition-transform duration-300 group-hover:scale-[1.01]",
                compact ? "max-h-56" : "max-h-80"
              )}
              loading="lazy"
            />
          </button>
        </div>
      )}

      {job.progress_message && job.status !== "completed" && job.status !== "failed" && (
        <p className="mb-2 text-xs text-muted">{job.progress_message}</p>
      )}

      {(job.error_message || actionError) && (
        <div className="mb-2 rounded-xl border border-rose-500/35 bg-rose-500/10 px-2.5 py-2 text-xs text-rose-300">
          {actionError || job.error_message}
        </div>
      )}

      <p className="mb-2.5 line-clamp-2 text-[11.5px] leading-relaxed text-muted" title={job.prompt}>
        {job.prompt}
      </p>

      <div className="flex flex-wrap items-center gap-2">
        {job.status === "completed" && job.download_url && (
          <a
            href={job.download_url}
            download={job.image_filename || `image-${job.id.slice(0, 8)}.png`}
            className="glass-chip inline-flex items-center gap-1.5 rounded-xl px-2.5 py-1.5 text-[11.5px] font-medium text-ink transition hover:border-accent/50"
          >
            <Download className="h-3.5 w-3.5" />
            Download
          </a>
        )}

        <button
          type="button"
          onClick={() => void handleRegenerate()}
          disabled={busy !== null}
          className="glass-chip inline-flex items-center gap-1.5 rounded-xl px-2.5 py-1.5 text-[11.5px] font-medium text-ink transition hover:border-accent/50 disabled:opacity-50"
        >
          {busy === "regen" ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <RefreshCw className="h-3.5 w-3.5" />}
          Regenerate
        </button>

        {!isTerminal && (
          <button
            type="button"
            onClick={() => void handleCancel()}
            disabled={busy !== null}
            className="glass-chip inline-flex items-center gap-1.5 rounded-xl px-2.5 py-1.5 text-[11.5px] font-medium text-rose-400 transition hover:border-rose-500/50 disabled:opacity-50"
          >
            {busy === "cancel" ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Square className="h-3 w-3" />}
            Cancel
          </button>
        )}

        {job.status === "waiting_for_user" && (
          <>
            <button
              type="button"
              onClick={() => setActiveView("images")}
              className="glass-chip inline-flex items-center gap-1.5 rounded-xl px-2.5 py-1.5 text-[11.5px] font-medium text-accent transition hover:border-accent/50"
            >
              <ExternalLink className="h-3.5 w-3.5" />
              Open Image Studio
            </button>
            {viewerUrl && (
              <a
                href={viewerUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="glass-chip inline-flex items-center gap-1.5 rounded-xl px-2.5 py-1.5 text-[11.5px] font-medium text-ink transition hover:border-accent/50"
              >
                <ExternalLink className="h-3.5 w-3.5" />
                Flow Browser
              </a>
            )}
            <button
              type="button"
              onClick={() => fileRef.current?.click()}
              disabled={busy !== null}
              className="glass-chip inline-flex items-center gap-1.5 rounded-xl px-2.5 py-1.5 text-[11.5px] font-medium text-ink transition hover:border-accent/50 disabled:opacity-50"
            >
              {busy === "import" ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Upload className="h-3.5 w-3.5" />}
              Import image
            </button>
            <input
              ref={fileRef}
              type="file"
              accept="image/png,image/jpeg,image/webp,image/gif"
              className="hidden"
              onChange={(e) => {
                const f = e.target.files?.[0];
                if (f) void handleImportFile(f);
              }}
            />
          </>
        )}
      </div>

      {previewOpen &&
        job.image_url &&
        createPortal(
          <div
            className="fixed inset-0 z-[9999] flex flex-col bg-slate-950/92 backdrop-blur-md"
            onClick={() => setPreviewOpen(false)}
          >
            <div
              className="flex items-center justify-between border-b border-white/10 px-4 py-3 text-white"
              onClick={(e) => e.stopPropagation()}
            >
              <div className="min-w-0">
                <div className="truncate text-sm font-semibold">{job.image_filename || provLabel}</div>
                <div className="truncate text-[11px] text-white/60">{job.prompt}</div>
              </div>
              <div className="flex items-center gap-2">
                {job.download_url && (
                  <a
                    href={job.download_url}
                    download={job.image_filename || `image-${job.id.slice(0, 8)}.png`}
                    className="inline-flex items-center gap-1.5 rounded-xl border border-white/20 bg-white/10 px-3 py-1.5 text-xs font-medium text-white hover:bg-white/20"
                  >
                    <Download className="h-3.5 w-3.5" />
                    Download
                  </a>
                )}
                <button
                  type="button"
                  onClick={() => setPreviewOpen(false)}
                  aria-label="Close preview"
                  className="flex h-8 w-8 items-center justify-center rounded-xl border border-white/20 bg-white/10 text-white hover:bg-white/20"
                >
                  <X className="h-4 w-4" />
                </button>
              </div>
            </div>
            <div
              className="flex flex-1 items-center justify-center overflow-auto p-6"
              onClick={() => setPreviewOpen(false)}
            >
              <img
                src={job.image_url}
                alt={job.prompt}
                className="max-h-full max-w-full rounded-xl object-contain shadow-2xl"
                onClick={(e) => e.stopPropagation()}
              />
            </div>
          </div>,
          document.body
        )}
    </Card>
  );
};
