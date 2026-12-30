import React, { useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { BookOpen, FlaskConical, Trash2, Upload } from "lucide-react";
import { apiFetch } from "../lib/api";
import { useAppStore } from "../store/appStore";
import { Badge, Button, Card, Input } from "../components/ui/primitives";
import { MarkdownView } from "../components/MarkdownView";

export function KnowledgePage() {
  const queryClient = useQueryClient();
  const user = useAppStore((s) => s.user);
  const isAdmin = user?.role === "admin";

  const [title, setTitle] = useState("");
  const [category, setCategory] = useState("hospital_rule");
  const [content, setContent] = useState("");
  const [testQuestion, setTestQuestion] = useState("What is ZPATIENT ID 62 and how should OP counts be reported?");
  const [testResult, setTestResult] = useState<any>(null);
  const [previewQuery, setPreviewQuery] = useState("ZPATIENT IP census creatinine");
  const [notice, setNotice] = useState<string | null>(null);

  const docsQuery = useQuery({
    queryKey: ["knowledge-docs"],
    queryFn: () => apiFetch<any[]>("/api/v1/ai/knowledge"),
  });

  const previewQueryRes = useQuery({
    queryKey: ["prompt-preview", previewQuery],
    queryFn: () =>
      apiFetch<any>(`/api/v1/ai/knowledge/prompt-preview?query=${encodeURIComponent(previewQuery)}`),
    enabled: isAdmin,
  });

  const createDoc = async (e: React.FormEvent) => {
    e.preventDefault();
    setNotice(null);
    await apiFetch("/api/v1/ai/knowledge", {
      method: "POST",
      body: JSON.stringify({ title, category, content }),
    });
    setTitle("");
    setContent("");
    setNotice("Knowledge document added and indexed.");
    queryClient.invalidateQueries({ queryKey: ["knowledge-docs"] });
  };

  const toggleEnabled = async (doc: any) => {
    await apiFetch(`/api/v1/ai/knowledge/${doc.id}`, {
      method: "PATCH",
      body: JSON.stringify({ is_enabled: !doc.is_enabled }),
    });
    queryClient.invalidateQueries({ queryKey: ["knowledge-docs"] });
  };

  const removeDoc = async (id: string) => {
    await apiFetch(`/api/v1/ai/knowledge/${id}`, { method: "DELETE" });
    queryClient.invalidateQueries({ queryKey: ["knowledge-docs"] });
  };

  const handleUpload = async (file: File) => {
    setNotice(null);
    const fd = new FormData();
    fd.append("category", category);
    fd.append("file", file);
    const r = await apiFetch<any>("/api/v1/ai/knowledge/upload", { method: "POST", body: fd });
    setNotice(`Uploaded "${r.title}" (${r.source_type}, ${r.characters} chars).`);
    queryClient.invalidateQueries({ queryKey: ["knowledge-docs"] });
  };

  const runTest = async () => {
    setTestResult(null);
    const res = await apiFetch<any>("/api/v1/ai/knowledge/test", {
      method: "POST",
      body: JSON.stringify({ question: testQuestion }),
    });
    setTestResult(res);
  };

  return (
    <div className="h-full overflow-y-auto px-4 py-6 sm:px-6">
      <div className="mx-auto max-w-5xl space-y-6">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 className="text-xl font-semibold">AI Knowledge Management</h2>
            <p className="text-xs text-muted">
              Manage hospital rules, OP/IP workflows, lab guides, and prompt context (zero patient PHI stored here).
            </p>
          </div>
          {!isAdmin && <Badge tone="warn">Read-only (admin required to edit)</Badge>}
        </div>

        {notice && (
          <div className="rounded-lg border border-accent/40 bg-accent-soft px-3 py-2 text-xs text-ink">
            {notice}
          </div>
        )}

        {isAdmin && (
          <Card className="p-4 space-y-3">
            <div className="flex items-center justify-between gap-2">
              <span className="text-sm font-semibold">Add rule or upload document</span>
              <label className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-linestrong bg-surface px-3 py-1.5 text-xs font-medium hover:bg-hover">
                <Upload className="h-3.5 w-3.5" />
                Upload MD / TXT / JSON / DOCX / PDF
                <input
                  type="file"
                  accept=".md,.txt,.json,.docx,.pdf"
                  hidden
                  onChange={(e) => {
                    const f = e.target.files?.[0];
                    if (f) handleUpload(f);
                    e.target.value = "";
                  }}
                />
              </label>
            </div>
            <form onSubmit={createDoc} className="space-y-3">
              <div className="grid gap-3 sm:grid-cols-2">
                <Input placeholder="Document title" value={title} onChange={(e) => setTitle(e.target.value)} required />
                <select
                  value={category}
                  onChange={(e) => setCategory(e.target.value)}
                  className="h-9 rounded-lg border border-linestrong bg-surface px-3 text-sm"
                >
                  <option value="hospital_rule">Hospital rule</option>
                  <option value="op_workflow">OP workflow</option>
                  <option value="ip_workflow">IP workflow</option>
                  <option value="lab_reference">Lab reference</option>
                  <option value="his_schema">HIS schema</option>
                  <option value="api_docs">API documentation</option>
                  <option value="tool_docs">Tool docs</option>
                  <option value="example_qa">Example Q&A</option>
                  <option value="assistant_behaviour">Assistant behaviour</option>
                </select>
              </div>
              <textarea
                rows={4}
                value={content}
                onChange={(e) => setContent(e.target.value)}
                required
                placeholder="Write hospital policy, business rule, or workflow instructions..."
                className="w-full rounded-lg border border-linestrong bg-surface p-3 text-sm focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent"
              />
              <Button type="submit" size="sm">Save & index document</Button>
            </form>
          </Card>
        )}

        <div className="grid gap-3 md:grid-cols-2">
          {(docsQuery.data || []).map((doc) => (
            <Card key={doc.id} className="p-4 flex flex-col gap-2">
              <div className="flex items-start justify-between gap-2">
                <div className="flex items-center gap-2">
                  <BookOpen className="h-4 w-4 text-accent shrink-0" />
                  <span className="text-sm font-semibold">{doc.title}</span>
                </div>
                <Badge tone={doc.is_enabled ? "success" : "neutral"}>v{doc.version} {doc.is_enabled ? "Active" : "Disabled"}</Badge>
              </div>
              <div className="flex flex-wrap gap-1.5 text-[11px] text-subtle">
                <Badge>{doc.category}</Badge>
                <Badge>{doc.source_type}</Badge>
              </div>
              <p className="line-clamp-4 text-xs text-muted">{doc.content}</p>
              {isAdmin && (
                <div className="mt-auto flex items-center gap-2 pt-2">
                  <Button size="sm" variant="secondary" onClick={() => toggleEnabled(doc)}>
                    {doc.is_enabled ? "Disable" : "Enable"}
                  </Button>
                  <Button size="sm" variant="ghost" onClick={() => removeDoc(doc.id)} aria-label="Delete document">
                    <Trash2 className="h-3.5 w-3.5 text-red-600" />
                  </Button>
                </div>
              )}
            </Card>
          ))}
        </div>

        {isAdmin && (
          <Card className="p-4 space-y-3">
            <div className="flex items-center gap-2 text-sm font-semibold">
              <FlaskConical className="h-4 w-4 text-accent" />
              Test knowledge retrieval sandbox
            </div>
            <div className="flex gap-2">
              <Input value={testQuestion} onChange={(e) => setTestQuestion(e.target.value)} />
              <Button size="sm" onClick={runTest}>Run test</Button>
            </div>
            {testResult && (
              <div className="rounded-lg border border-line bg-canvas p-3 text-xs space-y-2">
                <div className="text-subtle">
                  Model: {testResult.provider} ({testResult.model})
                </div>
                <MarkdownView content={testResult.answer} />
              </div>
            )}
            <details className="text-xs">
              <summary className="cursor-pointer font-medium text-accent">Preview assembled system prompt</summary>
              <div className="mt-2 space-y-2">
                <Input value={previewQuery} onChange={(e) => setPreviewQuery(e.target.value)} placeholder="Sample query..." />
                <pre className="max-h-64 overflow-y-auto whitespace-pre-wrap rounded-lg bg-canvas p-3 font-mono text-[11px] text-muted">
                  {previewQueryRes.data?.assembled_prompt || "Loading..."}
                </pre>
              </div>
            </details>
          </Card>
        )}
      </div>
    </div>
  );
}
