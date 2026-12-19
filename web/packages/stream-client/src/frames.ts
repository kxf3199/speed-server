/**
 * `/frames` 分页通道（契约 §2.6 / ADR §3.9 B）。
 *
 * 每次响应：SCHEMA（可选，hash 命中省略）+ 1 个 DATA + END；越界/空数据无 DATA。
 * 参数固定 `offset` + `frame_rows`（[500, 4000]），不使用 `limit`。
 * 客户端最多 3 个并发请求（规格 §2.6），服务端无状态。
 */

import type { FrameWireHeader } from '@speedteam/protocol-ts';

import { SdkError, fromWireCode, toSdkError } from './errors.ts';
import { FrameStreamParser, type StreamFrame } from './frameStream.ts';

export const FRAMES_ACCEPT = 'application/vnd.speedteam.arrow-stream;v=1';
const MAX_CONCURRENT_FRAMES = 3;

export interface FramesPageRequest {
  baseUrl: string;
  dataset: string;
  offset: number;
  frameRows: number;
  /** 不补零的小写十六进制；命中则服务端省略 SCHEMA。 */
  cachedSchemaHash?: string | null;
  signal?: AbortSignal;
}

export interface FramesPage {
  frames: StreamFrame[];
  /** DATA 帧数与行数（由帧头统计，不依赖 END）。 */
  dataFrames: number;
  rows: number;
  rowsTotal: number | null;
  rowOffset: number | null;
}

export interface ParsedFramesResponse {
  frames: StreamFrame[];
  dataFrames: number;
  rows: number;
  headers: FrameWireHeader[];
}

/** 解析 `/frames` 响应体（与 /stream 共用帧编码）。 */
export function parseFramesResponse(bytes: Uint8Array): ParsedFramesResponse {
  const frames = new FrameStreamParser().push(bytes);
  let dataFrames = 0;
  let rows = 0;
  const headers: FrameWireHeader[] = [];
  for (const frame of frames) {
    if (frame.header.frameType === 2) {
      dataFrames += 1;
      rows += frame.header.rowCount;
      headers.push(frame.header);
    }
  }
  if (dataFrames > 1) {
    throw new SdkError('SCS-FRAME-006', `expected 1 DATA frame, got ${dataFrames}`);
  }
  if (dataFrames === 0 && !frames.some((frame) => frame.header.frameType === 5)) {
    throw new SdkError('SCS-FRAME-004', 'response has neither DATA nor END frame');
  }
  return { frames, dataFrames, rows, headers };
}

interface LimiterWaiter {
  resolve: () => void;
}

let activeRequests = 0;
const limiterQueue: LimiterWaiter[] = [];

async function acquire(): Promise<void> {
  if (activeRequests < MAX_CONCURRENT_FRAMES) {
    activeRequests += 1;
    return;
  }
  // 槽位在 release 时直接转交，避免并发计数短暂超限。
  await new Promise<void>((resolve) => limiterQueue.push({ resolve }));
}

function release(): void {
  const next = limiterQueue.shift();
  if (next !== undefined) {
    next.resolve();
    return;
  }
  activeRequests -= 1;
}

export async function fetchFramesPage(request: FramesPageRequest): Promise<FramesPage> {
  if (
    !Number.isInteger(request.frameRows) ||
    request.frameRows < 500 ||
    request.frameRows > 4_000
  ) {
    throw new SdkError(
      'SCS-FRAME-007',
      `frame_rows ${request.frameRows} outside [500, 4000]`,
    );
  }
  if (!Number.isInteger(request.offset) || request.offset < 0) {
    throw new SdkError('SCS-FRAME-007', `offset ${request.offset} must be a non-negative integer`);
  }

  const query = new URLSearchParams({
    offset: String(request.offset),
    frame_rows: String(request.frameRows),
  });
  const headers: Record<string, string> = { Accept: FRAMES_ACCEPT };
  if (request.cachedSchemaHash) {
    headers['X-Speedteam-Schema-Hash'] = request.cachedSchemaHash.padStart(16, '0');
  }
  const url = `${request.baseUrl}/api/v2/datasets/${encodeURIComponent(
    request.dataset,
  )}/frames?${query}`;

  await acquire();
  try {
    let response: Response;
    try {
      response = await fetch(url, { headers, cache: 'no-store', signal: request.signal });
    } catch (error) {
      if (request.signal?.aborted) {
        throw new SdkError('SCS-NET-006', 'aborted');
      }
      throw new SdkError('SCS-NET-001', error instanceof Error ? error.message : String(error), {}, error);
    }
    if (!response.ok) {
      const status = response.status;
      let code = `HTTP_${status}`;
      let message = response.statusText || `HTTP ${status}`;
      try {
        const body = (await response.json()) as { code?: string; message?: string };
        code = body.code ?? code;
        message = body.message ?? message;
      } catch {
        // 非 JSON 错误体保留状态码文案。
      }
      const mapped = fromWireCode(code, message, { httpStatus: status });
      throw mapped;
    }

    const bytes = new Uint8Array(await response.arrayBuffer());
    const parsed = parseFramesResponse(bytes);
    return {
      frames: parsed.frames,
      dataFrames: parsed.dataFrames,
      rows: parsed.rows,
      rowsTotal: numberHeader(response.headers, 'x-speedteam-rows-total'),
      rowOffset: numberHeader(response.headers, 'x-speedteam-row-offset'),
    };
  } catch (error) {
    throw toSdkError(error);
  } finally {
    release();
  }
}

function numberHeader(headers: Headers, name: string): number | null {
  const raw = headers.get(name);
  if (raw === null) {
    return null;
  }
  const value = Number(raw);
  return Number.isFinite(value) ? value : null;
}
