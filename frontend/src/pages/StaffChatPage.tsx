import React, { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Loader2, MessageSquare, Paperclip, Plus, Send, Upload, Users, X } from "lucide-react";
import { apiFetch } from "../lib/api";
import { useAppStore } from "../store/appStore";
import { ChatSocketClient } from "../lib/ws";
import { formatTimeShort } from "../lib/utils";
import { MessageAttachmentList, isPreviewableImage } from "../components/AttachmentChip";
import { Badge, Button, Input } from "../components/ui/primitives";

export function StaffChatPage() {
  const queryClient = useQueryClient();
  const { user, setWsConnected, wsConnected } = useAppStore();
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [draft, setDraft] = useState("");
  const [newTitle, setNewTitle] = useState("");
  const [showNew, setShowNew] = useState(false);
  const [typingUser, setTypingUser] = useState<string | null>(null);
  const [isUploading, setIsUploading] = useState(false);
  const [uploadError, setUploadError] = useState<string | null>(null);
  const [isDragging, setIsDragging] = useState(false);
  const dragDepthRef = useRef(0);
  const fileRef = useRef<HTMLInputElement | null>(null);
  const socketRef = useRef<ChatSocketClient | null>(null);
  const bottomRef = useRef<HTMLDivElement | null>(null);

  const convsQuery = useQuery({
    queryKey: ["staff-convs"],
    queryFn: () => apiFetch<any[]>("/api/v1/conversations"),
  });

  const messagesQuery = useQuery({
    queryKey: ["staff-msgs", selectedId],
    queryFn: () => apiFetch<any[]>(`/api/v1/conversations/${selectedId}/messages`),
    enabled: Boolean(selectedId),
  });

  useEffect(() => {
    if (!selectedId && convsQuery.data?.length) {
      setSelectedId(convsQuery.data[0].id);
    }
  }, [convsQuery.data, selectedId]);

  useEffect(() => {
    if (!user) return;
    const sock = new ChatSocketClient(
      (pkt) => {
        if (pkt.event === "message.created") {
          queryClient.invalidateQueries({ queryKey: ["staff-msgs", pkt.conversation_id] });
          queryClient.invalidateQueries({ queryKey: ["staff-convs"] });
        } else if (pkt.event === "typing" && pkt.conversation_id === selectedId && pkt.payload?.user_id !== user?.id) {
          setTypingUser(pkt.payload?.full_name || "Someone");
          window.setTimeout(() => setTypingUser(null), 2000);
        }
      },
      (ok) => setWsConnected(ok)
    );
    void sock.connect();
    socketRef.current = sock;
    return () => sock.close();
  }, [selectedId, user?.id, queryClient, setWsConnected]);

  useEffect(() => {
    bottomRef.current?.scrollIntoView({ behavior: "smooth" });
  }, [messagesQuery.data]);

  const sendMessage = async (e?: React.FormEvent) => {
    e?.preventDefault();
    if (!selectedId || !draft.trim()) return;
    const text = draft.trim();
    setDraft("");
    await apiFetch(`/api/v1/conversations/${selectedId}/messages`, {
      method: "POST",
      body: JSON.stringify({ content: text }),
    });
    queryClient.invalidateQueries({ queryKey: ["staff-msgs", selectedId] });
  };

  const createGroup = async () => {
    if (!newTitle.trim()) return;
    const res = await apiFetch<any>("/api/v1/conversations", {
      method: "POST",
      body: JSON.stringify({ title: newTitle.trim(), kind: "group" }),
    });
    setNewTitle("");
    setShowNew(false);
    await queryClient.invalidateQueries({ queryKey: ["staff-convs"] });
    setSelectedId(res.id);
  };

  const uploadFiles = async (fileList: FileList | File[]) => {
    const files = Array.from(fileList || []);
    if (!selectedId || !files.length) return;
    setUploadError(null);
    setIsUploading(true);
    try {
      for (const file of files) {
        const fd = new FormData();
        fd.append("file", file);
        const meta = await apiFetch<any>(`/api/v1/conversations/${selectedId}/attachments`, {
          method: "POST",
          body: fd,
        });
        await apiFetch(`/api/v1/conversations/${selectedId}/messages`, {
          method: "POST",
          body: JSON.stringify({
            content: `Shared file: ${meta.original_name}`,
            message_type: "file",
            metadata: {
              attachment_id: meta.id,
              original_name: meta.original_name,
              mime_type: meta.mime_type,
              size_bytes: meta.size_bytes,
              is_image: meta.is_image,
              download_url: `/api/v1/attachments/${meta.id}/download`,
            },
          }),
        });
      }
      queryClient.invalidateQueries({ queryKey: ["staff-msgs", selectedId] });
    } catch (err: any) {
      setUploadError(err?.message || "Failed to upload file.");
    } finally {
      setIsUploading(false);
    }
  };

  const conversations = convsQuery.data || [];
  const selectedConv = conversations.find((c: any) => c.id === selectedId);
  const messages = messagesQuery.data || [];

  return (
    <div className="flex h-full min-h-0">
      {/* Channels rail */}
      <aside className="glass-panel m-3 mr-0 hidden w-[262px] shrink-0 flex-col rounded-[30px] p-3 md:flex">
        <div className="flex items-center justify-between gap-2 px-2 pb-2.5 pt-1">
          <div className="flex items-center gap-2 text-[10px] font-bold uppercase tracking-[0.18em] text-subtle">
            <MessageSquare className="h-3.5 w-3.5 text-accent" />
            Hospital channels
          </div>
          <button
            type="button"
            aria-label="New channel"
            title="New channel"
            onClick={() => setShowNew((v) => !v)}
            className="glass-chip icon-button flex h-7 w-7 items-center justify-center rounded-full text-muted hover:text-ink"
          >
            {showNew ? <X className="h-3.5 w-3.5" /> : <Plus className="h-3.5 w-3.5" />}
          </button>
        </div>

        {showNew && (
          <div className="glass-chip mb-2.5 flex items-center gap-1.5 rounded-[18px] p-1.5">
            <Input
              placeholder="Channel name"
              value={newTitle}
              onChange={(e) => setNewTitle(e.target.value)}
              className="h-8 rounded-xl border-transparent bg-transparent px-2 text-xs"
            />
            <Button size="sm" className="h-8 shrink-0 rounded-xl px-3" onClick={createGroup}>
              Add
            </Button>
          </div>
        )}

        <div className="scroll-area min-h-0 flex-1 space-y-1 overflow-y-auto pr-1">
          {convsQuery.isLoading ? (
            <div className="space-y-2 px-1 pt-1.5">
              {[0, 1, 2].map((i) => (
                <div key={i} className="shimmer-line h-9 rounded-[14px] opacity-60" />
              ))}
            </div>
          ) : conversations.length === 0 ? (
            <div className="flex flex-col items-center gap-1.5 px-4 py-9 text-center">
              <span className="starter-icon mb-1 flex h-10 w-10 items-center justify-center rounded-[14px]">
                <Users className="h-4 w-4" />
              </span>
              <p className="text-xs font-semibold text-muted">No channels yet</p>
              <p className="text-[11px] leading-relaxed text-subtle">Create a channel to start a care-team conversation.</p>
            </div>
          ) : (
            conversations.map((c: any) => {
              const active = c.id === selectedId;
              return (
                <button
                  key={c.id}
                  type="button"
                  onClick={() => setSelectedId(c.id)}
                  className={`history-item flex w-full items-center justify-between gap-2 rounded-[15px] border px-3 py-2.5 text-left text-xs ${
                    active
                      ? "nav-active"
                      : "border-transparent text-muted hover:bg-white/45 hover:text-ink dark:hover:bg-white/[0.055]"
                  }`}
                >
                  <span className="flex min-w-0 items-center gap-2">
                    <span
                      className={`flex h-6 w-6 shrink-0 items-center justify-center rounded-[9px] ${
                        active ? "bg-accent-soft text-accent" : "bg-hover text-subtle"
                      }`}
                    >
                      <MessageSquare className="h-3 w-3" />
                    </span>
                    <span className="truncate text-[12px] font-medium">{c.title}</span>
                  </span>
                  <span className="inline-flex shrink-0 items-center gap-1 text-[10.5px] tabular-nums text-subtle">
                    <Users className="h-3 w-3" />
                    {c.member_count}
                  </span>
                </button>
              );
            })
          )}
        </div>

        <div className="mt-3 flex items-center gap-2 rounded-[16px] border border-line/70 bg-hover/35 px-3 py-2.5 text-[10.5px] text-subtle">
          <span
            className={`h-2 w-2 shrink-0 rounded-full ${
              wsConnected ? "bg-emerald-500 shadow-[0_0_0_3px_rgba(16,185,129,.16)]" : "bg-amber-500"
            }`}
          />
          <span>{wsConnected ? "Real-time connected" : "Reconnecting WebSocket"}</span>
        </div>
      </aside>

      {/* Channel */}
      <section className="flex min-w-0 flex-1 flex-col px-3 pb-3 pt-3 sm:px-5">
        <header className="glass-panel flex shrink-0 items-center justify-between gap-3 rounded-[24px] px-3.5 py-2.5 sm:px-4">
          <div className="flex min-w-0 items-center gap-2.5">
            <div className="brand-tile hidden h-9 w-9 shrink-0 items-center justify-center rounded-[14px] sm:flex">
              <Users className="h-4 w-4" />
            </div>
            <div className="min-w-0">
              <div className="truncate text-[13.5px] font-semibold leading-tight tracking-[-0.01em] text-ink">
                {selectedConv?.title || "Staff Chat"}
              </div>
              <div className="mt-1 text-[11px] leading-none text-subtle">
                {selectedConv?.member_count ?? 0} member{selectedConv?.member_count === 1 ? "" : "s"} · Care team
              </div>
            </div>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            <select
              value={selectedId || ""}
              onChange={(e) => setSelectedId(e.target.value)}
              aria-label="Select channel"
              className="glass-select h-9 w-[142px] rounded-full px-3 text-xs font-semibold text-ink md:hidden"
            >
              {conversations.length === 0 && <option value="">No channels</option>}
              {conversations.map((c: any) => (
                <option key={c.id} value={c.id}>
                  {c.title}
                </option>
              ))}
            </select>
            <Badge tone={wsConnected ? "success" : "warn"} className="hidden sm:inline-flex">
              {wsConnected ? "Live" : "Reconnecting"}
            </Badge>
          </div>
        </header>

        <div
          className="glass-panel relative mt-3 flex min-h-0 flex-1 flex-col overflow-hidden rounded-[30px]"
          onDragEnter={(e) => {
            if (!selectedId || !e.dataTransfer?.types?.includes("Files")) return;
            e.preventDefault();
            dragDepthRef.current += 1;
            setIsDragging(true);
          }}
          onDragOver={(e) => {
            if (!selectedId || !e.dataTransfer?.types?.includes("Files")) return;
            e.preventDefault();
          }}
          onDragLeave={(e) => {
            if (!selectedId || !e.dataTransfer?.types?.includes("Files")) return;
            e.preventDefault();
            dragDepthRef.current = Math.max(0, dragDepthRef.current - 1);
            if (dragDepthRef.current === 0) setIsDragging(false);
          }}
          onDrop={(e) => {
            e.preventDefault();
            dragDepthRef.current = 0;
            setIsDragging(false);
            if (selectedId && e.dataTransfer?.files?.length) {
              void uploadFiles(e.dataTransfer.files);
            }
          }}
        >
          {isDragging && (
            <div className="pointer-events-none absolute inset-3 z-40 flex flex-col items-center justify-center gap-2 rounded-[24px] border-2 border-dashed border-accent bg-surface/85 backdrop-blur-md">
              <span className="flex h-12 w-12 items-center justify-center rounded-2xl bg-accent-soft text-accent">
                <Upload className="h-6 w-6" />
              </span>
              <p className="text-sm font-semibold text-ink">Drop files to share in this channel</p>
              <p className="text-xs text-muted">Images, PDF, DOCX, Excel, CSV, PPTX, or any file (max 15 MB)</p>
            </div>
          )}
          <div className="chat-surface scroll-area flex-1 overflow-y-auto px-3 py-5 sm:px-6 sm:py-7">
            <div className="mx-auto max-w-3xl space-y-5">
              {!selectedId ? (
                <div className="flex min-h-[360px] flex-col items-center justify-center gap-2 text-center">
                  <span className="liquid-orb orb-halo h-16 w-16">
                    <Users className="h-6 w-6" />
                  </span>
                  <p className="mt-3 text-sm font-semibold text-ink">Choose a channel to start</p>
                  <p className="max-w-xs text-xs leading-relaxed text-muted">
                    Care-team messages stay organized by channel, with attachments and live delivery.
                  </p>
                </div>
              ) : messages.length === 0 && !messagesQuery.isLoading ? (
                <div className="flex min-h-[360px] flex-col items-center justify-center gap-2 text-center">
                  <span className="starter-icon flex h-12 w-12 items-center justify-center rounded-[16px]">
                    <MessageSquare className="h-5 w-5" />
                  </span>
                  <p className="mt-2 text-sm font-semibold text-ink">No messages in this channel yet</p>
                  <p className="max-w-xs text-xs leading-relaxed text-muted">
                    Share a handoff note, a query, or a file with your team.
                  </p>
                </div>
              ) : (
                messages.map((m: any) => {
                  const mine = m.sender_id === user?.id;
                  return (
                    <div key={m.id} className={`flex flex-col ${mine ? "items-end" : "items-start"}`}>
                      <div className={`mb-1 flex items-center gap-2 px-1 text-[10.5px] text-subtle ${mine ? "flex-row-reverse" : ""}`}>
                        <span className="font-semibold text-muted">{mine ? "You" : m.sender_name}</span>
                        <span>{formatTimeShort(m.created_at)}</span>
                      </div>
                      {mine ? (
                        <div className="msg-in-right user-bubble max-w-[86%] whitespace-pre-wrap rounded-[22px] rounded-br-[8px] px-4 py-2.5 text-[14px] leading-relaxed sm:max-w-[76%]">
                          <span className="relative z-10">{m.content}</span>
                        </div>
                      ) : (
                        <div className="msg-in glass-soft max-w-[88%] whitespace-pre-wrap rounded-[22px] rounded-tl-[8px] px-4 py-2.5 text-[14px] leading-relaxed text-ink sm:max-w-[76%]">
                          <div>{m.content}</div>
                        </div>
                      )}
                      {m.message_type === "file" && m.metadata?.attachment_id && (
                        <div className="mt-1.5">
                          <MessageAttachmentList
                            align={mine ? "end" : "start"}
                            items={[
                              {
                                id: m.metadata.attachment_id,
                                original_name: m.metadata.original_name || "file",
                                mime_type: m.metadata.mime_type || "",
                                size_bytes: Number(m.metadata.size_bytes || 0),
                                is_image:
                                  typeof m.metadata.is_image === "boolean"
                                    ? m.metadata.is_image
                                    : isPreviewableImage(m.metadata.mime_type, m.metadata.original_name),
                                download_url: `/api/v1/attachments/${m.metadata.attachment_id}/download`,
                              },
                            ]}
                          />
                        </div>
                      )}
                    </div>
                  );
                })
              )}
              {typingUser && (
                <div className="fade-enter flex items-center gap-2 px-1 text-xs italic text-subtle">
                  <span className="typing-dots text-accent" aria-hidden="true">
                    <span className="typing-dot" />
                    <span className="typing-dot" style={{ animationDelay: "160ms" }} />
                    <span className="typing-dot" style={{ animationDelay: "320ms" }} />
                  </span>
                  {typingUser} is typing...
                </div>
              )}
              <div ref={bottomRef} className="h-px w-full" />
            </div>
          </div>

          <form onSubmit={sendMessage} className="shrink-0 px-3 pb-3 pt-1 sm:px-5 sm:pb-5 sm:pt-2">
            {uploadError && (
              <div className="mx-auto mb-2 flex max-w-3xl items-center justify-between gap-2 rounded-[14px] border border-red-400/35 bg-red-500/10 px-3 py-1.5 text-xs text-red-600 dark:text-red-300">
                <span>{uploadError}</span>
                <button type="button" onClick={() => setUploadError(null)} aria-label="Dismiss error">
                  <X className="h-3.5 w-3.5" />
                </button>
              </div>
            )}
            <div className="composer-glass mx-auto flex max-w-3xl items-center gap-1.5 rounded-[24px] p-2 sm:p-2.5">
              <input
                ref={fileRef}
                type="file"
                multiple
                hidden
                onChange={(e) => {
                  if (e.target.files?.length) void uploadFiles(e.target.files);
                  e.target.value = "";
                }}
              />
              <button
                type="button"
                onClick={() => fileRef.current?.click()}
                aria-label="Attach files"
                title="Attach images, PDF, DOCX, Excel, or any file (max 15 MB)"
                disabled={!selectedId || isUploading}
                className="glass-chip icon-button flex h-10 w-10 shrink-0 items-center justify-center rounded-[15px] text-muted hover:text-accent disabled:opacity-40"
              >
                {isUploading ? <Loader2 className="h-4 w-4 animate-spin text-accent" /> : <Paperclip className="h-4 w-4" />}
              </button>
              <Input
                value={draft}
                onChange={(e) => {
                  setDraft(e.target.value);
                  if (selectedId) socketRef.current?.sendTyping(selectedId);
                }}
                onPaste={(e) => {
                  const files = Array.from(e.clipboardData?.files || []);
                  if (selectedId && files.length > 0) {
                    e.preventDefault();
                    void uploadFiles(files);
                  }
                }}
                placeholder={selectedId ? "Message your care team or drop any file..." : "Choose a channel first"}
                className="h-10 flex-1 border-transparent bg-transparent px-2 shadow-none focus:border-transparent focus:bg-transparent focus:ring-0"
              />
              <button
                type="submit"
                disabled={!selectedId || !draft.trim()}
                aria-label="Send message"
                className="send-button icon-button flex h-10 w-10 shrink-0 items-center justify-center rounded-[15px]"
              >
                <Send className="h-4 w-4" />
              </button>
            </div>
          </form>
        </div>
      </section>
    </div>
  );
}
