import React, { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  ExternalLink,
  Globe,
  Image as ImageIcon,
  Loader2,
  Power,
  RefreshCw,
  ShieldAlert,
  Sparkles,
  Trash2,
} from "lucide-react";
import { Badge, Card } from "../components/ui/primitives";
import { GeneratedImageJobCard, type ImageJob } from "../components/GeneratedImageJobCard";
import { apiFetch } from "../lib/api";
import { useAppStore } from "../store/appStore";

interface ProviderInfo {
  provider_id: string;
  display_name: string;
  enabled: boolean;
  experimental: boolean;
  requires_user_action?: boolean;
  status: string;
  browser_status?: string;
  auth_required?: boolean;
  viewer_url?: string | null;
  message?: string;
}

interface FlowBrowserStatus {
  enabled: boolean;
  status: string;
  auth_required?: boolean;
  current_origin?: string | null;
  active_job_id?: string | null;
  viewer_url?: string | null;
  last_error?: string | null;
  message?: string;
}

function statusTone(status: string): "success" | "warn" | "danger" | "neutral" | "accent" {
  if (status === "healthy" || status === "connected") return "success";
  if (status === "auth_required" || status === "session_expired" || status === "degraded") return "warn";
  if (status === "offline" || status === "error") return "danger";
  return "neutral";
}

export function ImageStudioPage() {
  const user = useAppStore((s) => s.user);
  const isAdmin = user?.role === "admin";

  const [providers, setProviders] = useState<ProviderInfo[]>([]);
  const [flowStatus, setFlowStatus] = useState<FlowBrowserStatus | null>(null);
  const [history, setHistory] = useState<ImageJob[]>([]);
  const [currentJob, setCurrentJob] = useState<ImageJob | null>(null);
  const [loading, setLoading] = useState(true);
  const [busyFlow, setBusyFlow] = useState<null | "connect" | "disconnect" | "wipe">(null);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [prompt, setPrompt] = useState("");
  const [selectedProvider, setSelectedProvider] = useState("auto");
  const [size, setSize] = useState("1024x1024");
  const [count, setCount] = useState(1);

  const loadAll = useCallback(async () => {
    setError(null);
    try {
      const [statusRes, histRes] = await Promise.all([
        apiFetch<{ providers: ProviderInfo[]; flow_browser: FlowBrowserStatus }>("/api/providers/status"),
        apiFetch<{ jobs: ImageJob[] }>("/api/images/history?limit=30"),
      ]);
      setProviders(statusRes.providers || []);
      setFlowStatus(statusRes.flow_browser || null);
      const jobs = histRes.jobs || [];
      setHistory(jobs);
      setCurrentJob((prev) => {
        if (prev) {
          const refreshed = jobs.find((j) => j.id === prev.id);
          if (refreshed) return refreshed;
        }
        return jobs.find((j) => ["queued", "waiting_for_user", "running"].includes(j.status)) || null;
      });
    } catch (e: any) {
      setError(e?.message || "Could not reach the image connector service.");
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadAll();
  }, [loadAll]);

  const handleGenerate = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!prompt.trim()) return;
    setSubmitting(true);
    setError(null);
    try {
      const [wStr, hStr] = size.split("x");
      const job = await apiFetch<ImageJob>("/api/images/generate", {
        method: "POST",
        body: JSON.stringify({
          prompt: prompt.trim(),
          provider: selectedProvider,
          width: Number(wStr) || 1024,
          height: Number(hStr) || 1024,
          count,
        }),
      });
      setCurrentJob(job);
      setHistory((prev) => [job, ...prev.filter((j) => j.id !== job.id)]);
      setPrompt("");
    } catch (err: any) {
      setError(err?.message || "Image generation failed.");
    } finally {
      setSubmitting(false);
    }
  };

  const handleFlowConnect = async () => {
    setBusyFlow("connect");
    setError(null);
    try {
      const res = await apiFetch<FlowBrowserStatus>("/api/browser/flow/connect", { method: "POST" });
      setFlowStatus({ ...res, enabled: true });
      await loadAll();
    } catch (err: any) {
      setError(err?.message || "Could not connect to Google Flow browser worker.");
    } finally {
      setBusyFlow(null);
    }
  };

  const handleFlowDisconnect = async (clearProfile: boolean) => {
    setBusyFlow(clearProfile ? "wipe" : "disconnect");
    setError(null);
    try {
      const res = await apiFetch<FlowBrowserStatus>("/api/browser/flow/disconnect", {
        method: "POST",
        body: JSON.stringify({ clear_profile: clearProfile }),
      });
      setFlowStatus({ ...res, enabled: flowStatus?.enabled ?? false });
      await loadAll();
    } catch (err: any) {
      setError(err?.message || "Could not disconnect browser session.");
    } finally {
      setBusyFlow(null);
    }
  };

  const handleJobUpdated = (updated: ImageJob) => {
    setCurrentJob((prev) => (prev && prev.id === updated.id ? updated : prev));
    setHistory((prev) => prev.map((j) => (j.id === updated.id ? updated : j)));
  };

  const handleRegenerate = (job: ImageJob) => {
    setPrompt(job.prompt);
    setSelectedProvider(job.provider_id);
    setSize(`${job.width}x${job.height}`);
    setCount(job.count || 1);
    window.scrollTo({ top: 0, behavior: "smooth" });
  };

  return (
    <div className="h-full overflow-y-auto px-4 py-4 md:px-6 md:py-5">
      <div className="mx-auto max-w-6xl space-y-5 pb-10">
        {/* Header */}
        <div className="glass-panel flex flex-wrap items-center justify-between gap-3 rounded-[26px] px-5 py-4">
          <div className="flex items-center gap-3">
            <div className="brand-tile flex h-11 w-11 items-center justify-center rounded-[16px]">
              <ImageIcon className="h-5 w-5" />
            </div>
            <div>
              <h1 className="text-lg font-bold tracking-[-0.02em] text-ink">Image Studio</h1>
              <p className="text-xs text-subtle">
                Multi-provider creative image generation &amp; isolated user-operated Google Flow browser connector
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={() => void loadAll()}
            disabled={loading}
            className="glass-chip inline-flex items-center gap-2 rounded-xl px-3 py-2 text-xs font-semibold text-ink hover:border-accent/50"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? "animate-spin" : ""}`} />
            Refresh status
          </button>
        </div>

        {error && (
          <div className="flex items-start gap-2.5 rounded-2xl border border-rose-500/35 bg-rose-500/10 px-4 py-3 text-xs text-rose-300">
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
            <span>{error}</span>
          </div>
        )}

        {/* Provider Status Grid */}
        <div className="grid gap-3 md:grid-cols-3">
          {providers.map((p) => (
            <Card key={p.provider_id} className="p-4">
              <div className="flex items-start justify-between gap-2">
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-1.5 text-sm font-semibold text-ink">
                    <span className="truncate">{p.display_name}</span>
                    {p.experimental && <Badge tone="warn">Experimental</Badge>}
                  </div>
                  <div className="mt-0.5 font-mono text-[10.5px] text-subtle">{p.provider_id}</div>
                </div>
                <Badge tone={statusTone(p.status)}>{p.status.replace(/_/g, " ")}</Badge>
              </div>
              <p className="mt-2.5 text-xs leading-relaxed text-muted">{p.message || "Ready."}</p>
            </Card>
          ))}
        </div>

        {/* Google Flow Experimental Browser Connector Card */}
        <Card className="p-5">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="space-y-1">
              <div className="flex flex-wrap items-center gap-2">
                <Globe className="h-4 w-4 text-accent" />
                <h2 className="text-sm font-bold text-ink">Google Flow Browser Connector</h2>
                <Badge tone="warn">Experimental · User-operated</Badge>
                {flowStatus && (
                  <Badge tone={statusTone(flowStatus.status)}>
                    {flowStatus.status.replace(/_/g, " ")}
                  </Badge>
                )}
                {flowStatus?.auth_required && (
                  <Badge tone="danger">Authentication required</Badge>
                )}
              </div>
              <p className="max-w-3xl text-xs text-muted">
                Opens the official Google Flow interface in an isolated Chromium profile so you can manually sign in,
                approve prompts, generate images, and download them. Never collects Google passwords, never extracts
                cookies, and never bypasses CAPTCHAs or quotas.
              </p>
              {flowStatus?.message && (
                <p className="text-xs font-medium text-ink/85">{flowStatus.message}</p>
              )}
              {flowStatus?.last_error && (
                <p className="text-xs text-rose-400">{flowStatus.last_error}</p>
              )}
            </div>

            <div className="flex flex-wrap items-center gap-2">
              {flowStatus?.viewer_url && flowStatus.enabled && flowStatus.status !== "disconnected" && flowStatus.status !== "offline" && (
                <a
                  href={flowStatus.viewer_url}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="glass-chip inline-flex items-center gap-1.5 rounded-xl px-3 py-2 text-xs font-semibold text-accent hover:border-accent/50"
                >
                  <ExternalLink className="h-3.5 w-3.5" />
                  Open Browser Viewer
                </a>
              )}

              {isAdmin ? (
                <>
                  <button
                    type="button"
                    onClick={() => void handleFlowConnect()}
                    disabled={!flowStatus?.enabled || busyFlow !== null}
                    className="inline-flex items-center gap-1.5 rounded-xl bg-accent px-3.5 py-2 text-xs font-semibold text-white shadow-sm transition hover:opacity-90 disabled:opacity-45"
                  >
                    {busyFlow === "connect" ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Power className="h-3.5 w-3.5" />
                    )}
                    Connect Flow
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleFlowDisconnect(false)}
                    disabled={busyFlow !== null || !flowStatus?.enabled}
                    className="glass-chip inline-flex items-center gap-1.5 rounded-xl px-3 py-2 text-xs font-semibold text-ink hover:border-accent/50 disabled:opacity-45"
                  >
                    {busyFlow === "disconnect" && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                    Disconnect
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleFlowDisconnect(true)}
                    disabled={busyFlow !== null || !flowStatus?.enabled}
                    className="glass-chip inline-flex items-center gap-1.5 rounded-xl px-3 py-2 text-xs font-semibold text-rose-400 hover:border-rose-500/50 disabled:opacity-45"
                    title="Closes browser and clears the isolated Flow profile directory"
                  >
                    {busyFlow === "wipe" ? (
                      <Loader2 className="h-3.5 w-3.5 animate-spin" />
                    ) : (
                      <Trash2 className="h-3.5 w-3.5" />
                    )}
                    Clear session
                  </button>
                </>
              ) : (
                <div className="glass-chip inline-flex items-center gap-1.5 rounded-xl px-3 py-2 text-xs text-muted">
                  <ShieldAlert className="h-3.5 w-3.5 text-amber-400" />
                  Admin controls browser connect/disconnect
                </div>
              )}
            </div>
          </div>
        </Card>

        {/* Prompt Composer & Active Job */}
        <div className="grid gap-5 lg:grid-cols-5">
          <Card className="p-5 lg:col-span-3">
            <h2 className="mb-3 flex items-center gap-2 text-sm font-bold text-ink">
              <Sparkles className="h-4 w-4 text-accent" />
              Generate Creative Image
            </h2>
            <form onSubmit={(e) => void handleGenerate(e)} className="space-y-3">
              <div>
                <label className="mb-1 block text-xs font-medium text-muted">Prompt (no patient PHI)</label>
                <textarea
                  value={prompt}
                  onChange={(e) => setPrompt(e.target.value)}
                  rows={3}
                  placeholder="Describe a creative image, poster, illustration, or diagram..."
                  className="w-full rounded-2xl border border-line/80 bg-white/5 px-3.5 py-2.5 text-sm text-ink outline-none placeholder:text-subtle focus:border-accent"
                  required
                />
              </div>

              <div className="grid gap-3 sm:grid-cols-3">
                <div>
                  <label className="mb-1 block text-xs font-medium text-muted">Provider</label>
                  <select
                    value={selectedProvider}
                    onChange={(e) => setSelectedProvider(e.target.value)}
                    className="w-full rounded-xl border border-line/80 bg-canvas px-3 py-2 text-xs font-medium text-ink outline-none focus:border-accent"
                  >
                    <option value="auto">Auto (best enabled)</option>
                    {providers.map((p) => (
                      <option key={p.provider_id} value={p.provider_id} disabled={!p.enabled}>
                        {p.display_name} {!p.enabled ? "(disabled)" : ""}
                      </option>
                    ))}
                  </select>
                </div>

                <div>
                  <label className="mb-1 block text-xs font-medium text-muted">Resolution</label>
                  <select
                    value={size}
                    onChange={(e) => setSize(e.target.value)}
                    className="w-full rounded-xl border border-line/80 bg-canvas px-3 py-2 text-xs font-medium text-ink outline-none focus:border-accent"
                  >
                    <option value="512x512">512 × 512</option>
                    <option value="768x768">768 × 768</option>
                    <option value="1024x1024">1024 × 1024</option>
                    <option value="1280x720">1280 × 720</option>
                    <option value="720x1280">720 × 1280</option>
                  </select>
                </div>

                <div>
                  <label className="mb-1 block text-xs font-medium text-muted">Count</label>
                  <select
                    value={count}
                    onChange={(e) => setCount(Number(e.target.value))}
                    className="w-full rounded-xl border border-line/80 bg-canvas px-3 py-2 text-xs font-medium text-ink outline-none focus:border-accent"
                  >
                    <option value={1}>1 image</option>
                    <option value={2}>2 images</option>
                    <option value={3}>3 images</option>
                    <option value={4}>4 images</option>
                  </select>
                </div>
              </div>

              <div className="flex items-center justify-between pt-1">
                <p className="text-[11px] text-subtle">
                  Never include real patient identifiers. For patient record PNG cards, use AI Assistant.
                </p>
                <button
                  type="submit"
                  disabled={submitting || !prompt.trim()}
                  className="inline-flex items-center gap-2 rounded-xl bg-accent px-4 py-2 text-xs font-semibold text-white transition hover:opacity-90 disabled:opacity-50"
                >
                  {submitting ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <Sparkles className="h-3.5 w-3.5" />}
                  Generate
                </button>
              </div>
            </form>
          </Card>

          <div className="lg:col-span-2">
            <h2 className="mb-2 flex items-center gap-2 text-sm font-bold text-ink">
              <CheckCircle2 className="h-4 w-4 text-accent" />
              Current Generation Job
            </h2>
            {currentJob ? (
              <GeneratedImageJobCard
                initialJob={currentJob}
                onJobUpdated={handleJobUpdated}
                onRegenerate={handleRegenerate}
              />
            ) : (
              <Card className="flex h-[200px] items-center justify-center p-5 text-center text-xs text-subtle">
                No active generation job. Submit a prompt to see live progress here.
              </Card>
            )}
          </div>
        </div>

        {/* History */}
        <div className="space-y-3">
          <div className="flex items-center justify-between">
            <h2 className="text-sm font-bold text-ink">Generation History</h2>
            <span className="text-xs text-subtle">{history.length} job(s)</span>
          </div>
          {history.length === 0 ? (
            <Card className="p-8 text-center text-xs text-subtle">
              No image generation jobs yet.
            </Card>
          ) : (
            <div className="grid gap-4 md:grid-cols-2">
              {history.map((job) => (
                <GeneratedImageJobCard
                  key={job.id}
                  initialJob={job}
                  onJobUpdated={handleJobUpdated}
                  onRegenerate={handleRegenerate}
                  compact
                />
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
