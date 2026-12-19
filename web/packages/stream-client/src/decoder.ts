/**
 * 解码器装配（契约 §4.6，v1.0）。
 *
 * 默认独立 chunk Worker（可用 `workerUrl` 覆盖，供业务自托管）；SSR 不启动 Worker。
 * `worker: false` 仅用于调试/测试，主线程解码不满足 55 FPS 指标。
 *
 * v1.0：Worker 创建失败（CSP、资源限制、环境不支持）不再直接抛错，而是自动降级到
 * 主线程解码并带 `SCS-DECODE-004` 的 `decode-degraded` 信息，会话继续；降级必须可观测。
 */

import { DecoderClient, FrameDecoder } from '@speedteam/decode-worker';
import type { DecoderHandlers as DecoderHandlersType } from '@speedteam/decode-worker';

import type { StreamFrame } from './frameStream.ts';

export type DecoderHandlers = DecoderHandlersType;

/** 降级时的环境信息（用于上报/排查，不含隐私字段）。 */
export interface DecodeEnvironment {
  userAgent: string;
  hardwareConcurrency: number;
  deviceMemory: number | null;
  crossOriginIsolated: boolean;
  workerUrl: string | null;
}

export interface DecodeDegradedInfo {
  code: 'SCS-DECODE-004';
  /** 失败原因（构造异常或环境缺失的文案）。 */
  reason: string;
  environment: DecodeEnvironment;
}

export interface ArrowDecoder {
  readonly kind: 'worker' | 'inline';
  /** 非 null 表示已从 Worker 降级到主线程解码。 */
  readonly degraded: DecodeDegradedInfo | null;
  setHandlers(handlers: DecoderHandlers): void;
  push(frame: StreamFrame): void;
  reset(): void;
  keepSchema(keep: boolean): void;
  dispose(): void;
}

function readEnvironment(workerUrl: string | null): DecodeEnvironment {
  const scope = globalThis as {
    navigator?: { userAgent?: string; hardwareConcurrency?: number; deviceMemory?: number };
    crossOriginIsolated?: boolean;
  };
  return {
    userAgent: scope.navigator?.userAgent ?? 'unknown',
    hardwareConcurrency: scope.navigator?.hardwareConcurrency ?? 0,
    deviceMemory: scope.navigator?.deviceMemory ?? null,
    crossOriginIsolated: scope.crossOriginIsolated === true,
    workerUrl,
  };
}

class WorkerDecoder implements ArrowDecoder {
  readonly kind = 'worker' as const;
  readonly degraded = null;
  private readonly client: DecoderClient;
  private readonly worker: Worker;

  constructor(worker: Worker) {
    this.worker = worker;
    this.client = new DecoderClient(worker);
  }

  setHandlers(handlers: DecoderHandlers): void {
    this.client.setHandlers(handlers);
  }

  push(frame: StreamFrame): void {
    if (frame.prefix === null) {
      return;
    }
    this.client.sendFrame(frame.header, frame.prefix, frame.payload);
  }

  reset(): void {
    this.client.reset();
  }

  keepSchema(keep: boolean): void {
    this.client.keepSchema(keep);
  }

  dispose(): void {
    this.worker.terminate();
  }
}

class InlineDecoder implements ArrowDecoder {
  readonly kind = 'inline' as const;
  readonly degraded: DecodeDegradedInfo | null;
  private readonly decoder = new FrameDecoder();
  private handlers: DecoderHandlers = {};

  constructor(degraded: DecodeDegradedInfo | null = null) {
    this.degraded = degraded;
  }

  setHandlers(handlers: DecoderHandlers): void {
    this.handlers = handlers;
  }

  push(frame: StreamFrame): void {
    if (frame.prefix === null) {
      return;
    }
    const events = this.decoder.handle({
      type: 'frame',
      header: frame.header,
      prefix: frame.prefix,
      payload: frame.payload,
    });
    for (const event of events) {
      switch (event.type) {
        case 'schema-ready':
          this.handlers.onSchemaReady?.(event);
          break;
        case 'frame-decoded':
          this.handlers.onFrameDecoded?.(event);
          break;
        case 'server-error':
          this.handlers.onServerError?.(event);
          break;
        case 'end':
          this.handlers.onEnd?.(event);
          break;
        case 'error':
          this.handlers.onError?.(event);
          break;
      }
    }
  }

  reset(): void {
    this.decoder.reset();
  }

  keepSchema(keep: boolean): void {
    this.decoder.setKeepSchema(keep);
  }

  dispose(): void {
    // 无外部资源。
  }
}

export interface ArrowDecoderOptions {
  worker?: boolean;
  workerUrl?: string;
}

/**
 * 创建解码器。
 *
 * Worker 不可用 / 构造失败（CSP、资源限制）时返回主线程解码器，并在 `degraded`
 * 上带 `SCS-DECODE-004` 信息，由会话发出 `decode-degraded` 事件；不静默降速。
 */
export function createArrowDecoder(options: ArrowDecoderOptions = {}): ArrowDecoder {
  const useWorker = options.worker !== false;
  if (!useWorker) {
    return new InlineDecoder();
  }
  if (typeof Worker === 'undefined') {
    return new InlineDecoder({
      code: 'SCS-DECODE-004',
      reason: 'Worker is unavailable in this environment',
      environment: readEnvironment(null),
    });
  }
  const url = options.workerUrl ?? new URL('./decoder.worker.ts', import.meta.url);
  try {
    const worker = new Worker(url, { type: 'module' });
    return new WorkerDecoder(worker);
  } catch (error) {
    return new InlineDecoder({
      code: 'SCS-DECODE-004',
      reason: error instanceof Error ? error.message : String(error),
      environment: readEnvironment(options.workerUrl ?? String(url)),
    });
  }
}
