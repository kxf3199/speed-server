/**
 * 客户端本地协议错误的统一载体（ADR-0001 v1.3.1 §3.6 A 通道）。
 */

import type { ErrorCode } from '@speedteam/protocol-ts';

/** `CODEC_PROFILE_UNSUPPORTED` 的结构化补充信息（不走 wire，仅进程内/Worker 消息）。 */
export interface DecodeErrorDetail {
  codecId?: string;
  codecProfileVersion?: number;
}

export class DecodeError extends Error {
  readonly code: ErrorCode;
  readonly recoverable: boolean;
  readonly detail?: DecodeErrorDetail;

  constructor(
    code: ErrorCode,
    message: string,
    recoverable = true,
    detail?: DecodeErrorDetail,
  ) {
    super(message);
    this.name = 'DecodeError';
    this.code = code;
    this.recoverable = recoverable;
    this.detail = detail;
  }
}
