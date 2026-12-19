/**
 * 能力探测（ADR-0001 v1.3.1 §5.5）：任一缺失即视为不支持二进制流。
 */

export interface Capabilities {
  worker: boolean;
  transferable: boolean;
  readableStream: boolean;
  responseBody: boolean;
  ok: boolean;
  missing: string[];
}

export function detectCapabilities(): Capabilities {
  const worker = typeof Worker !== 'undefined';
  const transferable = typeof structuredClone === 'function';
  const readableStream = typeof ReadableStream !== 'undefined';
  const responseBody = typeof Response !== 'undefined' && 'body' in Response.prototype;
  const missing: string[] = [];
  if (!worker) missing.push('Worker');
  if (!transferable) missing.push('structuredClone');
  if (!readableStream) missing.push('ReadableStream');
  if (!responseBody) missing.push('response.body');
  return { worker, transferable, readableStream, responseBody, ok: missing.length === 0, missing };
}
