import React, { useState } from "react";
import { ChevronLeft, ChevronRight, Clock, Smartphone, CheckCircle2 } from "lucide-react";
import type { I18nStrings } from "../i18n/useLanguage";
import type { QuestionItem } from "../types";

interface ExamFullscreenViewProps {
  examId: string;
  examLanguage: "id" | "en";
  questions: QuestionItem[];
  t: I18nStrings;
  onExit: () => void;
}

export function ExamFullscreenView({
  examId,
  examLanguage,
  questions,
  t,
  onExit,
}: ExamFullscreenViewProps) {
  const [idx, setIdx] = useState(0);
  const [answers, setAnswers] = useState<Record<string, string>>({});
  const [submitted, setSubmitted] = useState(false);

  const q = questions[idx] ?? questions[0];
  const chunkStart = Math.floor(idx / 5) * 5 + 1;
  const chunkEnd = Math.min(chunkStart + 4, questions.length);
  const deepLinkUrl = `cbt://exam/${examId}?host=${encodeURIComponent(window.location.host)}`;

  return (
    <div className="min-h-screen bg-bg text-ink flex flex-col">
      {/* /ujian rules: NO navigation chrome, fullscreen, timer top-right, chunk progress below */}
      <header className="sticky top-0 z-30 bg-surface border-b border-border px-4 py-3 flex items-center justify-between">
        <div className="flex items-center gap-2 min-w-0">
          <span className="h-6 w-6 rounded bg-primary text-primary-fg text-[10px] font-bold hidden sm:flex items-center justify-center shrink-0">
            CB
          </span>
          <span className="text-xs font-mono text-muted truncate">
            {examId} · {examLanguage.toUpperCase()}
          </span>
        </div>
        <div className="text-right shrink-0">
          <div className="flex items-center gap-1.5 text-sm font-bold text-primary">
            <Clock className="w-4 h-4" />
            <span>89:42</span>
          </div>
          <div className="text-[11px] text-muted">
            {t.examBatch}: {chunkStart}–{chunkEnd} / {questions.length}
          </div>
        </div>
      </header>

      {/* Mobile App handoff banner (Decision D5) */}
      <div className="md:hidden bg-blue-50 border-b border-blue-200 px-4 py-2 flex items-center justify-between gap-2 text-xs">
        <span className="flex items-center gap-1.5 text-blue-900">
          <Smartphone className="w-4 h-4 shrink-0" />
          {t.openInApk}
        </span>
        <a
          href={deepLinkUrl}
          className="px-2.5 py-1 rounded bg-primary text-primary-fg font-semibold shrink-0"
        >
          APK
        </a>
      </div>

      <main className="flex-1 max-w-3xl w-full mx-auto p-4 md:p-6">
        {submitted ? (
          <div className="rounded-xl border border-border bg-surface p-8 text-center space-y-3 shadow-sm">
            <CheckCircle2 className="w-12 h-12 text-success mx-auto" />
            <h2 className="text-xl font-bold">{t.examSubmit}</h2>
            <p className="text-sm text-muted">
              {Object.keys(answers).length} / {questions.length}
            </p>
            <button
              onClick={onExit}
              className="mt-4 px-5 py-3 rounded-lg bg-primary text-primary-fg font-semibold touch-target"
            >
              OK
            </button>
          </div>
        ) : (
          <div className="rounded-xl border border-border bg-surface p-5 md:p-8 shadow-sm space-y-5">
            <div className="flex items-center justify-between">
              <span className="text-xs font-bold uppercase tracking-wide text-primary">
                #{q.number} · {q.question_type}
              </span>
            </div>

            <p className="text-base md:text-lg font-medium leading-relaxed">{q.prompt}</p>

            {q.math_latex && (
              <div className="rounded-lg bg-slate-50 border border-border p-3 font-mono text-sm overflow-x-auto">
                {q.math_latex}
              </div>
            )}

            {/* T19: Side-by-side technical terms */}
            {q.technical_terms && q.technical_terms.length > 0 && (
              <div className="rounded-lg border border-blue-200 bg-blue-50/60 p-3 space-y-1">
                <div className="text-[11px] font-semibold uppercase text-blue-800">
                  {t.technicalTerms}
                </div>
                <div className="flex flex-wrap gap-2">
                  {q.technical_terms.map((term) => (
                    <span
                      key={`${term.term_en}-${term.term_id}`}
                      className="text-xs px-2.5 py-1 rounded-full bg-surface border border-blue-200 font-medium"
                    >
                      {term.term_en} / {term.term_id}
                    </span>
                  ))}
                </div>
              </div>
            )}

            {q.question_type === "multiple_choice" ? (
              <div className="space-y-2.5">
                {q.options.map((opt) => {
                  const selected = answers[q.id] === opt.key;
                  return (
                    <button
                      key={opt.key}
                      onClick={() => setAnswers((prev) => ({ ...prev, [q.id]: opt.key }))}
                      className={`w-full text-left rounded-lg border px-4 py-3.5 text-sm md:text-base flex items-center gap-3 transition touch-target ${
                        selected
                          ? "border-primary bg-blue-50 font-semibold"
                          : "border-border hover:bg-slate-50"
                      }`}
                    >
                      <span
                        className={`w-7 h-7 rounded-full flex items-center justify-center text-xs font-bold shrink-0 ${
                          selected ? "bg-primary text-primary-fg" : "bg-slate-100 text-muted"
                        }`}
                      >
                        {opt.key}
                      </span>
                      <span>{opt.label}</span>
                    </button>
                  );
                })}
              </div>
            ) : (
              <textarea
                rows={4}
                value={answers[q.id] ?? ""}
                onChange={(e) => setAnswers((prev) => ({ ...prev, [q.id]: e.target.value }))}
                className="w-full rounded-lg border border-border p-3 text-sm"
                placeholder="..."
              />
            )}
          </div>
        )}
      </main>

      {/* Prev / Next >= 56px tall on mobile per DESIGN_SYSTEM.md */}
      {!submitted && (
        <footer className="sticky bottom-0 bg-surface border-t border-border p-3 flex gap-3 max-w-3xl w-full mx-auto">
          <button
            disabled={idx === 0}
            onClick={() => setIdx((i) => Math.max(0, i - 1))}
            className="flex-1 h-14 rounded-lg border border-border font-semibold text-sm flex items-center justify-center gap-2 disabled:opacity-40"
          >
            <ChevronLeft className="w-5 h-5" />
            {t.examPrev}
          </button>
          {idx + 1 < questions.length ? (
            <button
              onClick={() => setIdx((i) => Math.min(questions.length - 1, i + 1))}
              className="flex-1 h-14 rounded-lg bg-primary text-primary-fg font-semibold text-sm flex items-center justify-center gap-2"
            >
              {t.examNext}
              <ChevronRight className="w-5 h-5" />
            </button>
          ) : (
            <button
              onClick={() => setSubmitted(true)}
              className="flex-1 h-14 rounded-lg bg-success text-white font-semibold text-sm flex items-center justify-center gap-2"
            >
              {t.examSubmit}
            </button>
          )}
        </footer>
      )}
    </div>
  );
}
