import React, { useState } from "react";
import {
  LayoutDashboard,
  GraduationCap,
  ShieldCheck,
  Eye,
  MonitorCheck,
  Menu,
  X,
  Globe,
  RefreshCw,
  HardDrive,
} from "lucide-react";
import type { I18nStrings, UiLang } from "../i18n/useLanguage";

export type SuiteRoute =
  | "dashboard"
  | "guru"
  | "admin"
  | "proktor"
  | "sync"
  | "backup"
  | "school-lms"
  | "school-domain"
  | "login"
  | "ujian";

interface ShellLayoutProps {
  route: SuiteRoute;
  onNavigate: (r: SuiteRoute) => void;
  lang: UiLang;
  onToggleLang: (l: UiLang) => void;
  t: I18nStrings;
  tenantName: string;
  children: React.ReactNode;
}

export function ShellLayout({
  route,
  onNavigate,
  lang,
  onToggleLang,
  t,
  tenantName,
  children,
}: ShellLayoutProps) {
  const [drawerOpen, setDrawerOpen] = useState(false);

  const navItems: Array<{ id: SuiteRoute; label: string; icon: React.ReactNode }> = [
    { id: "dashboard", label: t.navDashboard, icon: <LayoutDashboard className="w-5 h-5" /> },
    { id: "guru", label: t.navTeacher, icon: <GraduationCap className="w-5 h-5" /> },
    { id: "admin", label: t.navAdmin, icon: <ShieldCheck className="w-5 h-5" /> },
    { id: "proktor", label: t.navProctor, icon: <Eye className="w-5 h-5" /> },
    { id: "sync", label: t.navSync, icon: <RefreshCw className="w-5 h-5" /> },
    { id: "backup", label: t.navBackup, icon: <HardDrive className="w-5 h-5" /> },
    { id: "ujian", label: t.navExam, icon: <MonitorCheck className="w-5 h-5" /> },
  ];

  const bottomItems = navItems.slice(0, 5);

  const handleNav = (id: SuiteRoute) => {
    onNavigate(id);
    setDrawerOpen(false);
  };

  return (
    <div className="min-h-screen flex flex-col bg-bg text-ink">
      {/* Desktop Header (>= 1024px) */}
      <header className="hidden lg:flex sticky top-0 z-40 h-16 border-b border-border bg-surface items-center px-4 gap-3 shadow-sm">
        <button
          onClick={() => handleNav("dashboard")}
          className="flex items-center gap-3 shrink-0 touch-target"
        >
          <span className="h-8 px-2.5 rounded-md bg-blue-700 text-white text-xs font-bold flex items-center">
            DINAS
          </span>
          <span className="h-6 w-px bg-border" />
          <span className="h-10 w-10 rounded-lg bg-primary text-primary-fg font-bold flex items-center justify-center">
            CB
          </span>
          <span className="font-semibold text-lg truncate max-w-[200px]">{tenantName}</span>
        </button>

        <nav className="flex items-center gap-1 ml-6">
          {navItems.map((item) => (
            <button
              key={item.id}
              onClick={() => handleNav(item.id)}
              className={`px-3 py-2 rounded-md text-sm font-medium flex items-center gap-2 transition touch-target ${
                route === item.id
                  ? "bg-primary text-primary-fg"
                  : "text-muted hover:text-ink hover:bg-slate-100"
              }`}
            >
              {item.icon}
              <span>{item.label}</span>
            </button>
          ))}
        </nav>

        <div className="ml-auto flex items-center gap-2">
          <button
            onClick={() => onToggleLang(lang === "id" ? "en" : "id")}
            className="px-3 py-2 rounded-md border border-border text-sm font-medium flex items-center gap-1.5 hover:bg-slate-50 touch-target"
            aria-label="Switch Language"
          >
            <Globe className="w-4 h-4" />
            <span>{lang.toUpperCase()}</span>
          </button>
          <button
            onClick={() => handleNav("login")}
            className="px-3 py-2 rounded-md border border-border text-sm font-medium hover:bg-slate-50 touch-target"
          >
            {t.navLogin}
          </button>
        </div>
      </header>

      {/* Mobile / Tablet Header (< 1024px) */}
      <header className="lg:hidden sticky top-0 z-40 h-14 border-b border-border bg-surface flex items-center px-3 gap-2 shadow-sm">
        <button
          className="p-2 -ml-1 rounded-md hover:bg-slate-100 touch-target flex items-center justify-center"
          aria-label="Menu"
          onClick={() => setDrawerOpen(true)}
        >
          <Menu className="w-5 h-5" />
        </button>
        <span className="h-8 w-8 rounded-lg bg-primary text-primary-fg text-xs font-bold flex items-center justify-center shrink-0">
          CB
        </span>
        <span className="font-semibold truncate text-sm">{tenantName}</span>
        <div className="ml-auto flex items-center gap-1">
          <button
            onClick={() => onToggleLang(lang === "id" ? "en" : "id")}
            className="px-2.5 py-1.5 rounded-md border border-border text-xs font-semibold flex items-center gap-1 touch-target"
            aria-label="Switch Language"
          >
            <Globe className="w-3.5 h-3.5" />
            {lang.toUpperCase()}
          </button>
        </div>
      </header>

      {/* Body with responsive sidebar */}
      <div className="flex flex-1 min-h-0">
        {/* Tablet collapsed / Desktop sticky sidebar */}
        <aside className="hidden md:flex lg:w-64 md:w-16 shrink-0 border-r border-border bg-surface flex-col py-4 gap-1 px-2">
          {navItems.map((item) => (
            <button
              key={item.id}
              onClick={() => handleNav(item.id)}
              title={item.label}
              className={`flex items-center gap-3 px-3 py-2.5 rounded-lg text-sm font-medium transition touch-target ${
                route === item.id
                  ? "bg-primary text-primary-fg"
                  : "text-muted hover:text-ink hover:bg-slate-100"
              }`}
            >
              {item.icon}
              <span className="hidden lg:inline truncate">{item.label}</span>
            </button>
          ))}
        </aside>

        {/* Mobile drawer overlay */}
        {drawerOpen && (
          <div className="fixed inset-0 z-50 lg:hidden flex">
            <div
              className="fixed inset-0 bg-slate-900/50"
              onClick={() => setDrawerOpen(false)}
            />
            <div className="relative z-10 w-64 max-w-[80vw] bg-surface h-full shadow-lg flex flex-col p-4 gap-2">
              <div className="flex items-center justify-between pb-3 border-b border-border">
                <span className="font-bold text-base truncate">{tenantName}</span>
                <button
                  onClick={() => setDrawerOpen(false)}
                  aria-label="Close Menu"
                  className="p-2 rounded-md hover:bg-slate-100 touch-target flex items-center justify-center"
                >
                  <X className="w-5 h-5" />
                </button>
              </div>
              {navItems.map((item) => (
                <button
                  key={item.id}
                  onClick={() => handleNav(item.id)}
                  className={`flex items-center gap-3 px-3 py-2.5 rounded-lg text-sm font-medium touch-target ${
                    route === item.id
                      ? "bg-primary text-primary-fg"
                      : "text-muted hover:bg-slate-100"
                  }`}
                >
                  {item.icon}
                  <span>{item.label}</span>
                </button>
              ))}
              <button
                onClick={() => handleNav("login")}
                className="mt-auto px-3 py-2.5 rounded-lg border border-border text-sm font-medium touch-target"
              >
                {t.navLogin}
              </button>
            </div>
          </div>
        )}

        {/* Main Content */}
        <main className="flex-1 min-w-0 p-4 md:p-6 pb-24 lg:pb-8 max-w-7xl mx-auto w-full">
          {children}
        </main>
      </div>

      {/* Mobile Bottom Nav (< 1024px) */}
      <nav className="fixed bottom-0 inset-x-0 z-40 h-16 border-t border-border bg-surface grid grid-cols-5 lg:hidden">
        {bottomItems.map((item) => (
          <button
            key={item.id}
            onClick={() => handleNav(item.id)}
            className={`flex flex-col items-center justify-center gap-0.5 text-[11px] font-medium touch-target ${
              route === item.id ? "text-primary" : "text-muted"
            }`}
          >
            {item.icon}
            <span className="truncate max-w-[60px]">{item.label}</span>
          </button>
        ))}
      </nav>
    </div>
  );
}
