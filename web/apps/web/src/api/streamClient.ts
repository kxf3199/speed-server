/**
 * `/stream` 客户端：单请求 chunked、增量解帧、首帧超时（ADR-0001 v1.3.1 §5.5）。
 *
 * 主线程只做 header + prefix 解析；载荷原样 transfer 给 Worker。
 */

import type { DecoderClient } from '@speedteam/decode-worker';

import { FrameStreamParser, type StreamFrame } from './frameStream.ts';
import { StreamHttpError, toStreamHttpError } from './httpError.ts';

export const STREAM_ACCEPT = 'application/vnd.speedteam.arrow-stream;v=1';

export interface StreamMeta {
  rowsTotal: number;
  schemaHash: string;
  schemaVersion: number;
  codecProfile: string;
  rowOffset: number | null;
}

export interface StreamOpenOptions {
  dataset: string;
  from: number;
  frameRows?: number;
  maxSchemaVersion?: number;
  /** 不补零的小写十六进制；命中则服务端省略 SCHEMA 帧。 */
  cachedSchemaHash?: string | null;
  firstFrameTimeoutMs?: number;
}

export interface StreamHooks {
  onMeta?(meta: StreamMeta): void;
  onFirstFrame?(): void;
  onHeartbeat?(): void;
  onFrame?(frame: StreamFrame): void;
}

export class FirstFrameTimeoutError extends Error {
  constructor(timeoutMs: number) {
    super(`first frame timeout after ${timeoutMs} ms`);
    this.name = 'FirstFrameTimeoutError';
  }
}

function readMeta(headers: Headers): StreamMeta {
  const rowOffset = headers.get('x-speedteam-row-offset');
  return {
    rowsTotal: Number(headers.get('x-speedteam-rows-total') ?? '0'),
    schemaHash: headers.get('x-speedteam-schema-hash') ?? '',
    schemaVersion: Number(headers.get('x-speedteam-schema-version') ?? '0'),
    codecProfile: headers.get('x-speedteam-codec-profile') ?? '',
    rowOffset: rowOffset === null ? null : Number(rowOffset),
  };
}

export class ArrowStreamClient {
  private controller: AbortController | null = null;
  private readonly decoder: DecoderClient;
  private readonly baseUrl: string;

  constructor(decoder: DecoderClient, baseUrl = '') {
    this.decoder = decoder;
    this.baseUrl = baseUrl;
  }

  async open(options: StreamOpenOptions, hooks: StreamHooks = {}): Promise<void> {
    this.abort();
    const controller = new AbortController();
    this.controller = controller;
    const timeoutMs = options.firstFrameTimeoutMs ?? 5000;
    const timeout = window.setTimeout(() => {
      controller.abort(new DOMException(`first frame timeout after ${timeoutMs} ms`, 'TimeoutError'));
    }, timeoutMs);

    try {
      const query = new URLSearchParams({ from: String(Math.max(0, options.from)) });
      if (options.frameRows !== undefined) {
        query.set('frame_rows', String(options.frameRows));
      }
      if (options.maxSchemaVersion !== undefined) {
        query.set('max_schema_version', String(options.maxSchemaVersion));
      }
      const url = `${this.baseUrl}/api/v2/datasets/${encodeURIComponent(options.dataset)}/stream?${query}`;
      const headers: Record<string, string> = { Accept: STREAM_ACCEPT };
      if (options.cachedSchemaHash) {
        headers['X-Speedteam-Schema-Hash'] = options.cachedSchemaHash.padStart(16, '0');
      }

      const response = await fetch(url, {
        headers,
        signal: controller.signal,
        cache: 'no-store',
      });
      if (!response.ok) {
        throw await toStreamHttpError(response);
      }
      hooks.onMeta?.(readMeta(response.headers));
      if (!response.body) {
        throw new Error('response.body is unavailable');
      }

      const reader = response.body.getReader();
      const parser = new FrameStreamParser();
      let sawFrame = false;
      for (;;) {
        const { done, value } = await reader.read();
        if (done) {
          break;
        }
        for (const frame of parser.push(value)) {
          if (!sawFrame) {
            sawFrame = true;
            window.clearTimeout(timeout);
            hooks.onFirstFrame?.();
          }
          if (frame.header.frameType === 3) {
            hooks.onHeartbeat?.();
            continue;
          }
          hooks.onFrame?.(frame);
          if (frame.prefix !== null) {
            this.decoder.sendFrame(frame.header, frame.prefix, frame.payload);
          }
        }
      }
    } catch (error) {
      if (controller.signal.aborted) {
        const reason = controller.signal.reason;
        if (reason instanceof DOMException && reason.name === 'TimeoutError') {
          throw new FirstFrameTimeoutError(timeoutMs);
        }
      }
      throw error;
    } finally {
      window.clearTimeout(timeout);
      if (this.controller === controller) {
        this.controller = null;
      }
    }
  }

  abort(reason = 'client_abort'): void {
    this.controller?.abort(new DOMException(reason, 'AbortError'));
    this.controller = null;
  }
}

export { StreamHttpError };
