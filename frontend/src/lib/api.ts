import { useAppStore } from "../store/appStore";

interface Envelope<T> {
  success: boolean;
  data: T | null;
  error: { code: string; message: string } | null;
  meta: { request_id: string; timestamp: string };
}

export class ApiError extends Error {
  code: string;
  status: number;
  constructor(code: string, message: string, status: number) {
    super(message);
    this.code = code;
    this.status = status;
  }
}

export function readCsrfToken(): string | null {
  const parts = document.cookie ? document.cookie.split(";") : [];
  for (const part of parts) {
    const idx = part.indexOf("=");
    if (idx === -1) continue;
    const k = part.slice(0, idx).trim();
    if (k === "aph_csrf") {
      const v = part.slice(idx + 1).trim();
      return v ? decodeURIComponent(v) : null;
    }
  }
  return null;
}

function attachCsrfHeader(headers: Headers, method: string) {
  const m = method.toUpperCase();
  if (m === "POST" || m === "PUT" || m === "PATCH" || m === "DELETE") {
    const csrf = readCsrfToken();
    if (csrf && !headers.has("X-CSRF-Token")) {
      headers.set("X-CSRF-Token", csrf);
    }
  }
}

export async function apiFetch<T>(
  path: string,
  options: RequestInit = {}
): Promise<T> {
  const headers = new Headers(options.headers || {});
  attachCsrfHeader(headers, options.method || "GET");
  if (!(options.body instanceof FormData) && options.body && !headers.has("Content-Type")) {
    headers.set("Content-Type", "application/json");
  }

  const res = await fetch(path, { ...options, headers, credentials: "include" });
  const text = await res.text();
  let json: Envelope<T> | null = null;
  try {
    json = text ? (JSON.parse(text) as Envelope<T>) : null;
  } catch {
    throw new ApiError("INVALID_RESPONSE", "Server returned malformed JSON.", res.status);
  }

  if (res.status === 401 && !path.includes("/auth/login")) {
    useAppStore.getState().clearSession();
  }

  if (!res.ok || !json || !json.success) {
    throw new ApiError(
      json?.error?.code || `HTTP_${res.status}`,
      json?.error?.message || `Request failed (HTTP ${res.status})`,
      res.status
    );
  }

  return json.data as T;
}

export interface StreamCallbacks {
  onConversation?: (id: string) => void;
  onStatus?: (data: { label: string; step?: string }) => void;
  onToolStart?: (data: { tool_call_id: string; tool_name: string; label: string }) => void;
  onToolEnd?: (data: { tool_call_id: string; tool_name: string; label: string; status: string; duration_ms?: number }) => void;
  onCard?: (card: any) => void;
  onPatientContext?: (ctx: any) => void;
  onFinal?: (data: any) => void;
  onError?: (err: { code: string; message: string }) => void;
}

export async function streamAiChat(
  body: {
    message: string;
    conversation_id?: string | null;
    provider?: string;
    stream: true;
    edit_last_turn?: boolean;
    edit_last_message_id?: string;
    attachment_ids?: string[];
  },
  cb: StreamCallbacks,
  signal?: AbortSignal
): Promise<void> {
  const headers = new Headers({ "Content-Type": "application/json" });
  attachCsrfHeader(headers, "POST");
  const res = await fetch("/api/v1/chat/completions", {
    method: "POST",
    headers,
    credentials: "include",
    body: JSON.stringify(body),
    signal,
  });

  if (!res.ok) {
    const errJson = await res.json().catch(() => null);
    throw new ApiError(
      errJson?.error?.code || `HTTP_${res.status}`,
      errJson?.error?.message || "Failed to contact AI assistant.",
      res.status
    );
  }
  if (!res.body) throw new ApiError("EMPTY_STREAM", "Empty AI stream.", 500);

  const reader = res.body.getReader();
  const decoder = new TextDecoder("utf-8");
  let buffer = "";

  const dispatch = (block: string) => {
    let eventName = "message";
    const dataLines: string[] = [];
    for (const rawLine of block.split("\n")) {
      const line = rawLine.trimEnd();
      if (!line || line.startsWith(":")) continue;
      if (line.startsWith("event:")) eventName = line.slice(6).trim();
      else if (line.startsWith("data:")) dataLines.push(line.slice(5).trimStart());
    }
    if (!dataLines.length) return;
    try {
      const data = JSON.parse(dataLines.join("\n"));
      if (eventName === "conversation") cb.onConversation?.(data.conversation_id);
      else if (eventName === "status") cb.onStatus?.(data);
      else if (eventName === "tool_start") cb.onToolStart?.(data);
      else if (eventName === "tool_end") cb.onToolEnd?.(data);
      else if (eventName === "card") cb.onCard?.(data);
      else if (eventName === "patient_context") cb.onPatientContext?.(data);
      else if (eventName === "final") cb.onFinal?.(data);
      else if (eventName === "error") cb.onError?.(data);
    } catch {
      // ignore malformed chunk
    }
  };

  while (true) {
    const { value, done } = await reader.read();
    if (done) break;
    buffer += decoder.decode(value, { stream: true }).replace(/\r\n/g, "\n");
    let idx: number;
    while ((idx = buffer.indexOf("\n\n")) !== -1) {
      const block = buffer.slice(0, idx);
      buffer = buffer.slice(idx + 2);
      dispatch(block);
    }
  }
  if (buffer.trim()) dispatch(buffer);
}

export interface ExportColumnConfig {
  source: string;
  label?: string;
  date_format?: string;
}

export interface GenerateExportPayload {
  format: "pdf" | "xlsx" | "docx" | "csv" | "json" | "txt" | "xml";
  title?: string;
  conversation_id?: string | null;
  result_numbers?: number[];
  rows?: Record<string, any>[];
  columns?: ExportColumnConfig[];
  date_format?: string;
  include_answers?: boolean;
}

export interface GeneratedExportMeta {
  export_id: string;
  filename: string;
  format: string;
  content_type: string;
  row_count: number;
  size_bytes: number;
  columns: string[];
  preview_rows: Record<string, any>[];
  download_url: string;
  date_format_applied?: string | null;
}

export async function generateCustomExport(payload: GenerateExportPayload): Promise<GeneratedExportMeta> {
  return apiFetch<GeneratedExportMeta>("/api/v1/exports/generate", {
    method: "POST",
    body: JSON.stringify(payload),
  });
}

export async function downloadExportFile(downloadUrl: string, filename: string): Promise<void> {
  const res = await fetch(downloadUrl, { credentials: "include" });
  if (!res.ok) {
    throw new ApiError(`HTTP_${res.status}`, "Download failed or file expired.", res.status);
  }
  const blob = await res.blob();
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 5000);
}
