/**
 * `/frames` 兜底与跳转通道（ADR-0001 v1.3.1 §3.9 B）。
 *
 * 响应体是「SCHEMA（可选）+ 1 DATA + END」，与 `/stream` 共用同一帧编码；
 * 带匹配 hash 时服务端省略 SCHEMA。
 */

import type { DecoderClient } from '@speedteam/decode-worker';

import { FrameStreamParser } from './frameStream.ts';
import { toStreamHttpError } from './httpError.ts';

export const FRAMES_ACCEPT = 'application/vnd.speedteam.arrow-stream;v=1';

export interface FramesOptions {
  dataset: string;
  offset: number;
  frameRows: number;
  /** 不补零的小写十六进制。 */
  schemaHash?: string | null;
  baseUrl?: string;
}

export interface FramesResult {
  dataFrames: number;
  rowsTotal: number;
  rowOffset: number;
}

export async function fetchFrames(
  decoder: DecoderClient,
  options: FramesOptions,
): Promise<FramesResult> {
  const query = new URLSearchParams({
    offset: String(Math.max(0, options.offset)),
    frame_rows: String(options.frameRows),
  });
  const headers: Record<string, string> = { Accept: FRAMES_ACCEPT };
  if (options.schemaHash) {
    headers['X-Speedteam-Schema-Hash'] = options.schemaHash.padStart(16, '0');
  }
  const url = `${options.baseUrl ?? ''}/api/v2/datasets/${encodeURIComponent(options.dataset)}/frames?${query}`;
  const response = await fetch(url, { headers, cache: 'no-store' });
  if (!response.ok) {
    throw await toStreamHttpError(response);
  }

  const bytes = new Uint8Array(await response.arrayBuffer());
  const frames = new FrameStreamParser().push(bytes);
  let dataFrames = 0;
  for (const frame of frames) {
    if (frame.header.frameType === 2) {
      dataFrames += 1;
    }
    if (frame.prefix !== null) {
      decoder.sendFrame(frame.header, frame.prefix, frame.payload);
    }
  }

  return {
    dataFrames,
    rowsTotal: Number(response.headers.get('x-speedteam-rows-total') ?? '0'),
    rowOffset: Number(response.headers.get('x-speedteam-row-offset') ?? '0'),
  };
}
