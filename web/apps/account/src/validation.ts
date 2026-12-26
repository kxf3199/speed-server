const WEAK_PASSWORDS = [
  'password',
  'password1',
  '12345678',
  '123456789',
  'qwerty123',
  'abc12345',
  '11111111',
  'speedteam',
  'admin123',
  'iloveyou',
];

export function validateEmail(raw: string): string {
  const value = raw.trim().toLowerCase();
  if (!value) return '请输入邮箱地址';
  if (value.length > 254) return '邮箱过长，请确认后重试';
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]{2,}$/.test(value)) {
    return '邮箱格式不正确，请检查 @ 与域名';
  }
  return '';
}

export function validatePassword(password: string, email: string): string {
  if (!password) return '请设置密码';
  if (password.length < 8) return '密码至少 8 位';
  if (!/[A-Za-z]/.test(password) || !/\d/.test(password)) {
    return '密码需同时包含字母和数字';
  }
  if (WEAK_PASSWORDS.includes(password.toLowerCase())) {
    return '该密码过于常见，请更换';
  }
  const local = email.split('@')[0]?.toLowerCase() ?? '';
  if (local.length >= 3 && password.toLowerCase().includes(local)) {
    return '密码不能包含邮箱地址的一部分';
  }
  return '';
}

export function passwordLevel(password: string): number {
  let level = 0;
  if (password.length >= 8) level += 1;
  if (password.length >= 12) level += 1;
  if (/[A-Za-z]/.test(password) && /\d/.test(password)) level += 1;
  if (/[^A-Za-z0-9]/.test(password)) level += 1;
  return Math.min(3, level);
}

export function normalizeEmail(raw: string): string {
  return raw.trim().toLowerCase();
}
