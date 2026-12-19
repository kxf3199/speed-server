/**
 * 解码器装配（契约 §4.6）。
 *
 * 默认独立 chunk Worker（可用 `workerUrl` 覆盖，供业务自托管）；SSR 不启动 Worker。
 * `worker: false` 仅用于调试/测试，主线程解码不满足 55 FPS 指标。
 * 不提供「Worker 崩溃自动回主线程」的隐式回退（那是 SCS-DECODE-004 的降级路径）。
 */

import { DecoderClient, FrameDecoder } from '@speedteam/decode-worker';
import type { DecoderHandlers as DecoderHandlersType } from '@speedteam/decode-worker';

import { SdkError } from './errors.ts';
import type { StreamFrame } from './frameStream.ts';

export type DecoderHandlers = DecoderHandlersType;

export interface ArrowDecoder {
  readonly kind: 'worker' | 'inline';
  setHandlers(handlers: DecoderHandlers): void;
  push(frame: StreamFrame): void;
  reset(): void;
  keepSchema(keep: boolean): void;
  dispose(): void;
}

class WorkerDecoder implements ArrowDecoder {
  readonly kind = 'worker' as const;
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
  private readonly decoder = new FrameDecoder();
  private handlers: DecoderHandlers = {};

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

export function createArrowDecoder(options: ArrowDecoderOptions = {}): ArrowDecoder {
  const useWorker = options.worker !== false;
  if (!useWorker) {
    return new InlineDecoder();
  }
  if (typeof Worker === 'undefined') {
    // SSR 不启动 Worker；Worker 不可用时直接降级，不回退主线程。
    throw new SdkError('SCS-DECODE-004', 'Worker is unavailable in this environment');
  }
  const url = options.workerUrl ?? new URL('./decoder.worker.ts', import.meta.url);
  const worker = new Worker(url, { type: 'module' });
  return new WorkerDecoder(worker);
}
