import React, { useState, type CSSProperties } from "react";
import { Check, Copy, Download, Eye, Loader2 } from "lucide-react";
import { apiFetch, downloadExportFile } from "../lib/api";
import { cn } from "../lib/utils";
import { ReportPreviewModal, type ReportPreviewTarget } from "./ReportPreviewModal";

interface RevealCtx {
  enabled: boolean;
  step: number;
  index: number;
  token: number;
}

function countWords(text: string): number {
  const trimmed = String(text || "").trim();
  return trimmed ? trimmed.split(/\s+/).length : 0;
}

function timingFor(content: string) {
  const words = countWords(content);
  const step = words > 0 ? Math.min(16, 1400 / words) : 0;
  return { words, step, totalMs: words > 0 ? Math.round(words * step + 600) : 0 };
}

/** Approximate time until the last word of an animated reply has settled. */
export function estimateRevealMs(content: string): number {
  return timingFor(content).totalMs;
}

function nextWordDelay(ctx: RevealCtx): number {
  const delay = Math.round(ctx.index * ctx.step);
  ctx.index += 1;
  return delay;
}

function revealStyle(delayMs: number): CSSProperties {
  return { "--word-delay": `${delayMs}ms` } as CSSProperties;
}

/** Split plain text into softly rising word spans when reveal is on. */
function renderChunk(text: string, ctx: RevealCtx): React.ReactNode {
  if (!ctx.enabled || !text) return text;
  const pieces = text.split(/(\s+)/);
  const nodes: React.ReactNode[] = [];
  pieces.forEach((piece, idx) => {
    if (!piece) return;
    if (/^\s+$/.test(piece)) {
      nodes.push(piece);
      return;
    }
    nodes.push(
      <span
        key={`w-${ctx.token++}-${idx}`}
        className="reveal-word"
        style={revealStyle(nextWordDelay(ctx))}
      >
        {piece}
      </span>
    );
  });
  return nodes;
}

function pushChunk(parts: React.ReactNode[], text: string, ctx: RevealCtx) {
  const chunk = renderChunk(text, ctx);
  if (Array.isArray(chunk)) parts.push(...chunk);
  else parts.push(chunk);
}

function parseHisReportLink(url: string): ReportPreviewTarget | null {
  try {
    if (/Lab(Culture)?ResultHis\.aspx/i.test(url)) {
      const m = url.match(/Orderid=(\d+)/i);
      if (m) {
        return {
          kind: "lab",
          id: m[1],
          isCulture: /LabCultureResultHis/i.test(url),
          title: `Lab Report #${m[1]}`,
        };
      }
    }
    if (/pSummary\.aspx/i.test(url)) {
      const m = url.match(/ipid=(\d+)/i);
      if (m) {
        return {
          kind: "discharge",
          id: m[1],
          title: `Discharge Summary #${m[1]}`,
        };
      }
    }
    if (/\/api\/v1\/reports\/lab\/(\d+)/i.test(url)) {
      const m = url.match(/\/api\/v1\/reports\/lab\/(\d+)/i);
      if (m) {
        return {
          kind: "lab",
          id: m[1],
          isCulture: /is_culture=true/i.test(url),
          title: `Lab Report #${m[1]}`,
        };
      }
    }
    if (/\/api\/v1\/reports\/discharge\/(\d+)/i.test(url)) {
      const m = url.match(/\/api\/v1\/reports\/discharge\/(\d+)/i);
      if (m) {
        return { kind: "discharge", id: m[1], title: `Discharge Summary #${m[1]}` };
      }
    }
  } catch {
    return null;
  }
  return null;
}

function InlineReportActions({
  target,
  onOpenReport,
}: {
  target: ReportPreviewTarget;
  onOpenReport: (t: ReportPreviewTarget) => void;
}) {
  const [downloading, setDownloading] = useState(false);

  const handleQuickDownload = async () => {
    if (downloading) return;
    setDownloading(true);
    try {
      const qs = new URLSearchParams();
      if (target.kind === "lab" && target.isCulture) qs.set("is_culture", "true");
      const endpoint =
        target.kind === "lab"
          ? `/api/v1/reports/lab/${encodeURIComponent(target.id)}${qs.toString() ? `?${qs.toString()}` : ""}`
          : `/api/v1/reports/discharge/${encodeURIComponent(target.id)}`;
      const stored = await apiFetch<{ download_base_url: string }>(endpoint);
      const fname =
        target.kind === "lab"
          ? `Lab_Report_${target.id}.pdf`
          : `Discharge_Summary_${target.id}.pdf`;
      await downloadExportFile(`${stored.download_base_url}?format=pdf`, fname);
    } catch {
      // Fall back to opening the preview modal so the user sees any fetch error clearly
      onOpenReport(target);
    } finally {
      setDownloading(false);
    }
  };

  return (
    <span className="inline-flex flex-wrap items-center gap-1.5 align-middle">
      <button
        type="button"
        onClick={() => onOpenReport(target)}
        className="inline-flex items-center gap-1 rounded-full bg-accent-soft px-2.5 py-1 text-[11.5px] font-semibold text-accent transition-colors hover:bg-accent hover:text-white"
      >
        <Eye className="h-3.5 w-3.5" />
        Preview
      </button>
      <button
        type="button"
        disabled={downloading}
        onClick={handleQuickDownload}
        title="Download PDF from MinIO S3 storage (or open Preview for Word, Excel, CSV, JSON, TXT, XML, HTML)"
        className="inline-flex items-center gap-1 rounded-full border border-line bg-surface px-2.5 py-1 text-[11.5px] font-semibold text-ink transition-colors hover:border-accent/60 hover:text-accent disabled:opacity-60"
      >
        {downloading ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin text-accent" />
        ) : (
          <Download className="h-3.5 w-3.5 text-accent" />
        )}
        Download
      </button>
    </span>
  );
}

function renderInline(
  text: string,
  ctx: RevealCtx,
  onOpenReport?: (target: ReportPreviewTarget) => void
): React.ReactNode[] {
  const regex =
    /(`[^`]+`|\*\*[^*]+\*\*|\*[^*]+\*|\[[^\]]+\]\(((?:https?:\/\/|\/api\/v1\/reports\/)[^\s)]+)\)|\[\/api\/v1\/reports\/(?:lab|discharge)\/\d+(?:\?[^\]]+)?\]|\/api\/v1\/reports\/(?:lab|discharge)\/\d+(?:\?[^\s|)\]]+)?|<br\s*\/?>)/gi;
  const parts: React.ReactNode[] = [];
  let last = 0;
  let m: RegExpExecArray | null;

  while ((m = regex.exec(text)) !== null) {
    if (m.index > last) pushChunk(parts, text.slice(last, m.index), ctx);
    const tok = m[0];
    const key = `t-${ctx.token++}`;

    if (/^<br\s*\/?>$/i.test(tok)) {
      parts.push(<br key={key} />);
    } else if (tok.startsWith("`")) {
      const inner = tok.slice(1, -1).trim();
      const unwrapped = inner.replace(/^\[(.*)\]$/, "$1").trim();
      const intercepted = parseHisReportLink(unwrapped);
      if (intercepted && onOpenReport) {
        parts.push(
          <InlineReportActions key={key} target={intercepted} onOpenReport={onOpenReport} />
        );
      } else {
        const code = (
          <code className="rounded-[7px] bg-accent-soft/75 px-1.5 py-0.5 font-mono text-[0.86em] font-medium text-ink ring-1 ring-inset ring-accent/10">
            {inner}
          </code>
        );
        parts.push(
          ctx.enabled ? (
            <span key={key} className="reveal-word" style={revealStyle(nextWordDelay(ctx))}>
              {code}
            </span>
          ) : (
            <React.Fragment key={key}>{code}</React.Fragment>
          )
        );
      }
    } else if (tok.startsWith("**")) {
      parts.push(
        <strong key={key} className="font-semibold text-ink">
          {renderChunk(tok.slice(2, -2), ctx)}
        </strong>
      );
    } else if (tok.startsWith("*")) {
      parts.push(
        <em key={key} className="italic">
          {renderChunk(tok.slice(1, -1), ctx)}
        </em>
      );
    } else if (/^\[?\/api\/v1\/reports\//i.test(tok)) {
      const unwrapped = tok.replace(/^\[(.*)\]$/, "$1").trim();
      const intercepted = parseHisReportLink(unwrapped);
      if (intercepted && onOpenReport) {
        parts.push(
          <InlineReportActions key={key} target={intercepted} onOpenReport={onOpenReport} />
        );
      } else {
        pushChunk(parts, tok, ctx);
      }
    } else if (tok.startsWith("[")) {
      const lm = tok.match(/^\[([^\]]+)\]\(((?:https?:\/\/|\/api\/v1\/reports\/)[^\s)]+)\)$/);
      if (lm) {
        const intercepted = parseHisReportLink(lm[2]);
        if (intercepted && onOpenReport) {
          parts.push(
            <InlineReportActions key={key} target={intercepted} onOpenReport={onOpenReport} />
          );
        } else {
          parts.push(
            <a
              key={key}
              href={lm[2]}
              target="_blank"
              rel="noopener noreferrer"
              className="font-medium text-accent underline decoration-accent/40 underline-offset-[3px] transition-colors hover:text-accent-hover hover:decoration-accent"
            >
              {renderChunk(lm[1], ctx)}
            </a>
          );
        }
      } else {
        pushChunk(parts, tok, ctx);
      }
    }
    last = m.index + tok.length;
  }
  if (last < text.length) pushChunk(parts, text.slice(last), ctx);
  return parts;
}

function CodeBlock({
  lang,
  code,
  revealDelay,
}: {
  lang: string;
  code: string;
  revealDelay?: number;
}) {
  const [copied, setCopied] = useState(false);
  return (
    <div
      className={cn(
        "my-3.5 overflow-hidden rounded-[18px] border border-white/10 bg-[#0b1a27] text-[#e6f1f6] shadow-[0_18px_36px_-24px_rgba(4,20,32,.8),inset_0_1px_0_rgba(255,255,255,.08)]",
        revealDelay !== undefined && "reveal-block"
      )}
      style={revealDelay !== undefined ? ({ "--block-delay": `${revealDelay}ms` } as CSSProperties) : undefined}
    >
      <div className="flex items-center justify-between border-b border-white/10 bg-white/[0.045] px-3.5 py-2 text-[11px] font-medium text-[#9cb3c2]">
        <span className="inline-flex items-center gap-2">
          <span className="flex items-center gap-1.5" aria-hidden="true">
            <span className="h-2 w-2 rounded-full bg-[#ff6b6b]/80" />
            <span className="h-2 w-2 rounded-full bg-[#ffd166]/80" />
            <span className="h-2 w-2 rounded-full bg-[#5eead4]/80" />
          </span>
          <span className="font-mono lowercase">{lang || "text"}</span>
        </span>
        <button
          type="button"
          onClick={async () => {
            await navigator.clipboard.writeText(code).catch(() => {});
            setCopied(true);
            setTimeout(() => setCopied(false), 1400);
          }}
          className="icon-button inline-flex items-center gap-1.5 rounded-full px-2.5 py-1 text-[11px] font-medium text-[#b6c9d6] transition-colors hover:bg-white/10 hover:text-white"
        >
          {copied ? <Check className="h-3 w-3 text-emerald-400" /> : <Copy className="h-3 w-3" />}
          {copied ? "Copied" : "Copy"}
        </button>
      </div>
      <pre className="overflow-x-auto p-4 font-mono text-[12.5px] leading-relaxed">
        <code>{code}</code>
      </pre>
    </div>
  );
}

export function MarkdownView({
  content,
  reveal = false,
  className,
}: {
  content: string;
  reveal?: boolean;
  className?: string;
}) {
  const [reportTarget, setReportTarget] = useState<ReportPreviewTarget | null>(null);
  const { step } = timingFor(content);
  const ctx: RevealCtx = { enabled: reveal, step, index: 0, token: 0 };
  const lines = String(content || "").replace(/\r\n?/g, "\n").split("\n");
  const blocks: React.ReactNode[] = [];
  let i = 0;
  let blockKey = 0;

  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) {
      i++;
      continue;
    }

    const fence = line.match(/^```([A-Za-z0-9_+-]*)/);
    if (fence) {
      const lang = fence[1];
      const codeLines: string[] = [];
      i++;
      while (i < lines.length && !lines[i].startsWith("```")) {
        codeLines.push(lines[i]);
        i++;
      }
      if (i < lines.length) i++;
      const delay = reveal ? nextWordDelay(ctx) : undefined;
      blocks.push(
        <CodeBlock key={blockKey++} lang={lang} code={codeLines.join("\n")} revealDelay={delay} />
      );
      continue;
    }

    const h = line.match(/^(#{1,4})\s+(.+)$/);
    if (h) {
      const level = h[1].length;
      const cls =
        level === 1
          ? "mb-2.5 mt-5 text-[21px] font-semibold leading-tight tracking-[-0.025em] text-ink"
          : level === 2
            ? "mb-2 mt-5 text-[18px] font-semibold leading-snug tracking-[-0.02em] text-ink"
            : "mb-1.5 mt-4 text-[15px] font-semibold leading-snug tracking-[-0.01em] text-ink";
      blocks.push(
        <div key={blockKey++} className={cls}>
          {renderInline(h[2], ctx, setReportTarget)}
        </div>
      );
      i++;
      continue;
    }

    if (
      line.includes("|") &&
      i + 1 < lines.length &&
      /^\|?[\s:|-]{3,}\|?$/.test(lines[i + 1].trim())
    ) {
      const splitRow = (r: string) =>
        r
          .trim()
          .replace(/^\||\|$/g, "")
          .split("|")
          .map((c) => c.trim());
      const headers = splitRow(line);
      i += 2;
      const rows: string[][] = [];
      while (i < lines.length && lines[i].trim() && lines[i].includes("|")) {
        rows.push(splitRow(lines[i]));
        i++;
      }
      blocks.push(
        <div
          key={blockKey++}
          className="my-3.5 overflow-x-auto rounded-[18px] border border-line/80 bg-surface/45 shadow-[inset_0_1px_0_var(--glass-inset)]"
        >
          <table className="w-full border-collapse text-left text-[12.5px] sm:text-[13px]">
            <thead className="bg-hover/60">
              <tr>
                {headers.map((hc, idx) => (
                  <th
                    key={idx}
                    className="whitespace-nowrap border-b border-line px-3.5 py-2.5 text-[11px] font-semibold uppercase tracking-[0.06em] text-muted"
                  >
                    {renderInline(hc, ctx, setReportTarget)}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((r, ridx) => (
                <tr
                  key={ridx}
                  className="border-b border-line/65 transition-colors last:border-b-0 hover:bg-hover/35"
                >
                  {headers.map((_, cidx) => (
                    <td key={cidx} className="px-3.5 py-2 align-top leading-relaxed text-ink">
                      {renderInline(r[cidx] ?? "", ctx, setReportTarget)}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      );
      continue;
    }

    if (/^\s*[-*]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*[-*]\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*[-*]\s+/, ""));
        i++;
      }
      blocks.push(
        <ul
          key={blockKey++}
          className="my-2.5 list-disc space-y-1.5 pl-5 text-[15px] leading-[1.7] marker:text-accent/70"
        >
          {items.map((it, idx) => (
            <li key={idx} className="pl-1">
              {renderInline(it, ctx, setReportTarget)}
            </li>
          ))}
        </ul>
      );
      continue;
    }

    if (/^\s*\d+[.)]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\s*\d+[.)]\s+/.test(lines[i])) {
        items.push(lines[i].replace(/^\s*\d+[.)]\s+/, ""));
        i++;
      }
      blocks.push(
        <ol
          key={blockKey++}
          className="my-2.5 list-decimal space-y-1.5 pl-5 text-[15px] leading-[1.7] marker:font-semibold marker:text-accent"
        >
          {items.map((it, idx) => (
            <li key={idx} className="pl-1">
              {renderInline(it, ctx, setReportTarget)}
            </li>
          ))}
        </ol>
      );
      continue;
    }

    if (/^\s*([-*_])\1{2,}\s*$/.test(line)) {
      blocks.push(<hr key={blockKey++} className="my-4 border-line/80" />);
      i++;
      continue;
    }

    const para: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim() &&
      !lines[i].startsWith("```") &&
      !lines[i].match(/^#{1,4}\s+/) &&
      !lines[i].match(/^\s*[-*]\s+/) &&
      !lines[i].match(/^\s*\d+[.)]\s+/) &&
      !/^\s*([-*_])\1{2,}\s*$/.test(lines[i]) &&
      !(
        lines[i].includes("|") &&
        i + 1 < lines.length &&
        /^\|?[\s:|-]{3,}\|?$/.test(lines[i + 1].trim())
      )
    ) {
      para.push(lines[i]);
      i++;
    }
    if (para.length === 0) {
      i++;
      continue;
    }
    blocks.push(
      <p key={blockKey++} className="my-2 text-[15px] leading-[1.75] text-ink">
        {para.map((p, idx) => (
          <React.Fragment key={idx}>
            {idx > 0 && <br />}
            {renderInline(p, ctx, setReportTarget)}
          </React.Fragment>
        ))}
      </p>
    );
  }

  return (
    <div
      className={cn(
        "markdown-body min-w-0 break-words [overflow-wrap:anywhere]",
        reveal && "reply-reveal",
        className
      )}
    >
      {blocks}
      <ReportPreviewModal target={reportTarget} onClose={() => setReportTarget(null)} />
    </div>
  );
}
