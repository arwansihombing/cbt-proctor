export interface TechnicalTerm {
  term_en: string;
  term_id: string;
}

export interface ApiKeyRow {
  id: string;
  owner_type: "school" | "teacher" | "lms" | "proctor" | "dinas";
  owner_id: string;
  tenant_id: string;
  prefix: string;
  scopes: string[];
  created_at: string;
  rotated_at: string | null;
  revoked_at: string | null;
  last_used_at: string | null;
  last_used_ip: string | null;
}

export interface LockedSessionRow {
  session_id: string;
  student_id: string;
  student_name: string;
  lock_status: string;
  violation_count: number;
  device_model: string;
}

export interface SyncEntityRow {
  entity: string;
  direction: string;
  status: string;
  last_synced_at: string | null;
  error_message: string;
  retry_count: number;
}

export interface BackupRunRow {
  id: string;
  file_name: string;
  size_bytes: number;
  status: string;
  transport: string;
  created_at: string;
}

export interface QuestionItem {
  id: string;
  number: number;
  prompt: string;
  math_latex?: string;
  question_type: "multiple_choice" | "short_answer" | "essay";
  options: Array<{ key: string; label: string }>;
  technical_terms?: TechnicalTerm[];
}
