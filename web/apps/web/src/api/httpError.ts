/**
 * 开流前 HTTP 错误（ADR-0001 v1.3.1 §3.6 C 通道）。
 */

export class StreamHttpError extends Error {
  readonly status: number;
  readonly code: string;

  constructor(status: number, code: string, message: string) {
    super(message);
    this.name = 'StreamHttpError';
    this.status = status;
    this.code = code;
  }
}

interface ErrorBodyLike {
  code?: string;
  message?: string;
}

/** 把非 2xx 响应体解析成 `INVALID_QUERY` / `DATASET_NOT_FOUND` 等错误码。 */
export async function toStreamHttpError(response: Response): Promise<StreamHttpError> {
  let code = `HTTP_${response.status}`;
  let message = response.statusText || `HTTP ${response.status}`;
  try {
    const body = (await response.json()) as ErrorBodyLike;
    if (typeof body.code === 'string') {
      code = body.code;
    }
    if (typeof body.message === 'string') {
      message = body.message;
    }
  } catch {
    // 非 JSON 错误体时保留状态码文案。
  }
  return new StreamHttpError(response.status, code, message);
}
