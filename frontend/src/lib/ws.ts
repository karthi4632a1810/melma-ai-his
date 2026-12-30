import { apiFetch } from "./api";

export interface WsPacket {
  event: string;
  conversation_id?: string;
  payload: any;
  timestamp: string;
}

export class ChatSocketClient {
  private ws: WebSocket | null = null;
  private retryTimer: number | null = null;
  private manualClose = false;
  private onPacket: (pkt: WsPacket) => void;
  private onStatus: (connected: boolean) => void;

  constructor(
    onPacket: (pkt: WsPacket) => void,
    onStatus: (connected: boolean) => void
  ) {
    this.onPacket = onPacket;
    this.onStatus = onStatus;
  }

  async connect() {
    this.manualClose = false;
    this.cleanup();
    let ticket: string;
    try {
      const res = await apiFetch<{ ticket: string }>("/api/v1/auth/ws-ticket", {
        method: "POST",
      });
      ticket = res.ticket;
    } catch {
      this.onStatus(false);
      if (!this.manualClose) {
        this.retryTimer = window.setTimeout(() => void this.connect(), 4000);
      }
      return;
    }
    if (this.manualClose) return;

    const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
    const url = `${proto}//${window.location.host}/ws?ticket=${encodeURIComponent(ticket)}`;
    const ws = new WebSocket(url);
    this.ws = ws;

    ws.onopen = () => this.onStatus(true);
    ws.onmessage = (e) => {
      try {
        const pkt = JSON.parse(e.data) as WsPacket;
        this.onPacket(pkt);
      } catch {
        // ignore non-JSON frame
      }
    };
    ws.onclose = () => {
      this.onStatus(false);
      if (!this.manualClose) {
        this.retryTimer = window.setTimeout(() => void this.connect(), 3000);
      }
    };
    ws.onerror = () => ws.close();
  }

  sendTyping(conversationId: string) {
    if (this.ws?.readyState === WebSocket.OPEN) {
      this.ws.send(JSON.stringify({ event: "typing", conversation_id: conversationId }));
    }
  }

  close() {
    this.manualClose = true;
    this.cleanup();
  }

  private cleanup() {
    if (this.retryTimer !== null) {
      window.clearTimeout(this.retryTimer);
      this.retryTimer = null;
    }
    if (this.ws) {
      this.ws.close();
      this.ws = null;
    }
  }
}
