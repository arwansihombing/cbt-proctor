import React, { useState } from "react";
import { KeyRound, Sparkles, FileSpreadsheet, RotateCw, Trash2, AlertTriangle } from "lucide-react";
import type { I18nStrings } from "../i18n/useLanguage";

const PROVIDERS = [
  "gemini",
  "groq",
  "openai",
  "anthropic",
  "deepseek",
  "mistral",
  "openrouter",
  "xai",
] as const;

interface TeacherSuitePanelsProps {
  serverUrl: string;
  t: I18nStrings;
}

export function TeacherSuitePanels({ serverUrl, t }: TeacherSuitePanelsProps) {
  const [teacherPrefix, setTeacherPrefix] = useState("guru_live_he");
  const [provider, setProvider] = useState<string>("gemini");
  const [byokKey, setByokKey] = useState("");
  const [priority, setPriority] = useState(1);
  const [aiKeys, setAiKeys] = useState<Array<{ id: string; provider: string; prefix: string; priority: number }>>([
    { id: "ai-1", provider: "gemini", prefix: "AIzaSyDemo00", priority: 1 },
  ]);
  const [bankCount, setBankCount] = useState(12);
  const [examCount, setExamCount] = useState(10);
  const [msg, setMsg] = useState("");

  const ratio = examCount > 0 ? bankCount / examCount : 0;
  const poolStatus =
    ratio < 1 ? "BLOCK" : ratio < 1.5 ? "WARN" : "SAFE";

  const handleAddAiKey = () => {
    if (!byokKey.trim()) return;
    setAiKeys((prev) => [
      ...prev,
      { id: `ai-${Date.now()}`, provider, prefix: byokKey.trim().slice(0, 12), priority },
    ]);
    setByokKey("");
    setMsg(`BYOK key (${provider}) disimpan terenkripsi.`);
  };

  const handleRevokeOwnKey = () => {
    const typed = window.prompt(t.confirmRevokePrompt);
    if (typed === "REVOKE") {
      setTeacherPrefix("(revoked)");
      setMsg("Teacher API key dicabut.");
    }
  };

  return (
    <div className="space-y-6">
      {msg && (
        <div className="rounded-lg border border-blue-200 bg-blue-50 text-blue-900 px-4 py-3 text-sm">
          {msg}
        </div>
      )}

      {/* Own API Key Prefix */}
      <section className="rounded-xl border border-border bg-surface p-4 md:p-6 shadow-sm space-y-3">
        <h2 className="text-lg font-semibold flex items-center gap-2">
          <KeyRound className="w-5 h-5 text-primary" />
          Teacher API Key
        </h2>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <code className="text-sm bg-slate-100 px-3 py-1.5 rounded-md font-mono">
            {teacherPrefix}…
          </code>
          <div className="flex gap-2">
            <button
              onClick={() => {
                setTeacherPrefix("guru_live_n1");
                setMsg("Teacher API key dirotasi.");
              }}
              className="px-3 py-2 rounded-lg border border-border text-sm flex items-center gap-1.5 touch-target"
            >
              <RotateCw className="w-4 h-4" />
              {t.rotate}
            </button>
            <button
              onClick={handleRevokeOwnKey}
              className="px-3 py-2 rounded-lg border border-red-200 text-danger text-sm flex items-center gap-1.5 touch-target"
            >
              <Trash2 className="w-4 h-4" />
              {t.revoke}
            </button>
          </div>
        </div>
      </section>

      {/* BYOK AI 8-Provider Manager */}
      <section className="rounded-xl border border-border bg-surface p-4 md:p-6 shadow-sm space-y-4">
        <h2 className="text-lg font-semibold flex items-center gap-2">
          <Sparkles className="w-5 h-5 text-primary" />
          {t.byokTitle}
        </h2>
        <div className="grid grid-cols-1 sm:grid-cols-4 gap-3">
          <select
            value={provider}
            onChange={(e) => setProvider(e.target.value)}
            className="rounded-lg border border-border px-3 py-2 text-sm bg-surface touch-target"
          >
            {PROVIDERS.map((p) => (
              <option key={p} value={p}>
                {p}
              </option>
            ))}
          </select>
          <input
            type="password"
            value={byokKey}
            onChange={(e) => setByokKey(e.target.value)}
            placeholder="Paste API key (stored w/ AI_KEY_KEK)"
            className="sm:col-span-2 rounded-lg border border-border px-3 py-2 text-sm touch-target"
          />
          <div className="flex gap-2">
            <input
              type="number"
              min={1}
              value={priority}
              onChange={(e) => setPriority(Number(e.target.value))}
              className="w-16 rounded-lg border border-border px-2 py-2 text-sm text-center touch-target"
              aria-label="Priority"
            />
            <button
              onClick={handleAddAiKey}
              className="flex-1 rounded-lg bg-primary text-primary-fg px-3 py-2 text-sm font-medium touch-target"
            >
              Add
            </button>
          </div>
        </div>
        <div className="space-y-2">
          {aiKeys.map((k) => (
            <div
              key={k.id}
              className="flex items-center justify-between rounded-lg border border-border px-3 py-2 text-sm"
            >
              <div>
                <span className="font-semibold uppercase text-xs mr-2">{k.provider}</span>
                <span className="font-mono text-xs text-muted">{k.prefix}…</span>
              </div>
              <span className="text-xs px-2 py-0.5 rounded-full bg-slate-100">
                priority {k.priority}
              </span>
            </div>
          ))}
        </div>
      </section>

      {/* Bank Soal Pool + Excel Template */}
      <section className="rounded-xl border border-border bg-surface p-4 md:p-6 shadow-sm space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-lg font-semibold flex items-center gap-2">
            <FileSpreadsheet className="w-5 h-5 text-primary" />
            {t.bankPoolTitle}
          </h2>
          <a
            href={`${serverUrl || ""}/api/v1/teacher/question-banks/template.xlsx`}
            className="px-3 py-2 rounded-lg border border-border text-xs font-medium flex items-center gap-1.5 hover:bg-slate-50 touch-target"
          >
            <FileSpreadsheet className="w-4 h-4" />
            {t.downloadTemplate}
          </a>
        </div>
        <div className="grid grid-cols-2 gap-3 max-w-md">
          <label className="text-xs space-y-1">
            <span className="text-muted">Bank questions</span>
            <input
              type="number"
              min={0}
              value={bankCount}
              onChange={(e) => setBankCount(Number(e.target.value))}
              className="w-full rounded-lg border border-border px-3 py-2 text-sm touch-target"
            />
          </label>
          <label className="text-xs space-y-1">
            <span className="text-muted">Exam questions</span>
            <input
              type="number"
              min={1}
              value={examCount}
              onChange={(e) => setExamCount(Number(e.target.value))}
              className="w-full rounded-lg border border-border px-3 py-2 text-sm touch-target"
            />
          </label>
        </div>
        {poolStatus === "BLOCK" && (
          <div className="rounded-lg border border-red-200 bg-red-50 text-danger px-3 py-2 text-sm flex items-center gap-2">
            <AlertTriangle className="w-4 h-4" />
            INSUFFICIENT_POOL ({ratio.toFixed(2)}× &lt; 1.0×) — Hard Block
          </div>
        )}
        {poolStatus === "WARN" && (
          <div className="rounded-lg border border-amber-200 bg-amber-50 text-amber-800 px-3 py-2 text-sm flex items-center gap-2">
            <AlertTriangle className="w-4 h-4" />
            {t.poolLowWarning} ({ratio.toFixed(2)}×)
          </div>
        )}
        {poolStatus === "SAFE" && (
          <div className="rounded-lg border border-green-200 bg-green-50 text-success px-3 py-2 text-sm">
            Pool aman ({ratio.toFixed(2)}× ≥ 1.5×)
          </div>
        )}
      </section>
    </div>
  );
}
