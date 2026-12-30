// XSS-safe Markdown renderer built strictly with DOM APIs (no innerHTML).

const SAFE_PROTOCOLS = new Set(["http:", "https:", "mailto:"]);

function safeHref(raw) {
  const trimmed = String(raw || "").trim();
  if (!trimmed) return null;
  if (trimmed.startsWith("#")) return trimmed;
  try {
    const parsed = new URL(trimmed, window.location.origin);
    if (!SAFE_PROTOCOLS.has(parsed.protocol)) return null;
    if (trimmed.startsWith("/") && !trimmed.startsWith("//")) return trimmed;
    return parsed.href;
  } catch {
    return null;
  }
}

const TOKEN_PATTERNS = {
  js: /(\/\/[^\n]*|\/\*[\s\S]*?\*\/)|('(?:\\.|[^'\\])*'|"(?:\\.|[^"\\])*"|`(?:\\.|[^`\\])*`)|\b(const|let|var|function|return|async|await|if|else|for|while|switch|case|break|continue|class|new|import|export|from|default|try|catch|finally|throw|typeof|instanceof|in|of|true|false|null|undefined|this)\b|\b(\d+(?:\.\d+)?)\b/g,
  py: /(#[^\n]*)|("""[\s\S]*?"""|'''[\s\S]*?'''|'(?:\\.|[^'\\])*'|"(?:\\.|[^"\\])*")|\b(def|class|return|if|elif|else|for|while|in|not|and|or|is|None|True|False|import|from|as|try|except|finally|raise|with|async|await|pass|break|continue|lambda|yield|self)\b|\b(\d+(?:\.\d+)?)\b/g,
  shell: /(#[^\n]*)|('[^']*'|"(?:\\.|[^"\\])*")|\b(export|local|if|then|else|fi|for|do|done|case|esac|while|in|return|exit|echo|cd|ls|rm|mkdir|cp|mv|cat|grep|sed|awk|curl|node|npm|python3?|git|pip)\b|\$(\{?[A-Za-z_][A-Za-z0-9_]*\}?)/g,
  json: /("(?:\\.|[^"\\])*")(?=\s*:)|("(?:\\.|[^"\\])*")|\b(true|false|null)\b|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)/g,
  sql: /(--[^\n]*)|('(?:''|[^'])*')|\b(SELECT|FROM|WHERE|INSERT|INTO|VALUES|UPDATE|SET|DELETE|CREATE|TABLE|DROP|ALTER|INDEX|JOIN|LEFT|RIGHT|INNER|OUTER|ON|AS|AND|OR|NOT|NULL|IS|ORDER|BY|GROUP|HAVING|LIMIT|OFFSET|DISTINCT|UNION|ALL|CASE|WHEN|THEN|ELSE|END|PRIMARY|KEY|FOREIGN|REFERENCES|COUNT|SUM|AVG|MIN|MAX)\b|\b(\d+(?:\.\d+)?)\b/gi,
};

const LANG_ALIASES = {
  js: "js",
  javascript: "js",
  mjs: "js",
  cjs: "js",
  ts: "js",
  typescript: "js",
  jsx: "js",
  tsx: "js",
  java: "js",
  c: "js",
  cpp: "js",
  go: "js",
  rust: "js",
  rs: "js",
  css: "js",
  py: "py",
  python: "py",
  sh: "shell",
  bash: "shell",
  zsh: "shell",
  shell: "shell",
  console: "shell",
  json: "json",
  sql: "sql",
  postgres: "sql",
  postgresql: "sql",
  sqlite: "sql",
};

function appendHighlightedCode(codeEl, code, lang) {
  const canonical = LANG_ALIASES[String(lang || "").toLowerCase()];
  if (!canonical || code.length > 25000) {
    codeEl.textContent = code;
    return;
  }

  const base = TOKEN_PATTERNS[canonical];
  const regex = new RegExp(base.source, base.flags);
  let lastIndex = 0;
  let match;

  while ((match = regex.exec(code)) !== null) {
    if (match.index > lastIndex) {
      codeEl.append(document.createTextNode(code.slice(lastIndex, match.index)));
    }
    const text = match[0];
    const span = document.createElement("span");
    if (canonical === "json") {
      if (match[1]) span.className = "tok-prop";
      else if (match[2]) span.className = "tok-str";
      else if (match[3]) span.className = "tok-kw";
      else span.className = "tok-num";
    } else {
      if (match[1]) span.className = "tok-com";
      else if (match[2]) span.className = "tok-str";
      else if (match[3]) span.className = "tok-kw";
      else span.className = "tok-num";
    }
    span.textContent = text;
    codeEl.append(span);
    lastIndex = match.index + text.length;
    if (text.length === 0) regex.lastIndex++;
  }

  if (lastIndex < code.length) {
    codeEl.append(document.createTextNode(code.slice(lastIndex)));
  }
}

function createCodeBlock(code, lang, isStreaming) {
  const wrapper = document.createElement("div");
  wrapper.className = "md-code-block";

  const header = document.createElement("div");
  header.className = "md-code-header";

  const langLabel = document.createElement("span");
  langLabel.className = "md-code-lang";
  langLabel.textContent = lang ? lang.toLowerCase() : "text";

  const copyBtn = document.createElement("button");
  copyBtn.type = "button";
  copyBtn.className = "md-code-copy";
  copyBtn.textContent = "Copy";
  copyBtn.setAttribute("aria-label", "Copy code");
  copyBtn.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(code);
      copyBtn.textContent = "Copied";
      copyBtn.dataset.copied = "true";
      window.setTimeout(() => {
        copyBtn.textContent = "Copy";
        delete copyBtn.dataset.copied;
      }, 1600);
    } catch {
      copyBtn.textContent = "Failed";
      window.setTimeout(() => {
        copyBtn.textContent = "Copy";
      }, 1600);
    }
  });

  header.append(langLabel, copyBtn);

  const pre = document.createElement("pre");
  const codeEl = document.createElement("code");
  if (lang) codeEl.className = `language-${lang.toLowerCase()}`;
  if (isStreaming) {
    codeEl.textContent = code;
  } else {
    appendHighlightedCode(codeEl, code, lang);
  }
  pre.append(codeEl);

  wrapper.append(header, pre);
  return wrapper;
}

function appendInline(parent, text) {
  // Ordered inline matcher: inline code, link, bold+italic, bold, italic, strike, bare URL.
  const pattern =
    /(`+)([^`]+?)\1|\[([^\]]+)\]\(([^)\s]+)\)|\*\*\*([^*]+?)\*\*\*|\*\*([^*]+?)\*\*|__([^_]+?)__|\*([^*\n]+?)\*|_([^_\n]+?)_|~~([^~]+?)~~|(https?:\/\/[^\s<)]+)/g;

  let lastIndex = 0;
  let match;

  while ((match = pattern.exec(text)) !== null) {
    if (match.index > lastIndex) {
      parent.append(document.createTextNode(text.slice(lastIndex, match.index)));
    }

    if (match[1]) {
      const code = document.createElement("code");
      code.className = "md-inline-code";
      code.textContent = match[2];
      parent.append(code);
    } else if (match[3] !== undefined) {
      const href = safeHref(match[4]);
      if (href) {
        const a = document.createElement("a");
        a.href = href;
        a.target = "_blank";
        a.rel = "noopener noreferrer";
        appendInline(a, match[3]);
        parent.append(a);
      } else {
        parent.append(document.createTextNode(match[0]));
      }
    } else if (match[5] !== undefined) {
      const strong = document.createElement("strong");
      const em = document.createElement("em");
      appendInline(em, match[5]);
      strong.append(em);
      parent.append(strong);
    } else if (match[6] !== undefined || match[7] !== undefined) {
      const strong = document.createElement("strong");
      appendInline(strong, match[6] ?? match[7]);
      parent.append(strong);
    } else if (match[8] !== undefined || match[9] !== undefined) {
      const em = document.createElement("em");
      appendInline(em, match[8] ?? match[9]);
      parent.append(em);
    } else if (match[10] !== undefined) {
      const del = document.createElement("del");
      appendInline(del, match[10]);
      parent.append(del);
    } else if (match[11] !== undefined) {
      let url = match[11];
      let trailing = "";
      while (/[.,;:!?]$/.test(url)) {
        trailing = url.slice(-1) + trailing;
        url = url.slice(0, -1);
      }
      const href = safeHref(url);
      if (href) {
        const a = document.createElement("a");
        a.href = href;
        a.target = "_blank";
        a.rel = "noopener noreferrer";
        a.textContent = url;
        parent.append(a);
        if (trailing) parent.append(document.createTextNode(trailing));
      } else {
        parent.append(document.createTextNode(match[11]));
      }
    }

    lastIndex = match.index + match[0].length;
  }

  if (lastIndex < text.length) {
    parent.append(document.createTextNode(text.slice(lastIndex)));
  }
}

function splitTableRow(line) {
  let s = line.trim();
  if (s.startsWith("|")) s = s.slice(1);
  if (s.endsWith("|")) s = s.slice(0, -1);
  const cells = [];
  let cur = "";
  for (let i = 0; i < s.length; i++) {
    if (s[i] === "\\" && s[i + 1] === "|") {
      cur += "|";
      i++;
    } else if (s[i] === "|") {
      cells.push(cur.trim());
      cur = "";
    } else {
      cur += s[i];
    }
  }
  cells.push(cur.trim());
  return cells;
}

function isTableSeparator(line) {
  const cells = splitTableRow(line);
  return cells.length > 0 && cells.every((c) => /^:?-{2,}:?$/.test(c));
}

function parseBlocks(container, markdown, isStreaming) {
  const text = String(markdown || "").replace(/\r\n?/g, "\n");
  const lines = text.split("\n");
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];

    // Blank line
    if (!line.trim()) {
      i++;
      continue;
    }

    // Fenced code block (``` or ~~~)
    const fenceMatch = line.match(/^\s{0,3}(`{3,}|~{3,})\s*([A-Za-z0-9_+.-]*)/);
    if (fenceMatch) {
      const fence = fenceMatch[1];
      const fenceChar = fence[0];
      const fenceLen = fence.length;
      const lang = fenceMatch[2] || "";
      const codeLines = [];
      i++;
      const closeRe = new RegExp(`^\\s{0,3}${fenceChar}{${fenceLen},}\\s*$`);
      while (i < lines.length && !closeRe.test(lines[i])) {
        codeLines.push(lines[i]);
        i++;
      }
      if (i < lines.length) i++;
      container.append(createCodeBlock(codeLines.join("\n"), lang, isStreaming));
      continue;
    }

    // Horizontal rule
    if (/^\s{0,3}(?:(\*\s*){3,}|(-\s*){3,}|(_\s*){3,})$/.test(line)) {
      container.append(document.createElement("hr"));
      i++;
      continue;
    }

    // ATX Heading
    const headingMatch = line.match(/^\s{0,3}(#{1,6})\s+(.+?)\s*#*$/);
    if (headingMatch) {
      const level = Math.min(6, headingMatch[1].length);
      const h = document.createElement(`h${level}`);
      appendInline(h, headingMatch[2]);
      container.append(h);
      i++;
      continue;
    }

    // Blockquote
    if (/^\s{0,3}>\s?/.test(line)) {
      const quoteLines = [];
      while (i < lines.length && /^\s{0,3}>\s?/.test(lines[i])) {
        quoteLines.push(lines[i].replace(/^\s{0,3}>\s?/, ""));
        i++;
      }
      const bq = document.createElement("blockquote");
      parseBlocks(bq, quoteLines.join("\n"), isStreaming);
      container.append(bq);
      continue;
    }

    // GFM Table
    if (line.includes("|") && i + 1 < lines.length && isTableSeparator(lines[i + 1])) {
      const headerCells = splitTableRow(line);
      const alignCells = splitTableRow(lines[i + 1]).map((c) => {
        if (c.startsWith(":") && c.endsWith(":")) return "center";
        if (c.endsWith(":")) return "right";
        return "left";
      });
      i += 2;
      const wrap = document.createElement("div");
      wrap.className = "md-table-wrap";
      const table = document.createElement("table");
      const thead = document.createElement("thead");
      const htr = document.createElement("tr");
      headerCells.forEach((cell, idx) => {
        const th = document.createElement("th");
        th.style.textAlign = alignCells[idx] || "left";
        appendInline(th, cell);
        htr.append(th);
      });
      thead.append(htr);
      table.append(thead);

      const tbody = document.createElement("tbody");
      while (i < lines.length && lines[i].trim() && lines[i].includes("|")) {
        const rowCells = splitTableRow(lines[i]);
        const tr = document.createElement("tr");
        for (let c = 0; c < headerCells.length; c++) {
          const td = document.createElement("td");
          td.style.textAlign = alignCells[c] || "left";
          appendInline(td, rowCells[c] ?? "");
          tr.append(td);
        }
        tbody.append(tr);
        i++;
      }
      table.append(tbody);
      wrap.append(table);
      container.append(wrap);
      continue;
    }

    // Unordered or Ordered List
    const listMatch = line.match(/^(\s*)([-*+]|\d+[.)])\s+(.*)$/);
    if (listMatch) {
      const isOrdered = /\d/.test(listMatch[2]);
      const baseIndent = listMatch[1].length;
      const listEl = document.createElement(isOrdered ? "ol" : "ul");
      if (isOrdered) {
        const startNum = parseInt(listMatch[2], 10);
        if (startNum !== 1) listEl.start = startNum;
      }

      while (i < lines.length) {
        const cur = lines[i];
        const m = cur.match(/^(\s*)([-*+]|\d+[.)])\s+(.*)$/);
        if (m && m[1].length === baseIndent && /\d/.test(m[2]) === isOrdered) {
          const li = document.createElement("li");
          const itemParts = [m[3]];
          i++;
          while (i < lines.length) {
            const next = lines[i];
            if (!next.trim()) {
              if (i + 1 < lines.length) {
                const after = lines[i + 1].match(/^(\s*)([-*+]|\d+[.)])\s+/);
                if (after && after[1].length === baseIndent && /\d/.test(after[2]) === isOrdered) {
                  i++;
                  break;
                }
              }
              break;
            }
            const nextList = next.match(/^(\s*)([-*+]|\d+[.)])\s+/);
            if (nextList && nextList[1].length === baseIndent) break;
            if (nextList && nextList[1].length > baseIndent) {
              const subLines = [];
              const subIndent = nextList[1].length;
              while (
                i < lines.length &&
                (!lines[i].trim() || lines[i].match(/^(\s*)/)[1].length >= subIndent)
              ) {
                subLines.push(lines[i].slice(Math.min(subIndent, lines[i].length)));
                i++;
              }
              const inlineDiv = document.createElement("div");
              appendInline(inlineDiv, itemParts.join(" "));
              itemParts.length = 0;
              li.append(inlineDiv);
              parseBlocks(li, subLines.join("\n"), isStreaming);
              continue;
            }
            itemParts.push(next.trim());
            i++;
          }
          if (itemParts.length > 0) {
            const joined = itemParts.join(" ");
            const taskMatch = joined.match(/^\[([ xX])\]\s+(.*)$/);
            if (taskMatch && !isOrdered) {
              const box = document.createElement("input");
              box.type = "checkbox";
              box.disabled = true;
              box.checked = taskMatch[1].toLowerCase() === "x";
              box.className = "md-task-box";
              li.className = "md-task-item";
              li.append(box, document.createTextNode(" "));
              appendInline(li, taskMatch[2]);
            } else {
              appendInline(li, joined);
            }
          }
          listEl.append(li);
        } else {
          break;
        }
      }
      container.append(listEl);
      continue;
    }

    // Paragraph
    const paraLines = [];
    while (i < lines.length) {
      const cur = lines[i];
      if (!cur.trim()) break;
      if (/^\s{0,3}(`{3,}|~{3,})/.test(cur)) break;
      if (/^\s{0,3}#{1,6}\s+/.test(cur)) break;
      if (/^\s{0,3}>\s?/.test(cur)) break;
      if (/^\s{0,3}(?:(\*\s*){3,}|(-\s*){3,}|(_\s*){3,})$/.test(cur)) break;
      if (/^\s{0,3}([-*+]|\d+[.)])\s+/.test(cur)) break;
      if (cur.includes("|") && i + 1 < lines.length && isTableSeparator(lines[i + 1])) break;
      paraLines.push(cur);
      i++;
    }
    const p = document.createElement("p");
    paraLines.forEach((pl, idx) => {
      if (idx > 0) p.append(document.createElement("br"));
      appendInline(p, pl);
    });
    container.append(p);
  }
}

export function renderMarkdown(targetEl, markdown, { streaming = false } = {}) {
  const frag = document.createDocumentFragment();
  parseBlocks(frag, markdown, streaming);
  targetEl.replaceChildren(frag);
}
