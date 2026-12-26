import { reactive } from 'vue';

import { api } from './api';

export interface SessionUser {
  id: number;
  email: string;
  name: string;
  role: string;
  status: string;
}

export const session = reactive<{ user: SessionUser | null; loaded: boolean }>({
  user: null,
  loaded: false,
});

export async function refreshMe(): Promise<SessionUser | null> {
  try {
    const me = (await api<Record<string, unknown>>('/api/me')) as unknown as SessionUser;
    session.user = me;
    session.loaded = true;
    return me;
  } catch {
    session.user = null;
    session.loaded = true;
    return null;
  }
}

export function clearSession(): void {
  session.user = null;
  session.loaded = true;
}

export interface ToastItem {
  id: number;
  message: string;
  tone: 'ok' | 'danger' | 'info';
}

export const toasts = reactive<ToastItem[]>([]);
let toastSeq = 1;

export function toast(message: string, tone: ToastItem['tone'] = 'info'): void {
  const id = toastSeq++;
  toasts.push({ id, message, tone });
  window.setTimeout(() => {
    const index = toasts.findIndex((t) => t.id === id);
    if (index >= 0) toasts.splice(index, 1);
  }, 3200);
}
