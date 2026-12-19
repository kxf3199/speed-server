/**
 * 流客户端（契约 §4.1–§4.5，staging）。
 *
 * - `/stream` 单请求 chunked；主线程只解帧头/前缀，解码交给 Worker；
 * - 5 s 首帧超时不算重试，直接降级 `/frames`；
 * - 每帧 1 次、整表 3 次重试预算，仅连接失败 / 5xx / 截断 / CRC / 解压失败；
 * - 不做流内重试：重试统一从最后完整帧的下一行走 `/frames`；
 * - abort 不触发重试、不计预算。
 *
 * JSON v1 兜底不在首期 SDK 范围（见 README「未完成边界」）。
 */

import type { ColumnView, FrameWireHeader } from '@speedteam/protocol-ts';
import type {
  DecoderHandlers,
  FrameDecodedEvent as WorkerFrameDecoded,
  SchemaReadyEvent,
} from '@speedteam/decode-worker';

import { createArrowDecoder, type ArrowDecoder } from './decoder.ts';
import { SdkError, fromWireCode, toSdkError } from './errors.ts';
import { FrameStreamParser, type StreamFrame } from './frameStream.ts';
import { fetchFramesPage, type FramesPage } from './frames.ts';
import { schemaFromReady, getSchemaCache, type CachedSchema, type SchemaCache } from './schema.ts';

export const STREAM_ACCEPT = 'application/vnd.speedteam.arrow-stream;v=1';

export interface RetryConfig {
  perFrame?: number;
  total?: number;
  backoffMs?: number;
  jitter?: boolean;
}

export interface ClientConfig {
  baseUrl?: string;
  firstFrameTimeoutMs?: number;
  fallback?: 'auto' | 'paged' | 'json' | 'none';
  retry?: RetryConfig;
  window?: { before?: number; after?: number };
  decoder?: { worker?: boolean; workerUrl?: string };
}

export interface OpenOptions {
  /** 只消费指定列；默认全部。 */
  columns?: string[];
  /** 起始绝对行号，默认 0（`/stream` 查询参数名为 `from`）。 */
  offset?: number;
  signal?: AbortSignal;
  mode?: 'auto' | 'stream' | 'paged';
  /** 注入自定义解码器（测试/高级用法）。 */
  decoder?: ArrowDecoder;
}

export interface DecodedFrame {
  frameKey: string;
  frameIndex: number;
  rowOffset: number;
  rowCount: number;
  columns: ColumnView[];
  /** 8 B hash 的十六进制（取自 frameKey 前缀）。 */
  schemaHash: string;
}

export interface FrameResult {
  header?: FrameWireHeader;
  frame: DecodedFrame;
  meta: { compressedBytes: number; decompressMs: number; decodeMs: number };
}

export interface StreamSession {
  readonly schema: CachedSchema;
  readonly mode: 'stream' | 'paged' | 'json';
  next(): Promise<FrameResult | null>;
  frames(): AsyncIterable<DecodedFrame>;
  abort(reason?: string): void;
  retry(options?: { fromRow?: number; mode?: 'auto' | 'paged' }): Promise<void>;
  close(): void;
}

export interface StreamClient {
  open(dataset: string, options?: OpenOptions): Promise<StreamSession>;
}

interface ResolvedConfig {
  baseUrl: string;
  firstFrameTimeoutMs: number;
  fallback: 'auto' | 'paged' | 'json' | 'none';
  retry: Required<RetryConfig>;
  window: { before: number; after: number };
  decoder: { worker?: boolean; workerUrl?: string };
}

/** 帧级重试预算：每帧 1 次、整表 3 次共享（契约 §3.3）。 */
export class RetryBudget {
  readonly perFrame: number;
  readonly total: number;
  private used = 0;

  constructor(perFrame: number, total: number) {
    this.perFrame = perFrame;
    this.total = total;
  }

  get remaining(): number {
    return Math.max(0, this.total - this.used);
  }

  trySpend(): boolean {
    if (this.used >= this.total) {
      return false;
    }
    this.used += 1;
    return true;
  }
}

class Deferred<T> {
  readonly promise: Promise<T>;
  private resolveFn: (value: T) => void = () => undefined;
  private rejectFn: (error: unknown) => void = () => undefined;
  settled = false;

  constructor() {
    this.promise = new Promise<T>((resolve, reject) => {
      this.resolveFn = resolve;
      this.rejectFn = reject;
    });
  }

  resolve(value: T): void {
    if (this.settled) {
      return;
    }
    this.settled = true;
    this.resolveFn(value);
  }

  reject(error: unknown): void {
    if (this.settled) {
      return;
    }
    this.settled = true;
    this.rejectFn(error);
  }
}

class TimeoutMarker extends Error {
  readonly timeoutMs: number;

  constructor(timeoutMs: number) {
    super(`first frame timeout after ${timeoutMs} ms`);
    this.name = 'TimeoutMarker';
    this.timeoutMs = timeoutMs;
  }
}

function withTimeout<T>(promise: Promise<T>, timeoutMs: number): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new TimeoutMarker(timeoutMs)), timeoutMs);
    promise.then(
      (value) => {
        clearTimeout(timer);
        resolve(value);
      },
      (error) => {
        clearTimeout(timer);
        reject(error);
      },
    );
  });
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function resolveConfig(config: Partial<ClientConfig> | undefined): ResolvedConfig {
  const retry = {
    perFrame: config?.retry?.perFrame ?? 1,
    total: config?.retry?.total ?? 3,
    backoffMs: config?.retry?.backoffMs ?? 300,
    jitter: config?.retry?.jitter ?? true,
  };
  if (retry.perFrame < 0 || retry.total < 0 || retry.backoffMs < 0) {
    throw new SdkError('SCS-FRAME-007', 'retry budget must be non-negative');
  }
  const firstFrameTimeoutMs = config?.firstFrameTimeoutMs ?? 5_000;
  if (!Number.isFinite(firstFrameTimeoutMs) || firstFrameTimeoutMs <= 0) {
    throw new SdkError('SCS-FRAME-007', 'firstFrameTimeoutMs must be positive');
  }
  return {
    baseUrl: (config?.baseUrl ?? '').replace(/\/$/, ''),
    firstFrameTimeoutMs,
    fallback: config?.fallback ?? 'auto',
    retry,
    window: { before: config?.window?.before ?? 3, after: config?.window?.after ?? 3 },
    decoder: config?.decoder ?? {},
  };
}

class StreamSessionImpl implements StreamSession {
  private readonly config: ResolvedConfig;
  private readonly dataset: string;
  private readonly columnsFilter: Set<string> | null;
  private readonly decoder: ArrowDecoder;
  private readonly cache: SchemaCache;
  private readonly budget: RetryBudget;
  private controller: AbortController | null = null;
  private reader: ReadableStreamDefaultReader<Uint8Array> | null = null;
  private modeValue: 'stream' | 'paged' | 'json' = 'stream';
  private schemaValue: CachedSchema | null = null;
  private queue: FrameResult[] = [];
  private waiters: Array<{ resolve: (value: FrameResult | null) => void; reject: (error: SdkError) => void }> = [];
  private drainWaiters: Array<() => void> = [];
  private headersByKey = new Map<string, FrameWireHeader>();
  private pendingDecodes = 0;
  private pageSettled: Deferred<void> | null = null;
  private finishRequested = false;
  private finished = false;
  private aborted = false;
  private opened = false;
  private failure: SdkError | null = null;
  private ready: Deferred<void> | null = null;
  /** 最后一个已解码帧的结束行，中断后从这里走 /frames。 */
  private lastDecodedRow = 0;
  private degrading = false;
  private readonly startOffset: number;

  constructor(config: ResolvedConfig, dataset: string, options: OpenOptions, decoder: ArrowDecoder) {
    this.config = config;
    this.dataset = dataset;
    this.columnsFilter = options.columns && options.columns.length > 0 ? new Set(options.columns) : null;
    this.decoder = decoder;
    this.cache = getSchemaCache();
    this.budget = new RetryBudget(config.retry.perFrame, config.retry.total);
    this.startOffset = options.offset ?? 0;
    this.lastDecodedRow = this.startOffset;
    this.attach(options.signal);
  }

  get schema(): CachedSchema {
    if (this.schemaValue === null) {
      throw new SdkError('SCS-SCHEMA-002', 'schema is not loaded');
    }
    return this.schemaValue;
  }

  get mode(): 'stream' | 'paged' | 'json' {
    return this.modeValue;
  }

  async open(options: OpenOptions): Promise<void> {
    if (this.aborted) {
      throw new SdkError('SCS-NET-006', 'session aborted');
    }
    const mode = options.mode ?? 'auto';
    if (mode === 'paged') {
      await this.startPaged(this.startOffset);
      this.opened = true;
      return;
    }

    const attempts = this.config.retry.perFrame + 1;
    let lastError: SdkError | null = null;
    for (let attempt = 0; attempt < attempts; attempt += 1) {
      try {
        await withTimeout(this.startStream(this.startOffset), this.config.firstFrameTimeoutMs);
        this.opened = true;
        return;
      } catch (error) {
        if (error instanceof TimeoutMarker) {
          this.abortStream();
          lastError = new SdkError('SCS-NET-004', error.message);
          break;
        }
        const sdkError = toSdkError(error);
        lastError = sdkError;
        if (sdkError.code === 'SCS-NET-006') {
          throw sdkError;
        }
        if (!this.shouldRetry(sdkError) || attempt + 1 >= attempts || !this.budget.trySpend()) {
          break;
        }
        await sleep(this.backoff(attempt + 1));
      }
    }

    const canPaged = this.canFallbackPaged();
    if (canPaged) {
      await this.startPaged(this.startOffset);
      this.opened = true;
      return;
    }
    if (lastError?.code === 'SCS-NET-004' && this.config.fallback === 'none') {
      throw new SdkError('SCS-FALLBACK-004', 'streaming disabled and fallback is none');
    }
    throw lastError ?? new SdkError('SCS-FALLBACK-003', 'open failed');
  }

  async next(): Promise<FrameResult | null> {
    if (this.aborted) {
      return null;
    }
    if (this.failure !== null) {
      throw this.failure;
    }
    const item = this.queue.shift();
    if (item !== undefined) {
      this.signalDrain();
      return item;
    }
    if (this.finished) {
      return null;
    }
    this.signalDrain();
    return await new Promise<FrameResult | null>((resolve, reject) => {
      this.waiters.push({ resolve, reject });
    });
  }

  async *frames(): AsyncIterable<DecodedFrame> {
    for (;;) {
      const result = await this.next();
      if (result === null) {
        return;
      }
      yield result.frame;
    }
  }

  abort(_reason = 'client_abort'): void {
    if (this.aborted) {
      return;
    }
    this.aborted = true;
    this.abortStream();
    this.finished = true;
    for (const waiter of this.waiters.splice(0)) {
      waiter.resolve(null);
    }
    this.ready?.reject(new SdkError('SCS-NET-006', 'aborted'));
  }

  async retry(options: { fromRow?: number; mode?: 'auto' | 'paged' } = {}): Promise<void> {
    if (this.aborted) {
      throw new SdkError('SCS-NET-006', 'session aborted');
    }
    this.abortStream();
    this.decoder.reset();
    this.queue = [];
    this.headersByKey.clear();
    this.pendingDecodes = 0;
    this.failure = null;
    this.finished = false;
    this.finishRequested = false;
    this.degrading = false;
    const from = Math.max(0, options.fromRow ?? this.lastDecodedRow);
    this.modeValue = 'paged';
    await this.startPaged(from);
  }

  close(): void {
    this.abort('close');
    this.decoder.dispose();
  }

  private attach(signal: AbortSignal | undefined): void {
    this.decoder.setHandlers(this.handlers());
    if (signal === undefined) {
      return;
    }
    if (signal.aborted) {
      this.abort('signal');
      return;
    }
    signal.addEventListener('abort', () => this.abort('signal'), { once: true });
  }

  private handlers(): DecoderHandlers {
    return {
      onSchemaReady: (event: SchemaReadyEvent) => {
        try {
          this.schemaValue = schemaFromReady(event);
          this.cache.set(this.schemaValue);
        } catch (error) {
          this.fail(toSdkError(error));
        }
      },
      onFrameDecoded: (event: WorkerFrameDecoded) => {
        this.pendingDecodes = Math.max(0, this.pendingDecodes - 1);
        this.lastDecodedRow = Math.max(
          this.lastDecodedRow,
          event.rowOffset + event.rowCount,
        );
        const frame = this.mapDecoded(event);
        const key = `${event.rowOffset}:${event.rowCount}`;
        const result: FrameResult = {
          header: this.headersByKey.get(key),
          frame,
          meta: {
            compressedBytes: Math.max(0, event.byteLength - 36),
            decompressMs: event.timing.inflateMs,
            decodeMs: event.timing.parseMs + event.timing.restoreMs,
          },
        };
        this.enqueue(result);
        this.ready?.resolve();
        if (this.pendingDecodes === 0) {
          this.pageSettled?.resolve();
        }
        this.maybeFinish();
      },
      onServerError: (event) => {
        this.fail(fromWireCode(event.code, event.message));
      },
      onEnd: (event) => {
        if (event.reason === 'error') {
          this.fail(new SdkError('SCS-FALLBACK-002', 'stream ended with reason=error'));
          return;
        }
        this.requestFinish();
      },
      onError: (event) => {
        this.pendingDecodes = Math.max(0, this.pendingDecodes - 1);
        const error = fromWireCode(event.code, event.message);
        this.pageSettled?.reject(error);
        this.pageSettled = null;
        this.fail(error);
      },
    };
  }

  private mapDecoded(event: WorkerFrameDecoded): DecodedFrame {
    let columns = event.columns.map((column) => column as unknown as ColumnView);
    if (this.columnsFilter !== null) {
      columns = columns.filter((column) => this.columnsFilter?.has(column.name));
    }
    const schemaHash = event.frameKey.split(':')[0] ?? '';
    return {
      frameKey: event.frameKey,
      frameIndex: event.frameIndex,
      rowOffset: event.rowOffset,
      rowCount: event.rowCount,
      columns,
      schemaHash,
    };
  }

  private enqueue(result: FrameResult): void {
    const waiter = this.waiters.shift();
    if (waiter !== undefined) {
      waiter.resolve(result);
      return;
    }
    this.queue.push(result);
  }

  private signalDrain(): void {
    if (this.queue.length < this.config.window.after + 1) {
      for (const resolve of this.drainWaiters.splice(0)) {
        resolve();
      }
    }
  }

  private waitForWindow(): Promise<void> {
    if (this.queue.length < this.config.window.after + 1) {
      return Promise.resolve();
    }
    return new Promise<void>((resolve) => this.drainWaiters.push(resolve));
  }

  private requestFinish(): void {
    this.finishRequested = true;
    this.maybeFinish();
  }

  private maybeFinish(): void {
    if (!this.finishRequested || this.pendingDecodes > 0 || this.finished) {
      return;
    }
    this.finished = true;
    this.ready?.resolve();
    for (const waiter of this.waiters.splice(0)) {
      waiter.resolve(null);
    }
  }

  private async startStream(from: number): Promise<void> {
    if (this.aborted) {
      throw new SdkError('SCS-NET-006', 'session aborted');
    }
    this.modeValue = 'stream';
    this.ready = new Deferred<void>();
    this.ready.promise.catch(() => undefined);
    void this.runStream(from);
    return this.ready.promise;
  }

  private async runStream(from: number): Promise<void> {
    const controller = new AbortController();
    this.controller = controller;
    const query = new URLSearchParams({ from: String(Math.max(0, from)) });
    const headers: Record<string, string> = { Accept: STREAM_ACCEPT };
    if (this.schemaValue !== null) {
      headers['X-Speedteam-Schema-Hash'] = this.schemaValue.schemaHash.padStart(16, '0');
    }
    const url = `${this.config.baseUrl}/api/v2/datasets/${encodeURIComponent(this.dataset)}/stream?${query}`;

    let response: Response;
    try {
      response = await fetch(url, { headers, cache: 'no-store', signal: controller.signal });
    } catch (error) {
      if (controller.signal.aborted) {
        return;
      }
      this.fail(new SdkError('SCS-NET-001', error instanceof Error ? error.message : String(error), {}, error));
      return;
    }
    if (!response.ok) {
      this.fail(await this.httpError(response));
      return;
    }
    const contentType = response.headers.get('content-type') ?? '';
    if (!contentType.startsWith('application/vnd.speedteam.arrow-stream')) {
      this.fail(new SdkError('SCS-NET-003', `unexpected content-type: ${contentType}`));
      return;
    }
    const rowsTotal = Number(response.headers.get('x-speedteam-rows-total') ?? '0');
    if (!Number.isFinite(rowsTotal)) {
      this.fail(new SdkError('SCS-NET-003', 'invalid X-Speedteam-Rows-Total header'));
      return;
    }
    if (response.body === null) {
      this.fail(new SdkError('SCS-FALLBACK-001', 'response.body is unavailable'));
      return;
    }

    const reader = response.body.getReader();
    this.reader = reader;
    const parser = new FrameStreamParser();
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) {
          if (this.controller === controller && !controller.signal.aborted) {
            this.requestFinish();
          }
          return;
        }
        for (const frame of parser.push(value)) {
          this.consume(frame);
        }
        await this.waitForWindow();
      }
    } catch (error) {
      if (controller.signal.aborted || this.aborted) {
        return;
      }
      this.fail(toSdkError(error));
    }
  }

  private consume(frame: StreamFrame): void {
    if (frame.header.frameType === 3) {
      return;
    }
    if (frame.prefix === null) {
      return;
    }
    if (frame.header.frameType === 2) {
      this.pendingDecodes += 1;
      this.headersByKey.set(
        `${frame.header.rowOffset}:${frame.header.rowCount}`,
        frame.header,
      );
    }
    this.decoder.push(frame);
  }

  private async startPaged(from: number): Promise<void> {
    if (this.aborted) {
      throw new SdkError('SCS-NET-006', 'session aborted');
    }
    this.modeValue = 'paged';
    this.ready = new Deferred<void>();
    this.ready.promise.catch(() => undefined);
    void this.runPaged(from);
    return this.ready.promise;
  }

  private async runPaged(from: number): Promise<void> {
    let offset = Math.max(0, from);
    try {
      for (;;) {
        if (this.aborted) {
          return;
        }
        const page = await this.fetchWithRetry(offset);
        if (page.dataFrames === 0) {
          this.requestFinish();
          return;
        }
        offset += page.rows;
        await this.waitForWindow();
      }
    } catch (error) {
      this.failFallback(toSdkError(error));
    }
  }

  private async fetchWithRetry(offset: number): Promise<FramesPage> {
    let attempt = 0;
    for (;;) {
      try {
        return await this.fetchPageAndDecode(offset);
      } catch (error) {
        const sdkError = toSdkError(error);
        if (
          this.shouldRetry(sdkError) &&
          attempt < this.config.retry.perFrame &&
          this.budget.trySpend()
        ) {
          attempt += 1;
          await sleep(this.backoff(attempt));
          continue;
        }
        throw sdkError;
      }
    }
  }

  /** 拉一页并把 DATA 帧解码完成后再返回；解码错误会拒绝，供帧级重试。 */
  private async fetchPageAndDecode(offset: number): Promise<FramesPage> {
    const page = await fetchFramesPage({
      baseUrl: this.config.baseUrl,
      dataset: this.dataset,
      offset,
      frameRows: 2_000,
      cachedSchemaHash: this.schemaValue?.schemaHash ?? null,
    });
    if (page.dataFrames === 0) {
      return page;
    }
    const settled = new Deferred<void>();
    this.pageSettled = settled;
    for (const frame of page.frames) {
      this.consume(frame);
    }
    try {
      await settled.promise;
    } finally {
      if (this.pageSettled === settled) {
        this.pageSettled = null;
      }
    }
    return page;
  }

  private async httpError(response: Response): Promise<SdkError> {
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
    return fromWireCode(code, message, { httpStatus: status });
  }

  private shouldRetry(error: SdkError): boolean {
    if (!error.retryable) {
      return false;
    }
    const status = error.context.httpStatus;
    return status === undefined || status >= 500;
  }

  private backoff(attempt: number): number {
    const base = this.config.retry.backoffMs * 2 ** Math.max(0, attempt - 1);
    if (!this.config.retry.jitter) {
      return base;
    }
    return base + Math.floor(Math.random() * 100);
  }

  private canFallbackPaged(): boolean {
    return this.config.fallback === 'auto' || this.config.fallback === 'paged' || this.config.fallback === 'json';
  }

  private fail(error: SdkError): void {
    if (this.aborted || this.finished || error.code === 'SCS-NET-006') {
      return;
    }
    if (this.opened && this.modeValue === 'stream' && this.shouldRetry(error) && this.budget.trySpend()) {
      this.degrade();
      return;
    }
    if (this.opened && this.modeValue === 'stream' && this.canFallbackPaged()) {
      this.degrade();
      return;
    }
    this.terminal(error);
  }

  private failFallback(error: SdkError): void {
    if (this.aborted || this.finished) {
      return;
    }
    const code =
      error.code === 'SCS-FALLBACK-003' || this.config.fallback === 'json'
        ? 'SCS-FALLBACK-003'
        : 'SCS-FALLBACK-002';
    this.terminal(new SdkError(code, error.message, error.context, error));
  }

  private degrade(): void {
    if (this.degrading || this.aborted) {
      return;
    }
    this.degrading = true;
    this.abortStream();
    this.finished = false;
    this.finishRequested = false;
    void this.runPaged(this.lastDecodedRow);
  }

  private terminal(error: SdkError): void {
    this.failure = error;
    this.finished = true;
    this.abortStream();
    this.ready?.reject(error);
    for (const waiter of this.waiters.splice(0)) {
      waiter.reject(error);
    }
  }

  private abortStream(): void {
    this.controller?.abort();
    this.controller = null;
    if (this.reader !== null) {
      void this.reader.cancel().catch(() => undefined);
      this.reader = null;
    }
  }
}

export function createStreamClient(config?: Partial<ClientConfig>): StreamClient {
  const resolved = resolveConfig(config);
  return {
    async open(dataset: string, options: OpenOptions = {}): Promise<StreamSession> {
      const decoder = options.decoder ?? createArrowDecoder(resolved.decoder);
      const session = new StreamSessionImpl(resolved, dataset, options, decoder);
      try {
        await session.open(options);
      } catch (error) {
        session.close();
        throw toSdkError(error);
      }
      return session;
    },
  };
}
