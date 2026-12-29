import React, { useState } from "react";
import { ShieldCheck, Activity, Lock } from "lucide-react";
import { useLanguage } from "./i18n/useLanguage";
import { ShellLayout, type SuiteRoute } from "./components/ShellLayout";
import { AdminSuitePanels } from "./components/AdminSuitePanels";
import { TeacherSuitePanels } from "./components/TeacherSuitePanels";
import { ExamFullscreenView } from "./components/ExamFullscreenView";
import type { QuestionItem } from "./types";

const SAMPLE_QUESTIONS: QuestionItem[] = [
  {
    id: "q1",
    number: 1,
    prompt: "If voltage increases while resistance stays constant, what happens to electric current?",
    math_latex: "I = \\frac{V}{R}",
    question_type: "multiple_choice",
    options: [
      { key: "A", label: "Current decreases" },
      { key: "B", label: "Current increases" },
      { key: "C", label: "Current stays zero" },
      { key: "D", label: "Resistance drops" },
    ],
    technical_terms: [
      { term_en: "voltage", term_id: "tegangan" },
      { term_en: "current", term_id: "arus" },
    ],
  },
  {
    id: "q2",
    number: 2,
    prompt: "Explain the difference between arithmetic and geometric sequences (photo/OCR supported).",
    math_latex: "U_n = a + (n-1)b",
    question_type: "essay",
    options: [],
  },
];

function initialRoute(): SuiteRoute {
  const path = typeof window !== "undefined" ? window.location.pathname : "/";
  if (path.startsWith("/ujian")) return "ujian";
  if (path.startsWith("/guru")) return "guru";
  if (path.startsWith("/admin/sync")) return "sync";
  if (path.startsWith("/admin/schools/") && path.endsWith("/domain")) return "school-domain";
  if (path.startsWith("/admin/schools/")) return "school-lms";
  if (path.startsWith("/admin")) return "admin";
  if (path.startsWith("/proktor")) return "proktor";
  if (path.startsWith("/login")) return "login";
  return "dashboard";
}

export default function App() {
  const { lang, setLang, t } = useLanguage();
  const [route, setRoute] = useState<SuiteRoute>(initialRoute);
  const [serverUrl, setServerUrl] = useState("");
  const [adminKey, setAdminKey] = useState("");
  const [nisn, setNisn] = useState("");
  const [password, setPassword] = useState("");
  const [loginMsg, setLoginMsg] = useState("");

  if (route === "ujian") {
    return (
      <ExamFullscreenView
        examId="EX-2026-MTK-01"
        examLanguage="en"
        questions={SAMPLE_QUESTIONS}
        t={t}
        onExit={() => setRoute("dashboard")}
      />
    );
  }

  return (
    <ShellLayout
      route={route}
      onNavigate={setRoute}
      lang={lang}
      onToggleLang={setLang}
      t={t}
      tenantName="SMAN 1 Nusantara"
    >
      {/* Server Connector Strip */}
      <div className="mb-6 rounded-xl border border-border bg-surface p-3 md:p-4 flex flex-col md:flex-row gap-3 shadow-sm">
        <input
          value={serverUrl}
          onChange={(e) => setServerUrl(e.target.value)}
          placeholder="Rust Server URL (e.g. https://sman1.cbt.dinas.id — blank = demo mode)"
          className="flex-1 rounded-lg border border-border px-3 py-2 text-sm touch-target"
        />
        <input
          type="password"
          value={adminKey}
          onChange={(e) => setAdminKey(e.target.value)}
          placeholder="X-Admin-Key (optional for live actions)"
          className="md:w-72 rounded-lg border border-border px-3 py-2 text-sm touch-target"
        />
      </div>

      {route === "dashboard" && (
        <div className="space-y-6">
          <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-4">
            {[
              { label: "Platform", val: "v2.1.0", icon: <ShieldCheck className="w-5 h-5 text-primary" /> },
              { label: "Tenant RLS", val: "FORCE ON", icon: <Lock className="w-5 h-5 text-success" /> },
              { label: "BYOK AI", val: "8 Providers", icon: <Activity className="w-5 h-5 text-primary" /> },
              { label: "API Matrix", val: "4 Directions", icon: <ShieldCheck className="w-5 h-5 text-primary" /> },
            ].map((card) => (
              <div
                key={card.label}
                className="rounded-xl border border-border bg-surface p-5 shadow-sm flex items-center justify-between"
              >
                <div>
                  <div className="text-xs text-muted">{card.label}</div>
                  <div className="text-2xl font-bold mt-1">{card.val}</div>
                </div>
                {card.icon}
              </div>
            ))}
          </div>
          <AdminSuitePanels mode="proktor" serverUrl={serverUrl} adminKey={adminKey} t={t} />
        </div>
      )}

      {route === "login" && (
        <section className="max-w-md mx-auto rounded-xl border border-border bg-surface p-6 md:p-8 shadow-sm space-y-4">
          <div className="flex items-center justify-center gap-4 pb-2">
            <span className="h-14 w-14 md:h-20 md:w-20 rounded-xl bg-blue-700 text-white font-bold flex items-center justify-center text-sm">
              DINAS
            </span>
            <span className="h-14 w-14 md:h-20 md:w-20 rounded-xl bg-primary text-primary-fg font-bold flex items-center justify-center text-lg">
              CB
            </span>
          </div>
          <h1 className="text-xl font-bold text-center">{t.loginTitle}</h1>
          <label className="block text-xs font-medium space-y-1">
            <span>{t.loginNisn}</span>
            <input
              value={nisn}
              onChange={(e) => setNisn(e.target.value)}
              className="w-full rounded-lg border border-border px-3 py-2.5 text-sm touch-target"
            />
          </label>
          <label className="block text-xs font-medium space-y-1">
            <span>{t.loginPassword}</span>
            <input
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              className="w-full rounded-lg border border-border px-3 py-2.5 text-sm touch-target"
            />
          </label>
          <button
            onClick={() => {
              setLoginMsg(`Login submitted (${nisn || "demo"}) → ready for local face verify.`);
            }}
            className="w-full py-3 rounded-lg bg-primary text-primary-fg font-semibold text-sm touch-target"
          >
            {t.loginSubmit}
          </button>
          {loginMsg && <p className="text-xs text-muted text-center">{loginMsg}</p>}
        </section>
      )}

      {route === "guru" && <TeacherSuitePanels serverUrl={serverUrl} t={t} />}
      {(route === "admin" ||
        route === "proktor" ||
        route === "sync" ||
        route === "backup" ||
        route === "school-lms" ||
        route === "school-domain") && (
        <AdminSuitePanels mode={route} serverUrl={serverUrl} adminKey={adminKey} t={t} />
      )}
    </ShellLayout>
  );
}
