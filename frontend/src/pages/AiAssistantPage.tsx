import React, { useEffect, useRef, useState, type CSSProperties } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Activity,
  ArrowDown,
  ArrowUp,
  BedDouble,
  ChevronDown,
  FlaskConical,
  History,
  Loader2,
  MessageSquare,
  Paperclip,
  Pencil,
  Plus,
  ReceiptText,
  ShieldCheck,
  Sparkles,
  Square,
  Trash2,
  Upload,
  UserCheck,
  X,
} from "lucide-react";
import { apiFetch, streamAiChat } from "../lib/api";
import { useAppStore } from "../store/appStore";
import { MelmaMark } from "../components/MelmaMark";
import { AssistantReply, type AiMessageItem } from "../components/AssistantReply";
import {
  MessageAttachmentList,
  PendingAttachmentChip,
  isPreviewableImage,
  type ChatAttachmentItem,
} from "../components/AttachmentChip";
import { FilePreviewModal } from "../components/FilePreviewModal";
import { ChatTurnRail } from "../components/ChatTurnRail";
import { Badge } from "../components/ui/primitives";
import { cn } from "../lib/utils";

interface PendingUpload {
  tempId: string;
  name: string;
  mime: string;
  size: number;
  previewUrl?: string;
  uploading: boolean;
  error?: string;
  meta?: ChatAttachmentItem & { conversation_id: string };
}

interface ActivePatientContext {
  uhid?: string;
  ip_no?: string | null;
  patient_name?: string;
  classification?: string;
  department?: string;
}

interface StarterPrompt {
  prompt: string;
  title: string;
  hint: string;
  icon: any;
}

const STARTER_PROMPTS: StarterPrompt[] = [
  {
    prompt: "Show today's OP, IP, pharmacy sales, and lab statistics.",
    title: "Today at a glance",
    hint: "OP, IP, pharmacy and lab totals",
    icon: Activity,
  },
  {
    prompt: "How many IP patients are currently admitted?",
    title: "Live IP census",
    hint: "Currently admitted inpatients",
    icon: BedDouble,
  },
  {
    prompt: "Find patients with serum creatinine above 3.",
    title: "Find abnormal labs",
    hint: "Serum creatinine above 3",
    icon: FlaskConical,
  },
  {
    prompt: "Show today's billing summary and department revenue.",
    title: "Billing summary",
    hint: "Today's revenue by department",
    icon: ReceiptText,
  },
];

function HistoryBody({
  conversations,
  conversationId,
  isLoading,
  onNew,
  onSelect,
  onDelete,
  onClose,
}: {
  conversations: any[];
  conversationId: string | null;
  isLoading: boolean;
  onNew: () => void;
  onSelect: (id: string) => void;
  onDelete: (id: string) => void;
  onClose?: () => void;
}) {
  return (
    <>
      <div className="flex items-center justify-between gap-2 px-2 pb-2.5 pt-1">
        <div className="flex items-center gap-2 text-[10px] font-bold uppercase tracking-[0.18em] text-subtle">
          <History className="h-3.5 w-3.5 text-accent" />
          Conversations
          {conversations.length > 0 && (
            <span className="glass-chip rounded-full px-2 py-0.5 text-[9.5px] font-semibold tabular-nums tracking-normal text-subtle">
              {conversations.length}
            </span>
          )}
        </div>
        {onClose && (
          <button
            type="button"
            aria-label="Close conversations"
            onClick={onClose}
            className="icon-button flex h-8 w-8 items-center justify-center rounded-full text-muted hover:bg-hover hover:text-ink"
          >
            <X className="h-4 w-4" />
          </button>
        )}
      </div>

      <button
        type="button"
        onClick={onNew}
        className="btn-liquid group flex h-11 w-full shrink-0 items-center gap-2.5 rounded-[16px] px-3.5 text-[13px] font-semibold"
      >
        <span className="flex h-6 w-6 items-center justify-center rounded-full bg-white/20 transition-transform duration-500 group-hover:rotate-90">
          <Plus className="h-3.5 w-3.5" />
        </span>
        New inquiry
      </button>

      <div className="scroll-area mt-3 min-h-0 flex-1 space-y-1 overflow-y-auto pr-1">
        {isLoading ? (
          <div className="space-y-2 px-1 pt-1.5">
            {[0, 1, 2, 3].map((i) => (
              <div key={i} className="shimmer-line h-9 rounded-[14px] opacity-60" />
            ))}
          </div>
        ) : conversations.length === 0 ? (
          <div className="flex flex-col items-center gap-1.5 px-4 py-9 text-center">
            <span className="starter-icon mb-1.5 flex h-10 w-10 items-center justify-center rounded-[14px]">
              <MessageSquare className="h-4 w-4" />
            </span>
            <p className="text-xs font-semibold text-muted">No conversations yet</p>
            <p className="text-[11px] leading-relaxed text-subtle">
              Your inquiries will appear here for quick return.
            </p>
          </div>
        ) : (
          conversations.map((c: any) => {
            const active = c.id === conversationId;
            return (
              <div
                key={c.id}
                className={cn(
                  "history-item group flex items-center gap-0.5 rounded-[15px] border px-1 py-1 text-xs",
                  active
                    ? "nav-active"
                    : "border-transparent text-muted hover:bg-white/45 hover:text-ink dark:hover:bg-white/[0.055]"
                )}
              >
                <button
                  type="button"
                  onClick={() => onSelect(c.id)}
                  className="flex min-w-0 flex-1 items-center gap-2 rounded-[11px] px-1.5 py-1.5 text-left"
                >
                  <span
                    className={cn(
                      "flex h-6 w-6 shrink-0 items-center justify-center rounded-[9px] transition-colors",
                      active
                        ? "bg-accent-soft text-accent"
                        : "bg-hover text-subtle group-hover:text-ink"
                    )}
                  >
                    <MessageSquare className="h-3 w-3" />
                  </span>
                  <span className="truncate text-[12px] font-medium">{c.title}</span>
                </button>
                <button
                  type="button"
                  aria-label={`Delete ${c.title}`}
                  title="Delete conversation"
                  onClick={() => onDelete(c.id)}
                  className="icon-button flex h-6 w-6 shrink-0 items-center justify-center rounded-full text-subtle opacity-100 transition-all hover:bg-red-500/10 hover:text-red-500 focus-visible:opacity-100 sm:opacity-0 sm:group-hover:opacity-100"
                >
                  <Trash2 className="h-3 w-3" />
                </button>
              </div>
            );
          })
        )}
      </div>

      <div className="mt-3 flex shrink-0 items-start gap-2 rounded-[16px] border border-line/70 bg-hover/35 px-3 py-2.5 text-[10.5px] leading-relaxed text-subtle">
        <ShieldCheck className="mt-0.5 h-3.5 w-3.5 shrink-0 text-accent" />
        Live, read-only queries. Every retrieval step is audited.
      </div>
    </>
  );
}

export function AiAssistantPage() {
  const queryClient = useQueryClient();
  const { selectedProvider, setSelectedProvider } = useAppStore();
  const [conversationId, setConversationId] = useState<string | null>(null);
  const [patientContext, setPatientContext] = useState<ActivePatientContext | null>(null);
  const [messages, setMessages] = useState<AiMessageItem[]>([]);
  const [input, setInput] = useState("");
  const [askPlaceholder] = useState(() =>
    typeof window !== "undefined" && window.matchMedia?.("(max-width: 639px)").matches
      ? "Ask Melma about a patient..."
      : "Ask Melma about a patient, OP/IP census, labs, or a discharge summary..."
  );
  const [isRunning, setIsRunning] = useState(false);
  const [editingMsgId, setEditingMsgId] = useState<string | null>(null);
  const [editingDraft, setEditingDraft] = useState("");
  const [editError, setEditError] = useState<string | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [showScrollDown, setShowScrollDown] = useState(false);
  const [activeTurnId, setActiveTurnId] = useState<string | null>(null);
  const [highlightTurnId, setHighlightTurnId] = useState<string | null>(null);
  const [pendingFiles, setPendingFiles] = useState<PendingUpload[]>([]);
  const [pendingPreviewIdx, setPendingPreviewIdx] = useState<number | null>(null);
  const [isDragging, setIsDragging] = useState(false);
  const abortRef = useRef<AbortController | null>(null);
  const bottomRef = useRef<HTMLDivElement | null>(null);
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const dragDepthRef = useRef(0);
  const convIdRef = useRef<string | null>(null);
  const autoFollowRef = useRef(true);

  useEffect(() => {
    convIdRef.current = conversationId;
  }, [conversationId]);

  const providersQuery = useQuery({
    queryKey: ["ai-providers"],
    queryFn: () => apiFetch<{ local_only_mode: boolean; providers: any[] }>("/api/v1/ai/providers"),
  });

  const historyQuery = useQuery({
    queryKey: ["ai-history"],
    queryFn: () => apiFetch<{ conversations: any[] }>("/api/v1/chat/history"),
  });

  const conversations = historyQuery.data?.conversations || [];

  useEffect(() => {
    if (autoFollowRef.current) {
      bottomRef.current?.scrollIntoView({ behavior: "smooth", block: "end" });
    }
  }, [messages, isRunning]);

  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    if (!input) {
      el.style.height = "46px";
      return;
    }
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 176)}px`;
  }, [input]);

  useEffect(() => {
    if (!historyOpen) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setHistoryOpen(false);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [historyOpen]);

  const userTurns = messages
    .filter((m) => m.role === "user")
    .map((m) => ({ id: m.id, title: m.content }));

  const handleScroll = () => {
    const el = scrollRef.current;
    if (!el) return;
    const distFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    autoFollowRef.current = distFromBottom < 120;
    setShowScrollDown(distFromBottom > 140);

    // Track currently visible user prompt for the right-side dot rail
    const turnNodes = el.querySelectorAll<HTMLElement>("[data-turn-id]");
    let currentId: string | null = null;
    const anchorY = el.scrollTop + 140;
    turnNodes.forEach((node) => {
      if (node.offsetTop <= anchorY) {
        currentId = node.dataset.turnId || null;
      }
    });
    if (!currentId && turnNodes.length > 0) {
      currentId = turnNodes[0].dataset.turnId || null;
    }
    setActiveTurnId(currentId);
  };

  const scrollToBottom = () => {
    autoFollowRef.current = true;
    setShowScrollDown(false);
    bottomRef.current?.scrollIntoView({ behavior: "smooth", block: "end" });
  };

  const jumpToTurn = (id: string) => {
    const el = scrollRef.current;
    if (!el) return;
    const node = el.querySelector<HTMLElement>(`[data-turn-id="${CSS.escape(id)}"]`);
    if (!node) return;
    autoFollowRef.current = false;
    node.scrollIntoView({ behavior: "smooth", block: "start" });
    setActiveTurnId(id);
    setHighlightTurnId(id);
    window.setTimeout(() => {
      setHighlightTurnId((prev) => (prev === id ? null : prev));
    }, 1500);
  };

  useEffect(() => {
    if (userTurns.length > 0 && !activeTurnId) {
      setActiveTurnId(userTurns[userTurns.length - 1].id);
    }
  }, [userTurns.length, activeTurnId]);

  const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
  const lastUserMsgId = [...messages].reverse().find((m) => m.role === "user")?.id ?? null;

  const startEditingLast = (m: AiMessageItem) => {
    if (isRunning || m.id !== lastUserMsgId) return;
    setEditError(null);
    setEditingMsgId(m.id);
    setEditingDraft(m.content);
  };

  const cancelEditing = () => {
    setEditError(null);
    setEditingMsgId(null);
    setEditingDraft("");
  };

  const clearPendingFiles = (revoke = true) => {
    setPendingFiles((prev) => {
      if (revoke) {
        prev.forEach((p) => {
          if (p.previewUrl) URL.revokeObjectURL(p.previewUrl);
        });
      }
      return [];
    });
  };

  const handleFilesSelected = async (fileList: FileList | File[]) => {
    const files = Array.from(fileList || []);
    if (!files.length) return;

    const placeholders: PendingUpload[] = files.map((file, idx) => ({
      tempId: `tmp-${Date.now()}-${idx}-${Math.random().toString(36).slice(2, 7)}`,
      name: file.name || `file-${idx + 1}`,
      mime: file.type || "application/octet-stream",
      size: file.size,
      previewUrl: isPreviewableImage(file.type, file.name) ? URL.createObjectURL(file) : undefined,
      uploading: true,
    }));
    setPendingFiles((prev) => [...prev, ...placeholders]);

    let activeConvId = convIdRef.current;
    for (let i = 0; i < files.length; i++) {
      const file = files[i];
      const tempId = placeholders[i].tempId;
      try {
        const fd = new FormData();
        if (activeConvId) fd.append("conversation_id", activeConvId);
        fd.append("file", file);
        const meta = await apiFetch<ChatAttachmentItem & { conversation_id: string }>(
          "/api/v1/ai/attachments",
          { method: "POST", body: fd }
        );
        if (!activeConvId && meta.conversation_id) {
          activeConvId = meta.conversation_id;
          convIdRef.current = meta.conversation_id;
          setConversationId(meta.conversation_id);
          queryClient.invalidateQueries({ queryKey: ["ai-history"] });
        }
        setPendingFiles((prev) =>
          prev.map((p) =>
            p.tempId === tempId
              ? { ...p, uploading: false, meta, name: meta.original_name, mime: meta.mime_type, size: meta.size_bytes }
              : p
          )
        );
      } catch (err: any) {
        setPendingFiles((prev) =>
          prev.map((p) =>
            p.tempId === tempId
              ? { ...p, uploading: false, error: err?.message || "Upload failed" }
              : p
          )
        );
      }
    }
  };

  const removePendingFile = async (tempId: string) => {
    const target = pendingFiles.find((p) => p.tempId === tempId);
    setPendingFiles((prev) => prev.filter((p) => p.tempId !== tempId));
    if (target?.previewUrl) URL.revokeObjectURL(target.previewUrl);
    if (target?.meta?.id) {
      await apiFetch(`/api/v1/ai/attachments/${target.meta.id}`, { method: "DELETE" }).catch(() => {});
    }
  };

  const startNewInquiry = () => {
    if (isRunning) abortRef.current?.abort();
    cancelEditing();
    clearPendingFiles(true);
    convIdRef.current = null;
    setConversationId(null);
    setPatientContext(null);
    setMessages([]);
    setHistoryOpen(false);
    autoFollowRef.current = true;
  };

  const loadConversation = async (id: string) => {
    if (isRunning) abortRef.current?.abort();
    cancelEditing();
    clearPendingFiles(true);
    setHistoryOpen(false);
    convIdRef.current = id;
    setConversationId(id);
    setShowScrollDown(false);
    setActiveTurnId(null);
    autoFollowRef.current = true;
    const [data, ctx] = await Promise.all([
      apiFetch<{ messages: any[] }>(`/api/v1/chat/history?conversation_id=${id}`),
      apiFetch<ActivePatientContext | null>(`/api/v1/chat/context/${id}`).catch(() => null),
    ]);
    setPatientContext(ctx && ctx.uhid ? ctx : null);
    setMessages(
      (data.messages || []).map((m) => ({
        id: m.id,
        feedbackId: m.role === "assistant" ? m.id : undefined,
        role: m.role,
        content: m.content,
        reasoning: m.reasoning,
        provider_name: m.provider_id,
        model: m.model,
        latency_ms: m.latency_ms,
        structured_cards: Array.isArray(m.structured_cards) ? m.structured_cards : [],
        attachments: Array.isArray(m.attachments) ? m.attachments : [],
        animateReply: m.role === "assistant" && Boolean(m.content),
        completed: true,
      }))
    );
  };

  const deleteConversation = async (id: string) => {
    await apiFetch(`/api/v1/chat/history/${id}`, { method: "DELETE" });
    if (conversationId === id) {
      setConversationId(null);
      setPatientContext(null);
      setMessages([]);
      autoFollowRef.current = true;
    }
    queryClient.invalidateQueries({ queryKey: ["ai-history"] });
  };

  const clearPatientContext = async () => {
    if (!conversationId) {
      setPatientContext(null);
      return;
    }
    await apiFetch(`/api/v1/chat/context/${conversationId}`, { method: "DELETE" }).catch(() => {});
    setPatientContext(null);
  };

  const isUploadingFiles = pendingFiles.some((p) => p.uploading);
  const readyAttachments = pendingFiles.filter((p) => !p.uploading && !p.error && p.meta);

  const sendQuestion = async (raw?: string, editTargetId?: string) => {
    const isEdit = Boolean(editTargetId && conversationId);
    const attachedForSend = isEdit ? [] : readyAttachments.map((p) => p.meta!);
    const rawText = (raw ?? input).trim();
    if (isRunning || isUploadingFiles) return;
    if (!rawText && attachedForSend.length === 0) return;

    const q = rawText || "Please review and summarize the attached file(s).";
    const prevMessagesSnapshot = messages;
    const prevCtxSnapshot = patientContext;

    if (!isEdit) {
      setInput("");
      clearPendingFiles(true);
    } else {
      cancelEditing();
    }
    setHistoryOpen(false);
    autoFollowRef.current = true;

    const userMsgId = `u-${Date.now()}`;
    const aiMsgId = `a-${Date.now()}`;

    setMessages((prev) => {
      const base = isEdit
        ? (() => {
            const idx = prev.findIndex((m) => m.id === editTargetId);
            return idx >= 0 ? prev.slice(0, idx) : prev;
          })()
        : prev;
      return [
        ...base,
        { id: userMsgId, role: "user", content: q, attachments: attachedForSend },
        {
          id: aiMsgId,
          role: "assistant",
          content: "",
          tool_trace: [],
          structured_cards: [],
          status_label: isEdit ? "Clearing last turn & re-checking" : attachedForSend.length > 0 ? "Reading attached files" : "Understanding request",
        },
      ];
    });

    const ctrl = new AbortController();
    abortRef.current = ctrl;
    setIsRunning(true);
    let receivedStreamEvent = false;

    try {
      await streamAiChat(
        {
          message: q,
          conversation_id: convIdRef.current ?? conversationId,
          provider: selectedProvider,
          stream: true,
          ...(attachedForSend.length > 0
            ? { attachment_ids: attachedForSend.map((a) => a.id) }
            : {}),
          ...(isEdit
            ? {
                edit_last_turn: true,
                ...(editTargetId && UUID_RE.test(editTargetId)
                  ? { edit_last_message_id: editTargetId }
                  : {}),
              }
            : {}),
        },
        {
          onConversation: (cid) => {
            receivedStreamEvent = true;
            setConversationId(cid);
          },
          onStatus: (st) => {
            setMessages((prev) =>
              prev.map((m) => (m.id === aiMsgId ? { ...m, status_label: st.label } : m))
            );
          },
          onToolStart: (t) => {
            setMessages((prev) =>
              prev.map((m) =>
                m.id === aiMsgId
                  ? {
                      ...m,
                      status_label: t.label,
                      tool_trace: [
                        ...(m.tool_trace || []),
                        {
                          tool_call_id: t.tool_call_id,
                          tool_name: t.tool_name,
                          label: t.label,
                          status: "running" as const,
                        },
                      ],
                    }
                  : m
              )
            );
          },
          onToolEnd: (t) => {
            setMessages((prev) =>
              prev.map((m) => {
                if (m.id !== aiMsgId) return m;
                const nextTrace = (m.tool_trace || []).map((item) =>
                  item.tool_call_id === t.tool_call_id
                    ? { ...item, status: t.status as any, duration_ms: t.duration_ms }
                    : item
                );
                const stillRunning = nextTrace.some((item) => item.status === "running");
                return {
                  ...m,
                  tool_trace: nextTrace,
                  status_label: stillRunning ? m.status_label : "Putting the findings together",
                };
              })
            );
          },
          onCard: (card) => {
            setMessages((prev) =>
              prev.map((m) =>
                m.id === aiMsgId
                  ? { ...m, structured_cards: [...(m.structured_cards || []), card] }
                  : m
              )
            );
          },
          onPatientContext: (ctx) => {
            if (ctx === null) setPatientContext(null);
            else if (ctx && ctx.uhid) setPatientContext(ctx);
          },
          onFinal: (data) => {
            if (data.patient_context === null) {
              setPatientContext(null);
            } else if (data.patient_context && data.patient_context.uhid) {
              setPatientContext(data.patient_context);
            }
            // Stop bottom-following here. AssistantReply scrolls to the start of the new answer
            // so the word-by-word reveal is read from the first line, not missed below the fold.
            autoFollowRef.current = false;
            setMessages((prev) =>
              prev.map((m) => {
                if (m.id === userMsgId && data.user_message_id) {
                  return {
                    ...m,
                    id: data.user_message_id,
                    attachments: Array.isArray(data.user_attachments) && data.user_attachments.length > 0
                      ? data.user_attachments
                      : m.attachments,
                  };
                }
                if (m.id !== aiMsgId) return m;
                const finalCards = Array.isArray(data.structured_cards) && data.structured_cards.length > 0
                  ? data.structured_cards
                  : m.structured_cards || [];
                return {
                  ...m,
                  feedbackId: data.message_id,
                  content: data.content || "",
                  reasoning: data.reasoning,
                  provider_name: data.provider_name,
                  model: data.model,
                  latency_ms: data.usage?.latency_ms,
                  switched_from: data.switched_from,
                  structured_cards: finalCards,
                  status_label: undefined,
                  animateReply: true,
                  justArrived: true,
                  completed: true,
                };
              })
            );
            queryClient.invalidateQueries({ queryKey: ["ai-history"] });
          },
          onError: (err) => {
            setMessages((prev) =>
              prev.map((m) =>
                m.id === aiMsgId
                  ? {
                      ...m,
                      error: err.message,
                      status_label: undefined,
                      completed: true,
                    }
                  : m
              )
            );
          },
        },
        ctrl.signal
      );
    } catch (err: any) {
      const aborted = err?.name === "AbortError";
      // If editing failed before the backend accepted/truncated the turn (e.g., 409 Conflict), restore prior state.
      if (isEdit && !receivedStreamEvent && !aborted) {
        setMessages(prevMessagesSnapshot);
        setPatientContext(prevCtxSnapshot);
        setEditingMsgId(editTargetId || null);
        setEditingDraft(q);
        setEditError(err?.message || "Could not edit the last message.");
        setIsRunning(false);
        abortRef.current = null;
        return;
      }
      setMessages((prev) =>
        prev.map((m) =>
          m.id === aiMsgId
            ? aborted
              ? { ...m, aborted: true, completed: true, status_label: undefined }
              : {
                  ...m,
                  error: err?.message || "Request failed.",
                  completed: true,
                  status_label: undefined,
                }
            : m
        )
      );
    } finally {
      // If the stream closed without a final or error event, never leave the thinking state stuck.
      setMessages((prev) =>
        prev.map((m) =>
          m.id === aiMsgId && !m.completed && !m.content && !m.error
            ? {
                ...m,
                error: "The connection closed before an answer arrived. Please try again.",
                completed: true,
                status_label: undefined,
              }
            : m
        )
      );
      setIsRunning(false);
      abortRef.current = null;
    }
  };

  const sendFeedback = async (messageId: string, rating: 1 | -1) => {
    setMessages((prev) =>
      prev.map((m) =>
        m.feedbackId === messageId ? { ...m, feedback: rating } : m
      )
    );
    await apiFetch("/api/v1/ai/feedback", {
      method: "POST",
      body: JSON.stringify({ conversation_id: conversationId, message_id: messageId, rating }),
    }).catch(() => {});
  };

  return (
    <div className="flex h-full min-h-0">
      {/* AI History Rail (desktop) */}
      <aside className="glass-panel m-3 mr-0 hidden w-[262px] shrink-0 flex-col rounded-[30px] p-3 lg:flex">
        <HistoryBody
          conversations={conversations}
          conversationId={conversationId}
          isLoading={historyQuery.isLoading}
          onNew={startNewInquiry}
          onSelect={loadConversation}
          onDelete={deleteConversation}
        />
      </aside>

      {/* Mobile history drawer */}
      {historyOpen && (
        <div className="fixed inset-0 z-50 lg:hidden" role="dialog" aria-modal="true" aria-label="Conversation history">
          <button
            type="button"
            aria-label="Close conversations"
            onClick={() => setHistoryOpen(false)}
            className="fade-enter absolute inset-0 bg-[#07131f]/45 backdrop-blur-sm"
          />
          <aside className="glass-panel drawer-enter absolute inset-y-3 left-3 flex w-[min(320px,calc(100vw-24px))] flex-col rounded-[30px] p-3">
            <HistoryBody
              conversations={conversations}
              conversationId={conversationId}
              isLoading={historyQuery.isLoading}
              onNew={startNewInquiry}
              onSelect={loadConversation}
              onDelete={deleteConversation}
              onClose={() => setHistoryOpen(false)}
            />
          </aside>
        </div>
      )}

      {/* Main Conversation Column */}
      <section className="flex min-w-0 flex-1 flex-col px-3 pb-3 pt-3 sm:px-5">
        <header className="glass-panel flex shrink-0 items-center justify-between gap-2.5 rounded-[24px] px-3 py-2.5 sm:px-4">
          <div className="flex min-w-0 items-center gap-2.5">
            <button
              type="button"
              onClick={() => setHistoryOpen(true)}
              aria-label="Open conversations"
              className="glass-chip icon-button flex h-9 w-9 shrink-0 items-center justify-center rounded-[14px] text-muted hover:text-ink lg:hidden"
            >
              <History className="h-4 w-4" />
            </button>
            <div className="brand-tile hidden h-9 w-9 shrink-0 items-center justify-center rounded-[14px] sm:flex">
              <Sparkles className="h-4 w-4" />
            </div>
            <div className="min-w-0">
              <div className="truncate text-[13.5px] font-semibold leading-tight tracking-[-0.01em] text-ink">
                <span className="sm:hidden">Melma AI</span>
                <span className="hidden sm:inline">Melma Hospital Intelligence</span>
              </div>
              <div className="mt-1 hidden truncate text-[11px] leading-none text-subtle sm:block">
                Live, read-only answers from AOSTA HIS
              </div>
            </div>
          </div>

          <div className="flex shrink-0 items-center gap-2">
            {providersQuery.data?.local_only_mode && (
              <Badge tone="accent" className="hidden md:inline-flex">
                Local-only PHI mode
              </Badge>
            )}
            <div className="relative w-[130px] sm:w-[210px]">
              <select
                value={selectedProvider}
                onChange={(e) => setSelectedProvider(e.target.value)}
                aria-label="Select AI provider"
                className="glass-select h-9 w-full appearance-none truncate rounded-full pl-3.5 pr-8 text-[12px] font-semibold text-ink"
              >
                <option value="auto">Auto failover</option>
                {(providersQuery.data?.providers || []).map((p: any) => (
                  <option key={p.id} value={p.id}>
                    {p.name} ({p.model})
                  </option>
                ))}
              </select>
              <ChevronDown className="pointer-events-none absolute right-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-subtle" />
            </div>
          </div>
        </header>

        {patientContext && patientContext.uhid && (
          <div className="glass-chip soft-enter mt-3 flex shrink-0 flex-wrap items-center justify-between gap-2 rounded-[20px] px-3 py-2 text-xs">
            <div className="flex min-w-0 flex-wrap items-center gap-2">
              <span className="starter-icon flex h-7 w-7 shrink-0 items-center justify-center rounded-[10px]">
                <UserCheck className="h-3.5 w-3.5" />
              </span>
              <span className="truncate text-[12.5px] font-semibold text-ink">
                {patientContext.patient_name || "Active patient"}
              </span>
              <Badge tone="accent">UHID {patientContext.uhid}</Badge>
              {patientContext.ip_no && <Badge tone="neutral">IP {patientContext.ip_no}</Badge>}
              {patientContext.classification && (
                <Badge tone={patientContext.classification === "ZPATIENT" ? "warn" : "neutral"}>
                  {patientContext.classification}
                </Badge>
              )}
              {patientContext.department && (
                <span className="hidden text-[11.5px] text-muted sm:inline">{patientContext.department}</span>
              )}
            </div>
            <button
              type="button"
              onClick={clearPatientContext}
              className="inline-flex items-center gap-1 rounded-full px-2.5 py-1.5 text-[11px] font-semibold text-muted transition-all duration-300 hover:bg-hover hover:text-ink"
              title="Clear locked patient context for this conversation"
            >
              <X className="h-3 w-3" />
              Clear context
            </button>
          </div>
        )}

        <div
          className="glass-panel relative mt-3 flex min-h-0 flex-1 flex-col overflow-hidden rounded-[30px]"
          onDragEnter={(e) => {
            if (!e.dataTransfer?.types?.includes("Files")) return;
            e.preventDefault();
            dragDepthRef.current += 1;
            setIsDragging(true);
          }}
          onDragOver={(e) => {
            if (!e.dataTransfer?.types?.includes("Files")) return;
            e.preventDefault();
          }}
          onDragLeave={(e) => {
            if (!e.dataTransfer?.types?.includes("Files")) return;
            e.preventDefault();
            dragDepthRef.current = Math.max(0, dragDepthRef.current - 1);
            if (dragDepthRef.current === 0) setIsDragging(false);
          }}
          onDrop={(e) => {
            e.preventDefault();
            dragDepthRef.current = 0;
            setIsDragging(false);
            if (e.dataTransfer?.files?.length) {
              void handleFilesSelected(e.dataTransfer.files);
            }
          }}
        >
          {isDragging && (
            <div className="pointer-events-none absolute inset-3 z-40 flex flex-col items-center justify-center gap-2 rounded-[24px] border-2 border-dashed border-accent bg-surface/85 backdrop-blur-md">
              <span className="flex h-12 w-12 items-center justify-center rounded-2xl bg-accent-soft text-accent">
                <Upload className="h-6 w-6" />
              </span>
              <p className="text-sm font-semibold text-ink">Drop files to attach to Melma</p>
              <p className="text-xs text-muted">Images, PDF, DOCX, Excel, CSV, PPTX, audio, video, or any file (max 15 MB)</p>
            </div>
          )}
          <ChatTurnRail
            turns={userTurns}
            activeTurnId={activeTurnId}
            onSelect={jumpToTurn}
          />
          <div
            ref={scrollRef}
            onScroll={handleScroll}
            className="chat-surface scroll-area relative flex-1 overflow-y-auto px-3 py-5 sm:px-6 sm:py-8"
          >
            <div className="mx-auto max-w-3xl">
              {messages.length === 0 ? (
                <div className="flex min-h-[420px] flex-col items-center justify-center py-3 text-center sm:min-h-[520px] sm:py-10">
                  <div className="liquid-orb orb-halo mb-4 h-16 w-16 sm:mb-6 sm:h-[88px] sm:w-[88px]">
                    <MelmaMark size={32} className="sm:hidden" />
                    <MelmaMark size={38} className="hidden sm:block" />
                  </div>

                  <span
                    className="glass-chip soft-enter inline-flex items-center gap-2 rounded-full px-3 py-1.5 text-[10.5px] font-semibold text-muted sm:px-3.5 sm:text-[11px]"
                    style={{ "--enter-delay": "70ms" } as CSSProperties}
                  >
                    <span className="hero-kicker-dot h-1.5 w-1.5 rounded-full bg-accent" />
                    Hospital intelligence · live &amp; read-only
                  </span>

                  <h2
                    className="soft-enter mt-4 font-display text-[34px] leading-[1.02] tracking-[-0.02em] text-ink sm:mt-5 sm:text-[52px]"
                    style={{ "--enter-delay": "130ms" } as CSSProperties}
                  >
                    What would you like{" "}
                    <span className="bg-gradient-to-r from-accent via-[#2b8bcb] to-[#5b6ee8] bg-clip-text italic text-transparent">
                      to know?
                    </span>
                  </h2>

                  <p
                    className="soft-enter mt-3 max-w-[540px] text-[13px] leading-relaxed text-muted sm:mt-4 sm:text-[14.5px]"
                    style={{ "--enter-delay": "190ms" } as CSSProperties}
                  >
                    Ask in plain language. Melma queries AOSTA HIS live and read-only, with ZPATIENT
                    separation and role-based access.
                  </p>

                  <div className="mt-5 grid w-full gap-2 text-left sm:mt-7 sm:grid-cols-2 sm:gap-3">
                    {STARTER_PROMPTS.map((item, idx) => {
                      const Icon = item.icon;
                      return (
                        <button
                          key={item.prompt}
                          type="button"
                          onClick={() => sendQuestion(item.prompt)}
                          style={{ "--enter-delay": `${250 + idx * 70}ms` } as CSSProperties}
                          className="starter-card glass-soft soft-enter group flex items-center gap-3 rounded-[20px] p-3 text-left sm:gap-3.5 sm:rounded-[22px] sm:p-4"
                        >
                          <span className="starter-icon flex h-10 w-10 shrink-0 items-center justify-center rounded-[14px] sm:h-11 sm:w-11 sm:rounded-[15px]">
                            <Icon className="h-[18px] w-[18px] transition-transform duration-500 group-hover:-rotate-3 group-hover:scale-110 sm:h-5 sm:w-5" />
                          </span>
                          <span className="relative z-10 min-w-0 flex-1">
                            <span className="block truncate text-[13px] font-semibold text-ink">{item.title}</span>
                            <span className="mt-0.5 block text-[11.5px] leading-relaxed text-muted">{item.hint}</span>
                          </span>
                          <ArrowUp className="relative z-10 h-4 w-4 shrink-0 rotate-45 text-subtle opacity-60 transition-all duration-300 group-hover:-translate-y-0.5 group-hover:translate-x-0.5 group-hover:text-accent group-hover:opacity-100" />
                        </button>
                      );
                    })}
                  </div>

                  <div
                    className="soft-enter mt-6 hidden flex-wrap items-center justify-center gap-x-4 gap-y-2 text-[11px] text-subtle sm:flex"
                    style={{ "--enter-delay": "560ms" } as CSSProperties}
                  >
                    <span className="inline-flex items-center gap-1.5">
                      <ShieldCheck className="h-3.5 w-3.5 text-accent" />
                      Read-only by design
                    </span>
                    <span className="hidden h-1 w-1 rounded-full bg-line sm:block" />
                    <span>ZPATIENT separated</span>
                    <span className="hidden h-1 w-1 rounded-full bg-line sm:block" />
                    <span>Audited access</span>
                  </div>
                </div>
              ) : (
                <div className="space-y-7 pb-2 sm:space-y-8">
                  {messages.map((m) =>
                    m.role === "user" ? (
                      <div
                        key={m.id}
                        data-turn-id={m.id}
                        className="group msg-in-right flex scroll-mt-6 flex-col items-end gap-1.5"
                      >
                        {editingMsgId === m.id ? (
                          <div className="glass-panel w-full max-w-[92%] rounded-[22px] border border-accent/40 p-3 shadow-lg sm:max-w-[82%]">
                            <textarea
                              value={editingDraft}
                              onChange={(e) => setEditingDraft(e.target.value)}
                              autoFocus
                              rows={Math.min(6, Math.max(2, editingDraft.split("\n").length))}
                              aria-label="Edit last message"
                              onKeyDown={(e) => {
                                if (e.key === "Escape") {
                                  e.preventDefault();
                                  cancelEditing();
                                } else if (e.key === "Enter" && !e.shiftKey) {
                                  e.preventDefault();
                                  if (editingDraft.trim()) void sendQuestion(editingDraft, m.id);
                                }
                              }}
                              className="w-full resize-none rounded-[14px] border border-line/70 bg-canvas/80 px-3 py-2 text-[14px] leading-relaxed text-ink outline-none focus:border-accent/60"
                            />
                            <div className="mt-2 flex flex-wrap items-center justify-between gap-2">
                              <span className={cn("text-[11px]", editError ? "font-medium text-red-500" : "text-subtle")}>
                                {editError || "Replaces last message & clears its AI memory for a fresh answer."}
                              </span>
                              <div className="flex items-center gap-1.5">
                                <button
                                  type="button"
                                  onClick={cancelEditing}
                                  className="rounded-full border border-line bg-surface px-3 py-1 text-[11.5px] font-semibold text-muted transition-colors hover:text-ink"
                                >
                                  Cancel
                                </button>
                                <button
                                  type="button"
                                  disabled={!editingDraft.trim()}
                                  onClick={() => void sendQuestion(editingDraft, m.id)}
                                  className="btn-liquid rounded-full px-3.5 py-1 text-[11.5px] font-semibold disabled:opacity-45"
                                >
                                  Save &amp; regenerate
                                </button>
                              </div>
                            </div>
                          </div>
                        ) : (
                          <>
                            {m.attachments && m.attachments.length > 0 && (
                              <MessageAttachmentList items={m.attachments} align="end" />
                            )}
                            <div
                              className={cn(
                                "user-bubble max-w-[88%] whitespace-pre-wrap rounded-[24px] rounded-br-[9px] px-4 py-3 text-[14.5px] leading-relaxed transition-shadow duration-300 sm:max-w-[78%] sm:px-[18px]",
                                highlightTurnId === m.id && "ring-2 ring-accent/70 shadow-[0_0_24px_rgba(45,212,191,0.35)]"
                              )}
                            >
                              <span className="relative z-10">{m.content}</span>
                            </div>
                            {m.id === lastUserMsgId && !isRunning && Boolean(conversationId) && (
                              <button
                                type="button"
                                onClick={() => startEditingLast(m)}
                                aria-label="Edit last message"
                                title="Edit last message (clears last turn memory & regenerates)"
                                className="inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium text-subtle transition-colors hover:bg-hover hover:text-accent"
                              >
                                <Pencil className="h-3 w-3" />
                                Edit
                              </button>
                            )}
                          </>
                        )}
                      </div>
                    ) : (
                      <AssistantReply
                        key={m.id}
                        message={m}
                        onQuickAsk={(q) => sendQuestion(q)}
                        onFeedback={sendFeedback}
                      />
                    )
                  )}
                  <div ref={bottomRef} className="h-px w-full" />
                </div>
              )}
            </div>
          </div>

          <form
            onSubmit={(e) => {
              e.preventDefault();
              sendQuestion();
            }}
            className="relative shrink-0 px-3 pb-3 pt-1 sm:px-5 sm:pb-5 sm:pt-2"
          >
            {showScrollDown && messages.length > 0 && (
              <button
                type="button"
                onClick={scrollToBottom}
                aria-label="Scroll to latest message"
                title="Scroll to bottom"
                className="glass-chip icon-button absolute -top-11 left-1/2 z-30 flex h-9 w-9 -translate-x-1/2 items-center justify-center rounded-full border border-line/80 text-ink shadow-lg backdrop-blur-md transition-all hover:-translate-y-0.5 hover:border-accent/60 hover:text-accent"
              >
                <ArrowDown className="h-4 w-4" />
              </button>
            )}
            <div className="composer-glass mx-auto max-w-3xl rounded-[26px] p-2 sm:p-2.5">
              {pendingFiles.length > 0 && (
                <div className="mb-2 flex flex-wrap gap-2 px-1 pt-0.5">
                  {pendingFiles.map((pf, idx) => (
                    <PendingAttachmentChip
                      key={pf.tempId}
                      name={pf.name}
                      mime={pf.mime}
                      size={pf.size}
                      previewUrl={pf.previewUrl}
                      uploading={pf.uploading}
                      error={pf.error}
                      onPreview={
                        pf.meta || pf.previewUrl
                          ? () => setPendingPreviewIdx(idx)
                          : undefined
                      }
                      onRemove={() => {
                        setPendingPreviewIdx(null);
                        void removePendingFile(pf.tempId);
                      }}
                    />
                  ))}
                  <FilePreviewModal
                    items={pendingFiles.map((pf) => ({
                      id: pf.meta?.id || pf.tempId,
                      original_name: pf.name,
                      mime_type: pf.mime,
                      size_bytes: pf.size,
                      download_url: pf.meta?.download_url || pf.previewUrl || "",
                      is_image: pf.meta?.is_image ?? isPreviewableImage(pf.mime, pf.name),
                    }))}
                    index={pendingPreviewIdx}
                    onIndexChange={(next) => setPendingPreviewIdx(next)}
                    onClose={() => setPendingPreviewIdx(null)}
                  />
                </div>
              )}
              <div className="flex items-end gap-2">
                <input
                  ref={fileInputRef}
                  type="file"
                  multiple
                  hidden
                  onChange={(e) => {
                    if (e.target.files?.length) void handleFilesSelected(e.target.files);
                    e.target.value = "";
                  }}
                />
                <button
                  type="button"
                  onClick={() => fileInputRef.current?.click()}
                  disabled={isRunning}
                  aria-label="Attach files"
                  title="Attach images, PDF, DOCX, Excel, or any file (max 15 MB)"
                  className="glass-chip icon-button mb-0.5 flex h-10 w-10 shrink-0 items-center justify-center rounded-[15px] text-muted hover:text-accent disabled:opacity-40"
                >
                  {isUploadingFiles ? (
                    <Loader2 className="h-4 w-4 animate-spin text-accent" />
                  ) : (
                    <Paperclip className="h-4 w-4" />
                  )}
                </button>
                <textarea
                  ref={textareaRef}
                  rows={1}
                  value={input}
                  onChange={(e) => setInput(e.target.value)}
                  onPaste={(e) => {
                    const files = Array.from(e.clipboardData?.files || []);
                    if (files.length > 0) {
                      e.preventDefault();
                      void handleFilesSelected(files);
                    }
                  }}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && !e.shiftKey) {
                      e.preventDefault();
                      sendQuestion();
                    }
                  }}
                  placeholder={askPlaceholder}
                  className="max-h-44 min-h-[46px] flex-1 resize-none bg-transparent px-2 py-2.5 text-[14.5px] leading-relaxed text-ink placeholder:text-subtle focus:outline-none"
                />
                {isRunning ? (
                  <button
                    type="button"
                    onClick={() => abortRef.current?.abort()}
                    aria-label="Stop response"
                    className="stop-button icon-button flex h-11 shrink-0 items-center gap-2 rounded-[17px] px-3.5 text-xs font-semibold"
                  >
                    <Square className="h-3 w-3 fill-current" />
                    <span className="hidden sm:inline">Stop</span>
                  </button>
                ) : (
                  <button
                    type="submit"
                    disabled={isUploadingFiles || (!input.trim() && readyAttachments.length === 0)}
                    aria-label="Send message"
                    className="send-button icon-button flex h-11 w-11 shrink-0 items-center justify-center rounded-[17px]"
                  >
                    <ArrowUp className="h-[18px] w-[18px]" />
                  </button>
                )}
              </div>
              <div className="flex items-center justify-between gap-3 px-3 pb-1 pt-0.5 text-[10.5px] text-subtle">
                <span className="hidden sm:inline">Attach any file (15 MB) · Drag &amp; drop or paste images · Enter to send</span>
                <span className="sm:hidden">Attach any file or ask Melma</span>
                <span className="inline-flex shrink-0 items-center gap-1.5 font-medium">
                  <span
                    className={cn(
                      "h-1.5 w-1.5 rounded-full",
                      isRunning || isUploadingFiles ? "animate-pulse bg-accent" : "bg-emerald-500"
                    )}
                  />
                  {isUploadingFiles ? "Uploading..." : isRunning ? "Melma is working" : "Ready"}
                </span>
              </div>
            </div>
          </form>
        </div>
      </section>
    </div>
  );
}
