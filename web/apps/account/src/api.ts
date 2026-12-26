export interface ApiErrorFields {
  [key: string]: string;
}

export class ApiError extends Error {
  status: number;
  code: string;
  fields: ApiErrorFields;
  retryAfter?: number;

  constructor(status: number, code: string, message: string, fields: ApiErrorFields = {}, retryAfter?: number) {
    super(message);
    this.status = status;
    this.code = code;
    this.fields = fields;
    this.retryAfter = retryAfter;
  }
}

interface RequestOptions {
  method?: string;
  body?: unknown;
}

export async function api<T = unknown>(path: string, options: RequestOptions = {}): Promise<T> {
  const headers: Record<string, string> = {};
  if (options.body !== undefined) {
    headers['Content-Type'] = 'application/json';
  }
  const response = await fetch(path, {
    method: options.method ?? 'GET',
    credentials: 'include',
    headers,
    body: options.body !== undefined ? JSON.stringify(options.body) : undefined,
  });
  if (response.status === 204) {
    return undefined as T;
  }
  let data: Record<string, unknown> = {};
  const text = await response.text();
  if (text) {
    try {
      data = JSON.parse(text) as Record<string, unknown>;
    } catch {
      data = {};
    }
  }
  if (!response.ok) {
    const code = typeof data.code === 'string' ? data.code : 'HTTP_ERROR';
    const message = typeof data.message === 'string' ? data.message : `请求失败（${response.status}）`;
    const fields = (data.fields as ApiErrorFields | undefined) ?? {};
    const retryAfter = typeof data.retry_after === 'number' ? data.retry_after : undefined;
    throw new ApiError(response.status, code, message, fields, retryAfter);
  }
  return data as T;
}

export async function downloadCsv(path: string, body: unknown): Promise<{ blob: Blob; filename: string; rows: number; text: string }> {
  const response = await fetch(path, {
    method: 'POST',
    credentials: 'include',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
  if (!response.ok) {
    let data: Record<string, unknown> = {};
    try {
      data = JSON.parse(await response.text()) as Record<string, unknown>;
    } catch {
      data = {};
    }
    throw new ApiError(
      response.status,
      typeof data.code === 'string' ? data.code : 'HTTP_ERROR',
      typeof data.message === 'string'
        ? data.message
        : `导出失败（HTTP ${response.status}），请稍后重试`,
      (data.fields as ApiErrorFields | undefined) ?? {},
    );
  }
  const blob = await response.blob();
  const disposition = response.headers.get('content-disposition') ?? '';
  const match = /filename="([^"]+)"/.exec(disposition);
  const filename = match ? match[1] : 'users.csv';
  const rows = Number(response.headers.get('x-export-rows') ?? '0');
  const text = (await blob.text()).replace(/^\uFEFF/, '');
  return { blob, filename, rows, text };
}
