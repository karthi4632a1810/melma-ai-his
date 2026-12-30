import React, { useEffect, useRef, useState, type CSSProperties } from "react";
import {
  Check,
  ChevronDown,
  Copy,
  Lightbulb,
  ShieldAlert,
  Sparkles,
  ThumbsDown,
  ThumbsUp,
} from "lucide-react";
import { MelmaMark } from "./MelmaMark";
import { MarkdownView, estimateRevealMs } from "./MarkdownView";
import { ToolTrace, type ToolTraceItem } from "./ToolTrace";
import { StructuredHospitalCard } from "./PatientCards";
import { type ChatAttachmentItem } from "./AttachmentChip";
import { Badge } from "./ui/primitives";
import { cn } from "../lib/utils";

export interface AiMessageItem {
  id: string;
  feedbackId?: string;
  role: "user" | "assistant";
  content: string;
  reasoning?: string | null;
  provider_name?: string;
  model?: string;
  latency_ms?: number;
  switched_from?: string[];
  tool_trace?: ToolTraceItem[];
  structured_cards?: any[];
  attachments?: ChatAttachmentItem[];
  status_label?: string;
  error?: string;
  animateReply?: boolean;
  /** True only for an answer that just arrived live (not for history replays). */
  justArrived?: boolean;
  completed?: boolean;
  aborted?: boolean;
  feedback?: 1 | -1;
}

function usePrefersReducedMotion() {
  const [reduced, setReduced] = useState(() => {
    if (typeof window === "undefined" || !window.matchMedia) return false;
    return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  });

  useEffect(() => {
    if (!window.matchMedia) return;
    const mq = window.matchMedia("(prefers-reduced-motion: reduce)");
    const onChange = (event: MediaQueryListEvent) => setReduced(event.matches);
    mq.addEventListener?.("change", onChange);
    return () => mq.removeEventListener?.("change", onChange);
  }, []);

  return reduced;
}

/**
 * Turn a terse backend status label into a calm, human sentence.
 * Only live status text is narrated — never hidden chain-of-thought.
 */
export function spokenLine(label?: string): string {
  const raw = String(label || "").trim();
  if (!raw || raw === "Understanding request") return "Let me understand what you need…";
  if (raw === "Putting the findings together") return "Let me put the findings together for you…";
  if (raw === "Reviewing the results") return "Let me review what I found for you…";
  if (raw === "Composing the answer") return "I'm writing a clear answer for you…";

  const lowered = raw.charAt(0).toLowerCase() + raw.slice(1);
  const clean = lowered.replace(/\s*\.{2,}$/, "").replace(/\//g, " or ");
  const first = clean.split(/\s+/)[0] || "";

  if (
    /^(searching|retrieving|checking|querying|loading|computing|running|coordinating|inspecting|finding|reading|preparing|generating|saving|getting|reviewing|fetching|looking|analysing|analyzing)$/i.test(
      first
    )
  ) {
    return `I'm ${clean} for you…`;
  }
  if (/^(putting|connecting|combining|summarising|summarizing|writing|drafting)$/i.test(first)) {
    return `I'm ${clean} now…`;
  }
  return `One moment — I'm ${clean}…`;
}

function SpokenPhrase({ phrase }: { phrase: string }) {
  const words = phrase.split(/\s+/);
  return (
    <p
      key={phrase}
      aria-label={phrase}
      className="font-display text-[21px] italic leading-[1.28] tracking-[-0.01em] text-ink sm:text-[23px]"
    >
      {words.map((word, idx) => (
        <React.Fragment key={`${phrase}-${idx}`}>
          {idx > 0 && " "}
          <span
            aria-hidden="true"
            className="thinking-word"
            style={{ "--delay": `${idx * 42}ms` } as CSSProperties}
          >
            {word}
          </span>
        </React.Fragment>
      ))}
      <span className="typing-caret" aria-hidden="true" />
    </p>
  );
}

function ThinkingIndicator({
  statusLabel,
  items,
}: {
  statusLabel?: string;
  items: ToolTraceItem[];
}) {
  const [elapsed, setElapsed] = useState(0);

  useEffect(() => {
    const startedAt = Date.now();
    const id = window.setInterval(() => {
      setElapsed(Math.floor((Date.now() - startedAt) / 1000));
    }, 1000);
    return () => window.clearInterval(id);
  }, []);

  const phrase = spokenLine(statusLabel);
  const running = items.filter((item) => item.status === "running").length;

  return (
    <div
      className="thinking-panel p-4 sm:p-[18px]"
      role="status"
      aria-live="polite"
      aria-atomic="true"
    >
      <div className="relative z-10 flex items-start gap-3">
        <span className="mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-accent-soft text-accent shadow-[inset_0_1px_0_rgba(255,255,255,.55)]">
          <Sparkles className="h-3.5 w-3.5 animate-pulse" />
        </span>
        <div className="min-w-0 flex-1">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-2.5">
              <span className="text-liquid text-[11px] font-bold uppercase tracking-[0.17em]">
                Thinking
              </span>
              <span className="typing-dots text-accent" aria-hidden="true">
                <span className="typing-dot" style={{ "--delay": "0ms" } as CSSProperties} />
                <span className="typing-dot" style={{ "--delay": "160ms" } as CSSProperties} />
                <span className="typing-dot" style={{ "--delay": "320ms" } as CSSProperties} />
              </span>
            </div>
            <span className="shrink-0 text-[10.5px] tabular-nums text-subtle">
              {running > 0 ? `${running} live step${running > 1 ? "s" : ""}` : elapsed > 0 ? `${elapsed}s` : "just now"}
            </span>
          </div>
          <div className="mt-2 min-h-[30px]">
            <SpokenPhrase phrase={phrase} />
          </div>
        </div>
      </div>

      {items.length > 0 && (
        <div className="relative z-10 mt-3.5 border-t border-accent/15 pt-3">
          <ToolTrace items={items} />
        </div>
      )}
    </div>
  );
}

function ReasoningPanel({ reasoning }: { reasoning: string }) {
  return (
    <details className="reasoning-panel glass-chip group rounded-[16px] px-3.5 py-2.5 text-xs text-muted">
      <summary className="flex cursor-pointer list-none select-none items-center gap-2 text-[11.5px] font-semibold text-muted transition-colors hover:text-ink [&::-webkit-details-marker]:hidden">
        <Lightbulb className="h-3.5 w-3.5 text-accent" />
        Thought process
        <ChevronDown className="reasoning-chevron ml-auto h-3.5 w-3.5 transition-transform duration-300" />
      </summary>
      <div className="mt-2.5 max-h-56 overflow-y-auto whitespace-pre-wrap border-t border-line/65 pt-2.5 text-[12px] leading-relaxed text-muted">
        {reasoning}
      </div>
    </details>
  );
}

export function AssistantReply({
  message,
  onQuickAsk,
  onFeedback,
}: {
  message: AiMessageItem;
  onQuickAsk: (question: string) => void;
  onFeedback: (messageId: string, rating: 1 | -1) => void;
}) {
  const reducedMotion = usePrefersReducedMotion();
  const [revealDone, setRevealDone] = useState(false);
  const [copied, setCopied] = useState(false);
  const cardRef = useRef<HTMLElement | null>(null);

  const hasContent = Boolean(message.content);
  const shouldReveal = hasContent && Boolean(message.animateReply) && !reducedMotion;
  const isRevealing = shouldReveal && !revealDone;
  const isThinking = !hasContent && !message.error && !message.aborted && !message.completed;
  const tools = message.tool_trace || [];
  const cards = message.structured_cards || [];

  useEffect(() => {
    if (!shouldReveal) {
      setRevealDone(false);
      return;
    }
    setRevealDone(false);
    const timer = window.setTimeout(() => setRevealDone(true), estimateRevealMs(message.content));
    return () => window.clearTimeout(timer);
  }, [shouldReveal, message.content]);

  // A newly arrived answer should be read from its first line, not from the bottom.
  useEffect(() => {
    if (!hasContent || !message.justArrived) return;
    const frame = window.requestAnimationFrame(() => {
      cardRef.current?.scrollIntoView({
        behavior: reducedMotion ? "auto" : "smooth",
        block: "start",
      });
    });
    return () => window.cancelAnimationFrame(frame);
  }, [hasContent, message.justArrived, reducedMotion]);

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(message.content);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    } catch {
      // Clipboard can be blocked by browser permissions; fail quietly.
    }
  };

  return (
    <div className="msg-in flex w-full items-start gap-2.5 sm:gap-3.5">
      <div className="liquid-orb orb-halo mt-1 h-9 w-9 sm:h-10 sm:w-10" aria-hidden="true">
        <MelmaMark size={18} />
      </div>

      <article
        ref={cardRef}
        className={cn(
          "ai-reply-card min-w-0 flex-1 scroll-mt-4 p-4 sm:scroll-mt-6 sm:p-[22px]",
          isThinking && "is-thinking"
        )}
      >
        <header className="mb-3 flex items-center justify-between gap-3">
          <div className="flex min-w-0 items-center gap-2.5">
            <span className="text-liquid text-[14px] font-semibold tracking-[-0.01em]">Melma</span>
            <span className="glass-chip rounded-full px-2.5 py-1 text-[9.5px] font-bold uppercase tracking-[0.15em] text-muted">
              AI assistant
            </span>
          </div>
          {isThinking ? (
            <span className="hidden items-center gap-1.5 text-[11px] text-subtle sm:inline-flex">
              <span className="hero-kicker-dot h-1.5 w-1.5 rounded-full bg-accent" />
              Live
            </span>
          ) : hasContent && !isRevealing ? (
            <span className="hidden items-center gap-1.5 text-[11px] text-subtle sm:inline-flex">
              <Sparkles className="h-3 w-3 text-accent" />
              Grounded in HIS
            </span>
          ) : null}
        </header>

        <div className="space-y-3.5">
          {isThinking && <ThinkingIndicator statusLabel={message.status_label} items={tools} />}

          {!isThinking && hasContent && tools.length > 0 && <ToolTrace items={tools} />}

          {message.reasoning && <ReasoningPanel reasoning={message.reasoning} />}

          {hasContent && (
            <MarkdownView content={message.content} reveal={shouldReveal} className="text-ink" />
          )}

          {isRevealing && (
            <div className="space-y-2 pt-1.5" aria-hidden="true">
              <div className="reply-progress" />
              <div className="flex items-center gap-2 text-[11px] font-medium text-subtle">
                <span className="typing-dots text-accent">
                  <span className="typing-dot" style={{ "--delay": "0ms" } as CSSProperties} />
                  <span className="typing-dot" style={{ "--delay": "160ms" } as CSSProperties} />
                  <span className="typing-dot" style={{ "--delay": "320ms" } as CSSProperties} />
                </span>
                Writing the answer…
              </div>
            </div>
          )}

          {cards.length > 0 && (
            <div className="space-y-3 pt-0.5">
              {cards.map((card, idx) => (
                <div
                  key={idx}
                  className="soft-enter"
                  style={{ "--enter-delay": `${Math.min(idx, 4) * 90}ms` } as CSSProperties}
                >
                  <StructuredHospitalCard card={card} onQuickAsk={onQuickAsk} />
                </div>
              ))}
            </div>
          )}

          {message.error && (
            <div className="soft-enter flex items-start gap-3 rounded-[20px] border border-red-400/25 bg-red-500/[0.08] p-3.5 text-[13px] text-red-700 dark:text-red-200">
              <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0 text-red-500 dark:text-red-300" />
              <div className="min-w-0">
                <div className="font-semibold">I couldn&apos;t finish that request.</div>
                <div className="mt-0.5 leading-relaxed opacity-85">{message.error}</div>
              </div>
            </div>
          )}

          {message.aborted && !message.error && (
            <div className="fade-enter flex items-center gap-2.5 rounded-[18px] border border-line/80 bg-hover/50 px-3.5 py-3 text-[12.5px] text-muted">
              <span className="h-2 w-2 shrink-0 rounded-full bg-amber-500" />
              Response stopped. Ask again whenever you&apos;re ready.
            </div>
          )}

          {message.completed && !hasContent && !message.error && !message.aborted && (
            <p className="text-[13px] leading-relaxed text-muted">
              No answer text was returned. Try rephrasing the question.
            </p>
          )}

          {hasContent && !isRevealing && (
            <footer className="fade-enter flex flex-wrap items-center gap-x-2.5 gap-y-2 border-t border-line/65 pt-3 text-[11px] text-subtle">
              {message.provider_name && (
                <span className="glass-chip inline-flex items-center gap-1.5 rounded-full px-2.5 py-1 text-[10.5px] font-medium text-muted">
                  <span className="h-1.5 w-1.5 rounded-full bg-accent" />
                  {message.provider_name}
                  {message.model ? ` · ${message.model}` : ""}
                </span>
              )}
              {typeof message.latency_ms === "number" && (
                <span className="glass-chip inline-flex items-center rounded-full px-2.5 py-1 text-[10.5px] font-medium tabular-nums text-muted">
                  {message.latency_ms} ms
                </span>
              )}
              {message.switched_from && message.switched_from.length > 0 && (
                <Badge tone="warn">Switched from {message.switched_from.join(", ")}</Badge>
              )}

              <div className="ml-auto flex items-center gap-1">
                <button
                  type="button"
                  onClick={handleCopy}
                  aria-label={copied ? "Answer copied" : "Copy answer"}
                  className="icon-button inline-flex h-7 items-center gap-1.5 rounded-full px-2.5 text-[11px] font-medium text-muted transition-colors hover:bg-hover hover:text-ink"
                >
                  {copied ? <Check className="h-3.5 w-3.5 text-emerald-500" /> : <Copy className="h-3.5 w-3.5" />}
                  {copied ? "Copied" : "Copy"}
                </button>
                {message.feedbackId && (
                  <>
                    <button
                      type="button"
                      aria-label="Helpful"
                      aria-pressed={message.feedback === 1}
                      title="Helpful"
                      onClick={() => onFeedback(message.feedbackId!, 1)}
                      className={cn(
                        "icon-button flex h-7 w-7 items-center justify-center rounded-full text-muted transition-colors hover:bg-hover hover:text-ink",
                        message.feedback === 1 && "bg-accent-soft text-accent hover:bg-accent-soft hover:text-accent"
                      )}
                    >
                      <ThumbsUp className="h-3.5 w-3.5" />
                    </button>
                    <button
                      type="button"
                      aria-label="Not helpful"
                      aria-pressed={message.feedback === -1}
                      title="Not helpful"
                      onClick={() => onFeedback(message.feedbackId!, -1)}
                      className={cn(
                        "icon-button flex h-7 w-7 items-center justify-center rounded-full text-muted transition-colors hover:bg-hover hover:text-ink",
                        message.feedback === -1 && "bg-accent-soft text-accent hover:bg-accent-soft hover:text-accent"
                      )}
                    >
                      <ThumbsDown className="h-3.5 w-3.5" />
                    </button>
                  </>
                )}
              </div>
            </footer>
          )}
        </div>
      </article>
    </div>
  );
}
