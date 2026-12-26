export interface UserRow {
  id: number;
  email: string;
  name: string;
  status: string;
  role: string;
  created_at: string;
  last_login_at: string | null;
  email_verified_at: string | null;
  require_password_reset: boolean;
  failed_login_count: number;
}

export interface RecentAudit {
  seq: number;
  action: string;
  occurred_at: string;
  actor_email: string;
  actor_name: string;
  result: string;
}

export interface UserDetail extends UserRow {
  locked_until: string | null;
  active_sessions: number;
  password_updated_at: string | null;
  recent_audit: RecentAudit[];
}
