/**
 * 主线程侧的 Worker 客户端：只做消息封装与 transfer，不做解压/校验。
 */

import type { FrameWireHeader } from '@speedteam/protocol-ts';

import type { FramePrefix, MainToWorker, WorkerToMain } from './types.ts';

export type SchemaReadyEvent = Extract<WorkerToMain, { type: 'schema-ready' }>;
export type FrameDecodedEvent = Extract<WorkerToMain, { type: 'frame-decoded' }>;
export type ServerErrorEvent = Extract<WorkerToMain, { type: 'server-error' }>;
export type EndEvent = Extract<WorkerToMain, { type: 'end' }>;
export type DecodeErrorEvent = Extract<WorkerToMain, { type: 'error' }>;

export interface DecoderHandlers {
  onSchemaReady?: (event: SchemaReadyEvent) => void;
  onFrameDecoded?: (event: FrameDecodedEvent) => void;
  onServerError?: (event: ServerErrorEvent) => void;
  onEnd?: (event: EndEvent) => void;
  onError?: (event: DecodeErrorEvent) => void;
}

export function collectTransferables(event: WorkerToMain): ArrayBuffer[] {
  if (event.type !== 'frame-decoded') {
    return [];
  }
  const buffers: ArrayBuffer[] = [];
  for (const column of event.columns) {
    const values = column.values;
    if (values !== null) {
      if (Array.isArray(values)) {
        for (const item of values) {
          buffers.push(item.buffer as ArrayBuffer);
        }
      } else {
        buffers.push(values.buffer as ArrayBuffer);
      }
    }
    if (column.utf8) {
      buffers.push(column.utf8.offsets.buffer as ArrayBuffer);
      buffers.push(column.utf8.bytes.buffer as ArrayBuffer);
    }
    if (column.validity) {
      buffers.push(column.validity.buffer as ArrayBuffer);
    }
    if (column.raw) {
      buffers.push(...column.raw.buffers);
    }
  }
  return buffers;
}

export class DecoderClient {
  private handlers: DecoderHandlers = {};
  private readonly worker: Worker;

  constructor(worker: Worker) {
    this.worker = worker;
    this.worker.onmessage = (event: MessageEvent<WorkerToMain>) => this.route(event.data);
    this.worker.onerror = (event) => {
      this.handlers.onError?.({
        type: 'error',
        code: 'PROTOCOL_ERROR',
        message: event.message || 'decode worker crashed',
        recoverable: true,
      });
    };
  }

  setHandlers(handlers: DecoderHandlers): void {
    this.handlers = handlers;
  }

  sendFrame(header: FrameWireHeader, prefix: FramePrefix, payload: ArrayBuffer): void {
    const message: MainToWorker = { type: 'frame', header, prefix, payload };
    this.worker.postMessage(message, [payload]);
  }

  reset(): void {
    const message: MainToWorker = { type: 'reset' };
    this.worker.postMessage(message);
  }

  keepSchema(keep: boolean): void {
    const message: MainToWorker = { type: 'keepSchema', keep };
    this.worker.postMessage(message);
  }

  terminate(): void {
    this.worker.terminate();
  }

  private route(event: WorkerToMain): void {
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
