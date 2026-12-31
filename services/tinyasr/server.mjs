import http from "node:http";
import fs from "node:fs";
import fsp from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import zlib from "node:zlib";
import { spawn } from "node:child_process";
import { performance } from "node:perf_hooks";

const PORT = Number(process.env.PORT || 8090);
const TINYASR_DIR = process.env.TINYASR_DIR || "/tinyasr";
const MODEL_FILE = process.env.TINYASR_MODEL || "ta-te-kn-ml.tzf.gz";
const DEFAULT_LANG = (process.env.TINYASR_DEFAULT_LANG || "ta").trim();
const DEFAULT_BEAM = Math.max(1, Math.min(8, Number(process.env.TINYASR_BEAM || 4)));
const MAX_BYTES = 25 * 1024 * 1024;
const SAMPLE_RATE = 16000;

const decoder = new TextDecoder("utf-8");
const encoder = new TextEncoder();

function readFileGunzip(filePath) {
  const raw = fs.readFileSync(filePath);
  if (raw.length >= 2 && raw[0] === 0x1f && raw[1] === 0x8b) {
    return new Uint8Array(zlib.gunzipSync(raw));
  }
  return new Uint8Array(raw);
}

function normalizeLang(raw) {
  const s = String(raw || "").trim().toLowerCase();
  if (!s || s === "auto") return "";
  if (s.startsWith("ta")) return "ta";
  if (s.startsWith("te")) return "te";
  if (s.startsWith("kn")) return "kn";
  if (s.startsWith("ml")) return "ml";
  return "";
}

function createEngine() {
  const t0 = performance.now();
  const relaxedPath = path.join(TINYASR_DIR, "web", "tinyasr-relaxed.wasm");
  const basePath = path.join(TINYASR_DIR, "web", "tinyasr.wasm");
  const wasmPath =
    fs.existsSync(relaxedPath) && WebAssembly.validate(fs.readFileSync(relaxedPath))
      ? relaxedPath
      : basePath;

  const wasmBytes = fs.readFileSync(wasmPath);
  const mod = new WebAssembly.Module(wasmBytes);
  const inst = new WebAssembly.Instance(mod, {
    env: { now: () => performance.now() / 1000 },
  });
  const x = inst.exports;
  const mem = () => new Uint8Array(x.memory.buffer);
  const put = (u8) => {
    const p = x.tinyasr_alloc(u8.length);
    mem().set(u8, p);
    return [p, u8.length];
  };
  const free = ([p, n]) => x.tinyasr_dealloc(p, n);
  const cstr = (s) => put(encoder.encode(s + "\0"));
  const readStr = (p) => {
    if (!p) return null;
    const m = mem();
    let e = p;
    while (m[e]) e++;
    return decoder.decode(m.subarray(p, e));
  };
  const withPcm = (f32, fn) => {
    const p = x.tinyasr_alloc(f32.length * 4);
    new Float32Array(x.memory.buffer, p, f32.length).set(f32);
    try {
      return fn(p);
    } finally {
      x.tinyasr_dealloc(p, f32.length * 4);
    }
  };

  const vad = readFileGunzip(path.join(TINYASR_DIR, "models", "silero_vad.onnx.gz"));
  const paraPath = path.join(TINYASR_DIR, "models", "tinypar.tpar.gz");
  const para = fs.existsSync(paraPath) ? readFileGunzip(paraPath) : null;
  const modelBytes = readFileGunzip(path.join(TINYASR_DIR, "models", MODEL_FILE));

  const mPair = put(modelBytes);
  const vPair = put(vad);
  const errPtr = x.tinyasr_alloc(256);
  mem()[errPtr] = 0;
  const handle = x.tinyasr_load(mPair[0], mPair[1], vPair[0], vPair[1], errPtr, 256);
  free(mPair);
  free(vPair);
  const loadErr = readStr(errPtr);
  x.tinyasr_dealloc(errPtr, 256);
  if (!handle) {
    throw new Error(loadErr || `Failed to load tinyasr model ${MODEL_FILE}`);
  }

  if (para) {
    const pPair = put(para);
    const pe = x.tinyasr_alloc(256);
    x.tinyasr_set_para(handle, pPair[0], pPair[1], pe, 256);
    free(pPair);
    x.tinyasr_dealloc(pe, 256);
  }

  const loadedMs = Math.round(performance.now() - t0);

  function frameDb(seg, winMs = 30) {
    const win = Math.max(1, Math.round((SAMPLE_RATE * winMs) / 1000));
    const nf = Math.floor(seg.length / win);
    if (nf === 0) return { win, nf: 0, db: [], floor: -90 };
    const db = new Float32Array(nf);
    for (let i = 0; i < nf; i++) {
      let sum = 0;
      const off = i * win;
      for (let j = 0; j < win; j++) {
        const v = seg[off + j];
        sum += v * v;
      }
      db[i] = 10 * Math.log10(sum / win + 1e-12);
    }
    const sorted = Array.from(db).sort((a, b) => a - b);
    const floor = sorted[Math.floor(nf * 0.1)] ?? -90;
    return { win, nf, db, floor };
  }

  function activeSpeechSec(seg, startSec, endSec) {
    const s = Math.max(0, Math.floor(startSec * SAMPLE_RATE));
    const e = Math.min(seg.length, Math.ceil(endSec * SAMPLE_RATE));
    if (e - s < 480) return 0;
    const { nf, db, floor } = frameDb(seg.subarray(s, e), 30);
    const thr = Math.max(floor + 10, -45);
    let active = 0;
    for (let i = 0; i < nf; i++) if (db[i] > thr) active++;
    return active * 0.03;
  }

  function runOnce(seg, lang, beam) {
    const lPair = cstr(lang || "");
    const ePtr = x.tinyasr_alloc(512);
    mem()[ePtr] = 0;
    const f = x.tinyasr_file_new(handle, lPair[0], beam, ePtr, 512);
    const errTxt = readStr(ePtr);
    free(lPair);
    x.tinyasr_dealloc(ePtr, 512);
    if (!f) throw new Error(errTxt || "tinyasr_file_new failed");

    const words = [];
    const drain = () => {
      for (let r; (r = x.tinyasr_file_next(f)); ) {
        const raw = readStr(r);
        if (raw) words.push(...JSON.parse(raw));
      }
    };
    try {
      for (let off = 0; off < seg.length; off += 80000) {
        const ch = seg.subarray(off, Math.min(off + 80000, seg.length));
        withPcm(ch, (p) => x.tinyasr_file_push(f, p, ch.length));
        drain();
      }
      x.tinyasr_file_finish(f);
      drain();
    } finally {
      x.tinyasr_file_free(f);
    }
    return words;
  }

  function splitOnSilence(audio, minLenSec = 5, maxLenSec = 12, winMs = 30) {
    const { win, nf, db, floor } = frameDb(audio, winMs);
    if (nf === 0 || audio.length <= maxLenSec * SAMPLE_RATE) {
      return [{ start: 0, end: audio.length }];
    }
    const silThr = Math.min(-32, Math.max(floor + 10, -50));
    const minSilFrames = Math.max(4, Math.round(200 / winMs));
    const maxF = Math.round((maxLenSec * SAMPLE_RATE) / win);
    const minF = Math.round((minLenSec * SAMPLE_RATE) / win);
    const chunks = [];
    let cur = 0;
    while (cur < nf) {
      if (nf - cur <= maxF) {
        chunks.push({ start: cur * win, end: audio.length });
        break;
      }
      let bestIdx = -1;
      let bestScore = -1e9;
      let runStart = -1;
      const searchEnd = Math.min(nf, cur + maxF);
      for (let f = cur + minF; f <= searchEnd; f++) {
        const isSil = f < searchEnd && db[f] < silThr;
        if (isSil && runStart === -1) runStart = f;
        else if (!isSil && runStart !== -1) {
          const runLen = f - runStart;
          if (runLen >= minSilFrames) {
            const mid = Math.floor((runStart + f) / 2);
            const score = runLen * 1.5 + (mid - cur) * 0.05;
            if (score > bestScore) {
              bestScore = score;
              bestIdx = mid;
            }
          }
          runStart = -1;
        }
      }
      if (bestIdx === -1) {
        let minDb = 1e9;
        for (let f = cur + minF; f < searchEnd; f++) {
          if (db[f] < minDb) {
            minDb = db[f];
            bestIdx = f;
          }
        }
      }
      if (bestIdx <= cur) {
        bestIdx = Math.min(nf, cur + maxF);
      }
      chunks.push({ start: cur * win, end: bestIdx * win });
      cur = bestIdx;
    }
    return chunks;
  }

  function shiftWords(raw, offsetSec) {
    return raw.map((w) => ({
      ...w,
      start: typeof w.start === "number" ? w.start + offsetSec : w.start,
      end: typeof w.end === "number" ? w.end + offsetSec : w.end,
    }));
  }

  function transcribeSegment(seg, lang, beam, offsetSec = 0, depth = 0) {
    const durSec = seg.length / SAMPLE_RATE;
    const raw = runOnce(seg, lang, beam);
    if (depth >= 2 || durSec < 3.5) {
      return shiftWords(raw, offsetSec);
    }

    // If tinyasr returned zero words for a long active-speech segment, split it smaller and retry.
    if (!raw.length) {
      if (durSec > 6.0 && activeSpeechSec(seg, 0, durSec) >= 1.5) {
        const subChunks = splitOnSilence(seg, 2.5, Math.min(6, Math.max(3, durSec / 2)), 30);
        if (subChunks.length > 1) {
          const recovered = [];
          for (const sc of subChunks) {
            recovered.push(
              ...transcribeSegment(
                seg.subarray(sc.start, sc.end),
                lang,
                beam,
                offsetSec + sc.start / SAMPLE_RATE,
                depth + 1
              )
            );
          }
          return recovered;
        }
        const mid = Math.floor(seg.length / 2);
        return [
          ...transcribeSegment(seg.subarray(0, mid), lang, beam, offsetSec, depth + 1),
          ...transcribeSegment(seg.subarray(mid), lang, beam, offsetSec + mid / SAMPLE_RATE, depth + 1),
        ];
      }
      return [];
    }

    const gaps = [];
    let prev = 0;
    for (let i = 0; i <= raw.length; i++) {
      const next = i < raw.length && typeof raw[i].start === "number" ? raw[i].start : durSec;
      if (next - prev >= 2.5 && activeSpeechSec(seg, prev, next) >= 1.5) {
        gaps.push({ insertAt: i, startSec: prev, endSec: next });
      }
      if (i < raw.length && typeof raw[i].end === "number" && raw[i].end > prev) prev = raw[i].end;
    }
    const shifted = shiftWords(raw, offsetSec);
    if (!gaps.length) return shifted;

    const merged = [];
    let cursor = 0;
    for (const g of gaps) {
      merged.push(...shifted.slice(cursor, g.insertAt));
      const s = Math.max(0, Math.floor(Math.max(0, g.startSec - 0.1) * SAMPLE_RATE));
      const e = Math.min(seg.length, Math.ceil(Math.min(durSec, g.endSec + 0.1) * SAMPLE_RATE));
      if (e - s > 8000) {
        const gapSeg = seg.subarray(s, e);
        const gapBase = offsetSec + s / SAMPLE_RATE;
        // Split oversized gaps so we never feed > 12s into tinyasr_file_push again.
        const gapChunks = splitOnSilence(gapSeg, 3, 8, 30);
        for (const gc of gapChunks) {
          merged.push(
            ...transcribeSegment(
              gapSeg.subarray(gc.start, gc.end),
              lang,
              beam,
              gapBase + gc.start / SAMPLE_RATE,
              depth + 1
            )
          );
        }
      }
      cursor = g.insertAt;
    }
    merged.push(...shifted.slice(cursor));
    return merged;
  }

  function joinWords(words) {
    let out = "";
    for (let i = 0; i < words.length; i++) {
      const w = words[i];
      if (!w || typeof w.text !== "string") continue;
      if (w.text === "\n" || w.text === "\n\n") {
        out += w.text;
        continue;
      }
      if (out.length > 0 && !out.endsWith("\n") && !w.join) {
        out += " ";
      }
      out += w.text;
    }
    // Clean stray chunk-boundary trailing quote artifacts emitted by tinyasr (e.g. "இல்லை.'").
    return out.replace(/([.!?])'(?=\s|$)/g, "$1").trim();
  }

  return {
    wasmFile: path.basename(wasmPath),
    loadedMs,
    transcribe(f32Pcm, lang, beam) {
      const s0 = performance.now();
      // Split at natural pauses into <= 12s chunks to avoid tinyasr's bug where ~20s+ audio drops middle speech.
      const chunks = splitOnSilence(f32Pcm, 5, 12, 30);
      const words = [];
      const segments = [];
      for (const c of chunks) {
        const offsetSec = c.start / SAMPLE_RATE;
        const ws = transcribeSegment(f32Pcm.subarray(c.start, c.end), lang, beam, offsetSec, 0);
        words.push(...ws);
        const segText = joinWords(ws);
        segments.push({
          start_sec: +offsetSec.toFixed(2),
          end_sec: +(c.end / SAMPLE_RATE).toFixed(2),
          word_count: ws.filter((w) => w.text && w.text.trim()).length,
          text: segText,
        });
      }
      const text = joinWords(words);
      const latencyMs = Math.round(performance.now() - s0);
      return { text, words, chunks: chunks.length, segments, latencyMs };
    },
  };
}

async function decodeToPcm16k(inputBytes, extHint = "bin") {
  const tmpDir = await fsp.mkdtemp(path.join(os.tmpdir(), "tinyasr-"));
  const safeExt = extHint.replace(/[^a-z0-9]/gi, "").slice(0, 8) || "bin";
  const inPath = path.join(tmpDir, `in.${safeExt}`);
  const outPath = path.join(tmpDir, "out.f32");
  try {
    await fsp.writeFile(inPath, inputBytes);
    await new Promise((resolve, reject) => {
      const proc = spawn("ffmpeg", [
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-i",
        inPath,
        "-vn",
        "-ac",
        "1",
        "-ar",
        String(SAMPLE_RATE),
        "-f",
        "f32le",
        outPath,
      ]);
      let stderr = "";
      proc.stderr.on("data", (d) => (stderr += d.toString()));
      const timer = setTimeout(() => {
        proc.kill("SIGKILL");
        reject(new Error("ffmpeg audio decode timed out"));
      }, 60000);
      proc.on("error", (err) => {
        clearTimeout(timer);
        reject(err);
      });
      proc.on("close", (code) => {
        clearTimeout(timer);
        if (code !== 0) reject(new Error(`ffmpeg exited ${code}: ${stderr.slice(0, 240)}`));
        else resolve();
      });
    });
    const raw = await fsp.readFile(outPath);
    const len = Math.floor(raw.byteLength / 4);
    if (len === 0) throw new Error("No audio samples decoded from file.");
    const copy = new Uint8Array(len * 4);
    copy.set(raw.subarray(0, len * 4));
    return new Float32Array(copy.buffer);
  } finally {
    await fsp.rm(tmpDir, { recursive: true, force: true }).catch(() => {});
  }
}

function parseMultipart(buf, contentType) {
  const m = /boundary=(?:"([^"]+)"|([^;\s]+))/i.exec(contentType || "");
  if (!m) return null;
  const boundary = Buffer.from("--" + (m[1] || m[2]));
  const result = { file: null, filename: "audio.bin", fields: {} };
  let start = buf.indexOf(boundary);
  while (start !== -1) {
    start += boundary.length;
    if (buf[start] === 0x2d && buf[start + 1] === 0x2d) break;
    if (buf[start] === 0x0d && buf[start + 1] === 0x0a) start += 2;
    const next = buf.indexOf(boundary, start);
    if (next === -1) break;
    let part = buf.subarray(start, next);
    if (part.length >= 2 && part[part.length - 2] === 0x0d && part[part.length - 1] === 0x0a) {
      part = part.subarray(0, part.length - 2);
    }
    const hdrEnd = part.indexOf(Buffer.from("\r\n\r\n"));
    if (hdrEnd !== -1) {
      const hdr = part.subarray(0, hdrEnd).toString("utf8");
      const body = part.subarray(hdrEnd + 4);
      const nameM = /name="([^"]+)"/i.exec(hdr);
      const fnM = /filename="([^"]+)"/i.exec(hdr);
      const name = nameM ? nameM[1] : "";
      if (fnM && name === "file") {
        result.file = body;
        result.filename = fnM[1];
      } else if (name) {
        result.fields[name] = body.toString("utf8").trim();
      }
    }
    start = next;
  }
  return result;
}

function readBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on("data", (chunk) => {
      total += chunk.length;
      if (total > MAX_BYTES) {
        reject(new Error("Audio file exceeds 25 MB limit."));
        req.destroy();
        return;
      }
      chunks.push(chunk);
    });
    req.on("end", () => resolve(Buffer.concat(chunks)));
    req.on("error", reject);
  });
}

function sendJson(res, status, obj) {
  const data = JSON.stringify(obj);
  res.writeHead(status, {
    "Content-Type": "application/json; charset=utf-8",
    "Content-Length": Buffer.byteLength(data),
  });
  res.end(data);
}

const engine = createEngine();
console.log(
  `[tinyasr] loaded ${MODEL_FILE} via ${engine.wasmFile} in ${engine.loadedMs}ms (default_lang=${DEFAULT_LANG || "auto"}, beam=${DEFAULT_BEAM})`
);

// Serialize WASM inference safely (single shared linear memory).
let queue = Promise.resolve();

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url || "/", `http://${req.headers.host || "localhost"}`);
  if (req.method === "GET" && url.pathname === "/health") {
    return sendJson(res, 200, {
      status: "ok",
      engine: "tinyasr-wasm",
      wasm: engine.wasmFile,
      model: MODEL_FILE,
      languages: ["ta", "te", "kn", "ml"],
      default_lang: DEFAULT_LANG,
      loaded_ms: engine.loadedMs,
    });
  }

  if (req.method === "POST" && (url.pathname === "/transcribe" || url.pathname === "/audio/transcriptions")) {
    try {
      const body = await readBody(req);
      const ctype = String(req.headers["content-type"] || "");
      let audioBytes = body;
      let filename = url.searchParams.get("filename") || "audio.mp3";
      let langRaw = url.searchParams.get("lang") || url.searchParams.get("language") || "";
      let beamRaw = url.searchParams.get("beam") || "";

      if (ctype.toLowerCase().includes("multipart/form-data")) {
        const parsed = parseMultipart(body, ctype);
        if (!parsed || !parsed.file || parsed.file.length === 0) {
          return sendJson(res, 400, { error: "Missing 'file' field in multipart upload." });
        }
        audioBytes = parsed.file;
        filename = parsed.filename || filename;
        langRaw = langRaw || parsed.fields.language || parsed.fields.lang || parsed.fields.language_code || "";
        beamRaw = beamRaw || parsed.fields.beam || "";
      }

      if (!audioBytes || audioBytes.length === 0) {
        return sendJson(res, 400, { error: "Audio payload is empty." });
      }

      const lang = langRaw ? normalizeLang(langRaw) : normalizeLang(DEFAULT_LANG);
      const beam = beamRaw ? Math.max(1, Math.min(8, Number(beamRaw) || DEFAULT_BEAM)) : DEFAULT_BEAM;
      const ext = path.extname(filename).replace(".", "") || "mp3";

      const pcm = await decodeToPcm16k(audioBytes, ext);
      const durationSec = +(pcm.length / SAMPLE_RATE).toFixed(2);

      const job = queue.then(() => engine.transcribe(pcm, lang, beam));
      queue = job.catch(() => {});
      const { text, words, chunks, segments, latencyMs } = await job;

      return sendJson(res, 200, {
        provider: "tinyasr",
        model: MODEL_FILE.replace(/\.tzf\.gz$/, ""),
        language: lang || "auto",
        beam,
        duration_sec: durationSec,
        chunks,
        latency_ms: latencyMs,
        rtf: durationSec > 0 ? +(latencyMs / 1000 / durationSec).toFixed(3) : 0,
        text,
        transcript: text,
        word_count: words.filter((w) => w.text && w.text.trim()).length,
        segments,
      });
    } catch (err) {
      return sendJson(res, 500, { error: err?.message || "tinyasr transcription failed." });
    }
  }

  return sendJson(res, 404, { error: "Not found" });
});

server.listen(PORT, "0.0.0.0", () => {
  console.log(`[tinyasr] listening on http://0.0.0.0:${PORT}`);
});
