/**
 * 客户端本地协议错误的统一载体（ADR-0001 v1.3.1 §3.6 A 通道）。
 */

import type { ErrorCode } from '@speedteam/protocol-ts';

export class DecodeError extends Error {
  readonly code: ErrorCode;
  readonly recoverable: boolean;

  constructor(code: ErrorCode, message: string, recoverable = true) {
    super(message);
    this.name = 'DecodeError';
    this.code = code;
    this.recoverable = recoverable;
  }
}
