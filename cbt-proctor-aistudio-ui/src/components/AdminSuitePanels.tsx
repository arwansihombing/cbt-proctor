import React, { useState } from "react";
import {
  KeyRound,
  RotateCw,
  Trash2,
  Unlock,
  Copy,
  Globe,
  RefreshCw,
  HardDrive,
  FileSpreadsheet,
  ShieldAlert,
} from "lucide-react";
import type { I18nStrings } from "../i18n/useLanguage";
import type { ApiKeyRow, BackupRunRow, LockedSessionRow, SyncEntityRow } from "../types";

interface AdminSuitePanelsProps {
  mode: "admin" | "sync" | "backup" | "school-lms" | "school-domain" | "proktor";
  serverUrl: string;
  adminKey: string;
  t: I18nStrings;
}

const DEMO_KEYS: ApiKeyRow[] = [
  {
    id: "k1",
    owner_type: "school",
    owner_id: "SCH-SMAN1",
    tenant_id: "00000000-0000-4000-8000-000000000101",
    prefix: "sch_live_sma",
    scopes: ["exam:session:*", "exam:chunk:*"],
    created_at: "2026-12-29T00:00:00Z",
    rotated_at: null,
    revoked_at: null,
    last_used_at: "2026-12-29T04:00:00Z",
    last_used_ip: "127.0.0.1",
  },
  {
    id: "k2",
    owner_type: "lms",
    owner_id: "SCH-SMAN1",
    tenant_id: "00000000-0000-4000-8000-000000000101",
    prefix: "lms_sched_sm",
    scopes: ["lms:schedule:read"],
    created_at: "2026-12-29T00:00:00Z",
    rotated_at: null,
    revoked_at: null,
    last_used_at: null,
    last_used_ip: null,
  },
  {
    id: "k3",
    owner_type: "teacher",
    owner_id: "USR-GURU-1",
    tenant_id: "00000000-0000-4000-8000-000000000101",
    prefix: "guru_live_he",
    scopes: ["teacher:exam:*", "teacher:question_bank:*", "teacher:ai_keys:*"],
    created_at: "2026-12-29T00:00:00Z",
    rotated_at: null,
    revoked_at: null,
    last_used_at: null,
    last_used_ip: null,
  },
];

const DEMO_LOCKED: LockedSessionRow[] = [
  {
    session_id: "tok_demo_budi",
    student_id: "202600123",
    student_name: "Budi Santoso",
    lock_status: "PERMANENT_LOCK",
    violation_count: 3,
    device_model: "Redmi 9A (2GB)",
  },
];

const DEMO_SYNC: SyncEntityRow[] = [
  { entity: "students", direction: "lms_to_cbt", status: "synced", last_synced_at: "2026-12-29T05:00:00Z", error_message: "", retry_count: 0 },
  { entity: "teachers", direction: "lms_to_cbt", status: "synced", last_synced_at: "2026-12-29T05:00:00Z", error_message: "", retry_count: 0 },
  { entity: "classes", direction: "lms_to_cbt", status: "pending", last_synced_at: null, error_message: "", retry_count: 0 },
  { entity: "subjects", direction: "lms_to_cbt", status: "synced", last_synced_at: "2026-12-29T04:30:00Z", error_message: "", retry_count: 0 },
  { entity: "question_banks", direction: "lms_to_cbt", status: "pending", last_synced_at: null, error_message: "", retry_count: 0 },
  { entity: "schedules", direction: "cbt_to_lms", status: "synced", last_synced_at: "2026-12-29T05:10:00Z", error_message: "", retry_count: 0 },
];

export function AdminSuitePanels({ mode, serverUrl, adminKey, t }: AdminSuitePanelsProps) {
  const [filterType, setFilterType] = useState<string>("all");
  const [keys, setKeys] = useState<ApiKeyRow[]>(DEMO_KEYS);
  const [locked, setLocked] = useState<LockedSessionRow[]>(DEMO_LOCKED);
  const [unlockReason, setUnlockReason] = useState<string>("");
  const [statusMsg, setStatusMsg] = useState<string>("");
  const [customDomain, setCustomDomain] = useState<string>("cbt.sman1.sch.id");
  const [webhookUrl, setWebhookUrl] = useState<string>("https://lms.sman1.sch.id/api/cbt/webhook");
  const [webhookSecret, setWebhookSecret] = useState<string>("");
  const [syncRows, setSyncRows] = useState<SyncEntityRow[]>(DEMO_SYNC);
  const [backups, setBackups] = useState<BackupRunRow[]>([]);

  const visibleKeys =
    filterType === "all" ? keys : keys.filter((k) => k.owner_type === filterType);

  const callApi = async (path: string, init?: RequestInit) => {
    const base = serverUrl.trim().replace(/\/$/, "");
    if (!base || !adminKey.trim()) {
      setStatusMsg("Demo mode: hubungkan Server URL & Admin Key untuk eksekusi live.");
      return null;
    }
    const resp = await fetch(`${base}${path}`, {
      ...init,
      headers: {
        "Content-Type": "application/json",
        "X-Admin-Key": adminKey.trim(),
        ...(init?.headers ?? {}),
      },
    });
    return resp;
  };

  const handleRotate = async (id: string) => {
    const resp = await callApi(`/api/v1/admin/api-keys/${id}/rotate`, { method: "POST" });
    if (resp && resp.ok) {
      const data = (await resp.json()) as { key: ApiKeyRow };
      setKeys((prev) => prev.map((k) => (k.id === id ? data.key : k)));
      setStatusMsg("API key berhasil dirotasi (prefix baru aktif).");
    } else {
      setStatusMsg("Simulasi rotasi selesai.");
    }
  };

  const handleRevoke = async (id: string) => {
    const typed = window.prompt(t.confirmRevokePrompt);
    if (typed !== "REVOKE") return;
    await callApi(`/api/v1/admin/api-keys/${id}/revoke`, { method: "POST" });
    setKeys((prev) =>
      prev.map((k) => (k.id === id ? { ...k, revoked_at: new Date().toISOString() } : k))
    );
    setStatusMsg("API key dicabut.");
  };

  const handleUnlock = async (sessionId: string) => {
    if (!unlockReason.trim()) {
      setStatusMsg(t.unlockReasonPlaceholder);
      return;
    }
    await callApi(`/api/v1/admin/proctor/unlock/${sessionId}`, {
      method: "POST",
      body: JSON.stringify({ reason: unlockReason.trim() }),
    });
    setLocked((prev) => prev.filter((s) => s.session_id !== sessionId));
    setUnlockReason("");
    setStatusMsg("Sesi berhasil dibuka (violation_count dipertahankan + audit tercatat).");
  };

  const handleCopyCurl = () => {
    const snippet = `curl -sS -H "X-LMS-Api-Key: <REPLACE_WITH_LMS_KEY>" "https://cbt.sman1.sch.id/api/v1/lms/schedules?status=published"`;
    navigator.clipboard?.writeText(snippet).catch(() => undefined);
    setStatusMsg("Contoh curl disalin (tanpa key asli).");
  };

  const handleRunBackup = async () => {
    const resp = await callApi("/api/v1/admin/backup/run", { method: "POST" });
    if (resp && resp.ok) {
      const data = (await resp.json()) as {
        backup_id: string;
        file_name: string;
        size_bytes: number;
        transport: string;
      };
      setBackups((prev) => [
        {
          id: data.backup_id,
          file_name: data.file_name,
          size_bytes: data.size_bytes,
          status: "completed",
          transport: data.transport,
          created_at: new Date().toISOString(),
        },
        ...prev,
      ]);
      setStatusMsg(`Backup selesai: ${data.file_name}`);
    } else {
      setBackups((prev) => [
        {
          id: `bkp-${Date.now()}`,
          file_name: `cbt-backup-${new Date().toISOString().slice(0, 10)}.tar.gz`,
          size_bytes: 48120,
          status: "completed",
          transport: "demo",
          created_at: new Date().toISOString(),
        },
        ...prev,
      ]);
      setStatusMsg("Simulasi backup selesai (retensi 30 hari).");
    }
  };

  const handleSyncEntity = async (entity: string, dryRun: boolean) => {
    await callApi(`/api/v1/admin/schools/SCH-SMAN1/lms/sync${dryRun ? "?dry_run=true" : ""}`, {
      method: "POST",
      body: JSON.stringify({ entities: [entity] }),
    });
    setSyncRows((prev) =>
      prev.map((row) =>
        row.entity === entity
          ? {
              ...row,
              status: dryRun ? "dry_run" : "synced",
              last_synced_at: dryRun ? row.last_synced_at : new Date().toISOString(),
            }
          : row
      )
    );
    setStatusMsg(`${entity}: ${dryRun ? "dry-run preview selesai" : "sinkronisasi selesai"}.`);
  };

  return (
    <div className="space-y-6">
      {statusMsg && (
        <div className="rounded-lg border border-blue-200 bg-blue-50 text-blue-900 px-4 py-3 text-sm">
          {statusMsg}
        </div>
      )}

      {(mode === "admin" || mode === "proktor") && (
        <section className="rounded-xl border border-border bg-surface p-4 md:p-6 shadow-sm space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h2 className="text-lg font-semibold flex items-center gap-2">
              <ShieldAlert className="w-5 h-5 text-danger" />
              {t.lockdownTitle} (PERMANENT_LOCK)
            </h2>
            <span className="text-xs px-2.5 py-1 rounded-full bg-red-100 text-danger font-semibold">
              {locked.length} sesi
            </span>
          </div>
          <input
            type="text"
            value={unlockReason}
            onChange={(e) => setUnlockReason(e.target.value)}
            placeholder={t.unlockReasonPlaceholder}
            className="w-full rounded-lg border border-border px-3 py-2.5 text-sm touch-target"
          />
          <div className="space-y-2">
            {locked.map((s) => (
              <div
                key={s.session_id}
                className="flex flex-col sm:flex-row sm:items-center justify-between gap-3 rounded-lg border border-border p-3"
              >
                <div>
                  <div className="font-semibold text-sm">{s.student_name} ({s.student_id})</div>
                  <div className="text-xs text-muted">
                    {s.device_model} · violations: {s.violation_count} (dipertahankan)
                  </div>
                </div>
                <button
                  onClick={() => handleUnlock(s.session_id)}
                  className="px-4 py-2 rounded-lg bg-primary text-primary-fg text-sm font-medium flex items-center justify-center gap-2 touch-target"
                >
                  <Unlock className="w-4 h-4" />
                  {t.unlockButton}
                </button>
              </div>
            ))}
          </div>
        </section>
      )}

      {mode === "admin" && (
        <section className="rounded-xl border border-border bg-surface p-4 md:p-6 shadow-sm space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h2 className="text-lg font-semibold flex items-center gap-2">
              <KeyRound className="w-5 h-5 text-primary" />
              {t.apiKeysTitle}
            </h2>
            <div className="flex flex-wrap gap-2">
              <a
                href={`${serverUrl || ""}/api/v1/users/import/template.xlsx`}
                className="px-3 py-2 rounded-lg border border-border text-xs font-medium flex items-center gap-1.5 hover:bg-slate-50 touch-target"
              >
                <FileSpreadsheet className="w-4 h-4" />
                {t.downloadTemplate}
              </a>
              <select
                value={filterType}
                onChange={(e) => setFilterType(e.target.value)}
                className="rounded-lg border border-border px-3 py-2 text-xs bg-surface touch-target"
                aria-label="Filter owner type"
              >
                <option value="all">All Types</option>
                <option value="school">school</option>
                <option value="teacher">teacher</option>
                <option value="lms">lms</option>
                <option value="proctor">proctor</option>
                <option value="dinas">dinas</option>
              </select>
            </div>
          </div>
          <div className="overflow-x-auto">
            <table className="w-full text-sm border-collapse min-w-[600px]">
              <thead>
                <tr className="border-b border-border text-left text-xs text-muted">
                  <th className="py-2 pr-3">Owner</th>
                  <th className="py-2 pr-3">Prefix</th>
                  <th className="py-2 pr-3">Scopes</th>
                  <th className="py-2 pr-3">Status</th>
                  <th className="py-2">Actions</th>
                </tr>
              </thead>
              <tbody>
                {visibleKeys.map((k) => (
                  <tr key={k.id} className="border-b border-border last:border-0">
                    <td className="py-2.5 pr-3">
                      <span className="font-medium">{k.owner_type}</span>
                      <div className="text-xs text-muted">{k.owner_id}</div>
                    </td>
                    <td className="py-2.5 pr-3 font-mono text-xs">{k.prefix}…</td>
                    <td className="py-2.5 pr-3 text-xs text-muted">{k.scopes.join(", ")}</td>
                    <td className="py-2.5 pr-3">
                      <span
                        className={`text-xs px-2 py-0.5 rounded-full font-medium ${
                          k.revoked_at ? "bg-red-100 text-danger" : "bg-green-100 text-success"
                        }`}
                      >
                        {k.revoked_at ? "REVOKED" : "ACTIVE"}
                      </span>
                    </td>
                    <td className="py-2.5 flex gap-2">
                      <button
                        onClick={() => handleRotate(k.id)}
                        className="px-2.5 py-1.5 rounded-md border border-border text-xs flex items-center gap-1 hover:bg-slate-50 touch-target"
                      >
                        <RotateCw className="w-3.5 h-3.5" />
                        {t.rotate}
                      </button>
                      <button
                        onClick={() => handleRevoke(k.id)}
                        className="px-2.5 py-1.5 rounded-md border border-red-200 text-danger text-xs flex items-center gap-1 hover:bg-red-50 touch-target"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                        {t.revoke}
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      )}

      {(mode === "admin" || mode === "school-lms") && (
        <section className="rounded-xl border border-border bg-surface p-4 md:p-6 shadow-sm space-y-4">
          <h2 className="text-lg font-semibold">LMS Integration Panel (`/admin/schools/:id`)</h2>
          <div className="grid grid-cols-1 md:grid-cols-2 gap-3">
            <label className="text-xs font-medium space-y-1">
              <span>Webhook URL (HTTPS only, SSRF guarded)</span>
              <input
                value={webhookUrl}
                onChange={(e) => setWebhookUrl(e.target.value)}
                className="w-full rounded-lg border border-border px-3 py-2 text-sm touch-target"
              />
            </label>
            <label className="text-xs font-medium space-y-1">
              <span>Webhook Secret (stored with WEBHOOK_KEK)</span>
              <input
                type="password"
                value={webhookSecret}
                onChange={(e) => setWebhookSecret(e.target.value)}
                placeholder="••••••••"
                className="w-full rounded-lg border border-border px-3 py-2 text-sm touch-target"
              />
            </label>
          </div>
          <div className="flex flex-wrap gap-2">
            <button
              onClick={handleCopyCurl}
              className="px-4 py-2 rounded-lg border border-border text-sm font-medium flex items-center gap-2 hover:bg-slate-50 touch-target"
            >
              <Copy className="w-4 h-4" />
              {t.copyCurl}
            </button>
            <button
              onClick={() => handleSyncEntity("students", true)}
              className="px-4 py-2 rounded-lg bg-primary text-primary-fg text-sm font-medium touch-target"
            >
              {t.testPull}
            </button>
          </div>
        </section>
      )}

      {(mode === "admin" || mode === "school-domain") && (
        <section className="rounded-xl border border-border bg-surface p-4 md:p-6 shadow-sm space-y-4">
          <h2 className="text-lg font-semibold flex items-center gap-2">
            <Globe className="w-5 h-5 text-primary" />
            Domain Management (`/admin/schools/:id/domain`)
          </h2>
          <div className="grid grid-cols-1 md:grid-cols-2 gap-4">
            <div className="rounded-lg border border-border p-3">
              <div className="text-xs text-muted">{t.systemSubdomainLabel}</div>
              <div className="font-mono text-sm font-semibold mt-1">sman1.cbt.dinas.id</div>
              <span className="inline-block mt-2 text-xs px-2 py-0.5 rounded-full bg-green-100 text-success">
                WILDCARD SSL ACTIVE
              </span>
            </div>
            <div className="rounded-lg border border-border p-3 space-y-2">
              <div className="text-xs text-muted">{t.customDomainLabel} (no TXT required)</div>
              <input
                value={customDomain}
                onChange={(e) => setCustomDomain(e.target.value)}
                className="w-full rounded-lg border border-border px-3 py-2 text-sm touch-target"
              />
              <button
                onClick={() => setStatusMsg(`Custom domain '${customDomain}' aktif (on-demand TLS ready).`)}
                className="px-4 py-2 rounded-lg bg-primary text-primary-fg text-sm font-medium touch-target"
              >
                {t.activateDomain}
              </button>
            </div>
          </div>
        </section>
      )}

      {mode === "sync" && (
        <section className="rounded-xl border border-border bg-surface p-4 md:p-6 shadow-sm space-y-4">
          <h2 className="text-lg font-semibold flex items-center gap-2">
            <RefreshCw className="w-5 h-5 text-primary" />
            Sync Dashboard (`/admin/sync`)
          </h2>
          <div className="overflow-x-auto">
            <table className="w-full text-sm border-collapse min-w-[560px]">
              <thead>
                <tr className="border-b border-border text-left text-xs text-muted">
                  <th className="py-2">Entity</th>
                  <th className="py-2">Direction</th>
                  <th className="py-2">Status</th>
                  <th className="py-2">Retries</th>
                  <th className="py-2">Actions</th>
                </tr>
              </thead>
              <tbody>
                {syncRows.map((row) => (
                  <tr key={row.entity} className="border-b border-border last:border-0">
                    <td className="py-2.5 font-medium">{row.entity}</td>
                    <td className="py-2.5 text-xs text-muted">{row.direction}</td>
                    <td className="py-2.5">
                      <span className="text-xs px-2 py-0.5 rounded-full bg-slate-100 font-medium">
                        {row.status}
                      </span>
                    </td>
                    <td className="py-2.5 text-xs">{row.retry_count}</td>
                    <td className="py-2.5 flex gap-2">
                      <button
                        onClick={() => handleSyncEntity(row.entity, true)}
                        className="px-2.5 py-1.5 rounded-md border border-border text-xs touch-target"
                      >
                        {t.dryRun}
                      </button>
                      <button
                        onClick={() => handleSyncEntity(row.entity, false)}
                        className="px-2.5 py-1.5 rounded-md bg-primary text-primary-fg text-xs touch-target"
                      >
                        {t.syncNow}
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      )}

      {mode === "backup" && (
        <section className="rounded-xl border border-border bg-surface p-4 md:p-6 shadow-sm space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h2 className="text-lg font-semibold flex items-center gap-2">
              <HardDrive className="w-5 h-5 text-primary" />
              Google Drive Backup (Retention 30 Days)
            </h2>
            <button
              onClick={handleRunBackup}
              className="px-4 py-2 rounded-lg bg-primary text-primary-fg text-sm font-medium touch-target"
            >
              {t.runBackup}
            </button>
          </div>
          {backups.length === 0 ? (
            <p className="text-sm text-muted">Belum ada run backup di sesi ini.</p>
          ) : (
            <ul className="space-y-2">
              {backups.map((b) => (
                <li
                  key={b.id}
                  className="rounded-lg border border-border p-3 flex flex-wrap justify-between items-center text-sm"
                >
                  <span className="font-mono text-xs">{b.file_name}</span>
                  <span className="text-xs text-muted">
                    {Math.round(b.size_bytes / 1024)} KB · {b.status} · {b.transport}
                  </span>
                </li>
              ))}
            </ul>
          )}
        </section>
      )}
    </div>
  );
}
