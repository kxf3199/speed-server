/**
 * 增量帧解析（主线程）：只解 36 B 帧头 + 12 B 前缀 + 切载荷（ADR-0001 v1.3.1 §5.5）。
 *
 * 支持粘包/半包与 MAGIC 重对齐；`frameIndex` 连续性只在单个响应内校验。
 */

import {
  FRAME_HEADER_LEN,
  MAGIC_BYTES,
  PAYLOAD_PREFIX_LEN,
  isFrameMagic,
  parseFrameHeader,
  parsePayloadPrefix,
  type FrameWireHeader,
  type PayloadWirePrefix,
} from '@speedteam/protocol-ts';

export interface StreamFrame {
  header: FrameWireHeader;
  /** HEARTBEAT 没有前缀。 */
  prefix: PayloadWirePrefix | null;
  /** 已去掉 12 B 前缀的压缩正文（独立 ArrayBuffer，可 transfer）。 */
  payload: ArrayBuffer;
}

export class ProtocolStreamError extends Error {
  readonly code: 'FRAME_ORDER_VIOLATION' | 'PROTOCOL_ERROR';

  constructor(code: 'FRAME_ORDER_VIOLATION' | 'PROTOCOL_ERROR', message: string) {
    super(message);
    this.name = 'ProtocolStreamError';
    this.code = code;
  }
}

function indexOfMagic(bytes: Uint8Array): number {
  const limit = bytes.length - MAGIC_BYTES.length;
  for (let index = 0; index <= limit; index += 1) {
    let matched = true;
    for (let offset = 0; offset < MAGIC_BYTES.length; offset += 1) {
      if (bytes[index + offset] !== MAGIC_BYTES[offset]) {
        matched = false;
        break;
      }
    }
    if (matched) {
      return index;
    }
  }
  return -1;
}

function concat(left: Uint8Array, right: Uint8Array): Uint8Array<ArrayBuffer> {
  const out = new Uint8Array(left.length + right.length);
  out.set(left, 0);
  out.set(right, left.length);
  return out;
}

export class FrameStreamParser {
  private buffer = new Uint8Array(0);
  private expectedFrameIndex = 0;
  private readonly enforceOrder: boolean;

  constructor(enforceOrder = true) {
    this.enforceOrder = enforceOrder;
  }

  push(chunk: Uint8Array): StreamFrame[] {
    this.buffer = concat(this.buffer, chunk);
    const frames: StreamFrame[] = [];

    for (;;) {
      if (this.buffer.length < MAGIC_BYTES.length) {
        break;
      }
      const headView = new DataView(
        this.buffer.buffer,
        this.buffer.byteOffset,
        this.buffer.length,
      );
      if (!isFrameMagic(headView, 0)) {
        const magicAt = indexOfMagic(this.buffer);
        if (magicAt < 0) {
          this.buffer = new Uint8Array(this.buffer.subarray(Math.max(0, this.buffer.length - MAGIC_BYTES.length + 1)));
          break;
        }
        this.buffer = new Uint8Array(this.buffer.subarray(magicAt));
        continue;
      }
      if (this.buffer.length < FRAME_HEADER_LEN) {
        break;
      }

      const view = new DataView(this.buffer.buffer, this.buffer.byteOffset, this.buffer.length);
      const header = parseFrameHeader(view, 0);

      if (header.frameType === 3) {
        frames.push({ header, prefix: null, payload: new ArrayBuffer(0) });
        this.buffer = new Uint8Array(this.buffer.subarray(FRAME_HEADER_LEN));
        continue;
      }
      if (this.buffer.length < FRAME_HEADER_LEN + PAYLOAD_PREFIX_LEN) {
        break;
      }
      if (this.buffer.length < FRAME_HEADER_LEN + header.payloadLen) {
        break;
      }

      const prefix = parsePayloadPrefix(view, FRAME_HEADER_LEN);
      const payload = this.buffer
        .slice(FRAME_HEADER_LEN + PAYLOAD_PREFIX_LEN, FRAME_HEADER_LEN + header.payloadLen)
        .buffer;
      if (this.enforceOrder && header.frameType === 2) {
        if (header.frameIndex !== this.expectedFrameIndex) {
          throw new ProtocolStreamError(
            'FRAME_ORDER_VIOLATION',
            `DATA frameIndex ${header.frameIndex} != expected ${this.expectedFrameIndex}`,
          );
        }
        this.expectedFrameIndex += 1;
      }

      frames.push({ header, prefix, payload });
      this.buffer = new Uint8Array(this.buffer.subarray(FRAME_HEADER_LEN + header.payloadLen));
    }

    return frames;
  }
}
