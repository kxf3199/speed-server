export const STATUS_TEXT: Record<string, string> = {
  active: '正常',
  pending: '待激活',
  disabled: '已停用',
};

export const ROLE_TEXT: Record<string, string> = {
  admin: '管理员',
  operator: '运营（只读）',
  user: '普通用户',
};

export const ACTION_LABEL: Record<string, string> = {
  'user.register': '用户注册',
  'user.activate': '邮箱激活',
  'auth.login.success': '登录成功',
  'auth.login.failed': '登录失败',
  'auth.login.locked': '登录锁定',
  'password.reset': '重置密码',
  'admin.login': '后台登录',
  'admin.user.disable': '禁用账号',
  'admin.user.enable': '启用账号',
  'admin.user.role_change': '变更角色',
  'admin.user.password_reset': '发送重置密码邮件',
  'admin.user.sessions_revoke': '强制下线',
  'admin.export.users': '导出用户',
  'user.password.change': '修改密码',
};

export const ACTION_TONE: Record<string, string> = {
  'user.register': 'ok',
  'user.activate': 'ok',
  'auth.login.success': 'ok',
  'admin.login': 'ok',
  'admin.user.enable': 'ok',
  'auth.login.failed': 'bad',
  'auth.login.locked': 'bad',
  'admin.user.disable': 'bad',
  'password.reset': 'warn',
  'admin.user.role_change': 'warn',
  'admin.user.password_reset': 'warn',
  'admin.user.sessions_revoke': 'warn',
  'admin.export.users': 'warn',
};

export function statusClass(status: string): string {
  if (status === 'active') return 'b-ok';
  if (status === 'pending') return 'b-warn';
  return 'b-off';
}

export function roleClass(role: string): string {
  if (role === 'admin') return 'is-admin';
  if (role === 'operator') return 'is-op';
  return '';
}

export function resultText(result: string): string {
  if (result === 'success') return '成功';
  if (result === 'skipped') return '跳过';
  if (result === 'failed') return '失败';
  return result;
}

export function resultClass(result: string): string {
  if (result === 'success') return 'b-ok';
  if (result === 'skipped') return 'b-warn';
  if (result === 'failed') return 'b-bad';
  return 'b-off';
}

const dateTime = new Intl.DateTimeFormat('sv-SE', {
  timeZone: 'Asia/Shanghai',
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
  hour: '2-digit',
  minute: '2-digit',
  hour12: false,
});

const dateOnly = new Intl.DateTimeFormat('sv-SE', {
  timeZone: 'Asia/Shanghai',
  year: 'numeric',
  month: '2-digit',
  day: '2-digit',
});

export function fmtDT(value?: string | null): string {
  if (!value) return '—';
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return '—';
  return dateTime.format(date).replace(',', '');
}

export function fmtD(value?: string | null): string {
  if (!value) return '—';
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return '—';
  return dateOnly.format(date);
}

export function actionLabel(action: string): string {
  return ACTION_LABEL[action] ?? action;
}
