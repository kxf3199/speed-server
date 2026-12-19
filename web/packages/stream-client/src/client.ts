/**
 * 流客户端（契约 §4.1–§4.5，staging；重试口径按 ADR v1.4）。
 *
 * - `/stream` 单请求 chunked；主线程只解帧头/前缀，解码交给 Worker；
 * - 流式连接不重开：流内可重试错误关闭连接，从最后完整帧的
 *   `row_offset + row_count` 切到 `/frames`，整个会话只切一次（不计预算）；
 * - `/frames` 每帧最多 1 次重试（共 2 次尝试），仅限可重试错误；
 * - 整表会话共享 3 次重试预算；耗尽后进入 JSON 降级状态并发信号
 *   （服务端 `/api/v1` 尚未接线，这里只做状态与信号，不请求任何端点）；
 * - 5 s 首帧超时直接走分页，流→分页切换、abort、超时都不计预算；
 * - 非可重试：4xx、SCHEMA_VERSION_UNSUPPORTED、SCHEMA_HASH_MISMATCH、PROTOCOL_*。
 */

import { makeFrameKey, type ColumnView, type FrameWireHeader } from '@speedteam/protocol-ts';
import type {
  DecoderHandlers,
  FrameDecodedEvent as WorkerFrameDecoded,
  SchemaReadyEvent,
} from '@speedteam/decode-worker';

import { createArrowDecoder, type ArrowDecoder, type DecodeDegradedInfo } from './decoder.ts';
import { SdkError, fromWireCode, toSdkError, parseCodecId } from './errors.ts';
import { FrameStreamParser, type StreamFrame } from './frameStream.ts';
import { fetchFramesPage, type FramesPage } from './frames.ts';
import {
  DEFAULT_FRAME_BUDGET_BYTES,
  FrameWindow,
  PrefetchController,
} from './prefetch.ts';
import { schemaFromReady, getSchemaCache, type CachedSchema, type SchemaCache } from './schema.ts';

export const STREAM_ACCEPT = 'application/vnd.speedteam.arrow-stream;v=1';
const FRAME_ROWS = 2_000;

export interface RetryConfig {
  /** 单帧最多重试次数，默认 1（共 2 次尝试）。 */
  perFrame?: number;
  /** 整表会话共享重试预算，默认 3。 */
  total?: number;
  backoffMs?: number;
  jitter?: boolean;
}

/** 会话重试状态快照（替换旧的单个 retried 标志）。 */
export interface RetryState {
  /** frameKey → 已重试次数。 */
  frameAttempts: Record<string, number>;
  /** 整表已消耗的重试次数。 */
  globalRetries: number;
  /** 整表预算上限。 */
  total: number;
  exhausted: boolean;
}

export interface DegradeSignal {
  reason: 'retry_budget_exhausted';
  state: RetryState;
  lastError: SdkError;
}

export interface ClientConfig {
  baseUrl?: string;
  firstFrameTimeoutMs?: number;
  fallback?: 'auto' | 'paged' | 'json' | 'none';
  retry?: RetryConfig;
  decoder?: { worker?: boolean; workerUrl?: string };
  /** 帧窗口内存预算（字节），默认 128 MiB；超出先释放不可见帧，仍不足报 SCS-DECODE-005。 */
  frameBudgetBytes?: number;
  /** 预算耗尽、进入 JSON 降级时触发（仅状态与信号，不发请求）。 */
  onDegrade?: (signal: DegradeSignal) => void;
  /** Worker 创建失败转主线程解码时触发（SCS-DECODE-004，降级必须可观测）。 */
  onDecodeDegraded?: (info: DecodeDegradedInfo) => void;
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
  /** 当前重试状态（frameAttempts + globalRetries）。 */
  readonly retryState: RetryState;
  /** 是否已进入 JSON 降级状态。 */
  readonly degraded: boolean;
  readonly degradeSignal: DegradeSignal | null;
  /** Worker 降级到主线程解码的信息（SCS-DECODE-004）；未降级为 null。 */
  readonly decodeDegraded: DecodeDegradedInfo | null;
  /** 流→分页切换的触发原因（首帧超时为 SCS-NET-004）；未切换为 null。 */
  readonly switchReason: SdkError | null;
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
  decoder: { worker?: boolean; workerUrl?: string };
  frameBudgetBytes: number;
  onDegrade?: (signal: DegradeSignal) => void;
  onDecodeDegraded?: (info: DecodeDegradedInfo) => void;
}

/** 帧级重试预算：每帧 1 次、整表 3 次共享（ADR v1.4）。 */
export class RetryBudget {
  readonly perFrame: number;
  readonly total: number;
  private readonly attempts = new Map<string, number>();
  private used = 0;

  constructor(perFrame: number, total: number) {
    this.perFrame = perFrame;
    this.total = total;
  }

  get globalRetries(): number {
    return this.used;
  }

  get remaining(): number {
    return Math.max(0, this.total - this.used);
  }

  get exhausted(): boolean {
    return this.used >= this.total;
  }

  attemptsFor(frameKey: string): number {
    return this.attempts.get(frameKey) ?? 0;
  }

  /** 该帧是否还能重试（帧额度与整表预算都满足）。 */
  canRetry(frameKey: string): boolean {
    return !this.exhausted && this.attemptsFor(frameKey) < this.perFrame;
  }

  /** 记一次重试；不满足条件时不计数并返回 false。 */
  recordRetry(frameKey: string): boolean {
    if (!this.canRetry(frameKey)) {
      return false;
    }
    this.attempts.set(frameKey, this.attemptsFor(frameKey) + 1);
    this.used += 1;
    return true;
  }

  snapshot(): RetryState {
    return {
      frameAttempts: Object.fromEntries(this.attempts),
      globalRetries: this.used,
      total: this.total,
      exhausted: this.exhausted,
    };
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

/** 内部信号：整表预算耗尽，需进入 JSON 降级。 */
class BudgetExhausted extends Error {
  readonly cause: SdkError;

  constructor(cause: SdkError) {
    super('retry budget exhausted');
    this.name = 'BudgetExhausted';
    this.cause = cause;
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

/** 估算一帧解码后占用的字节数（各列 buffer 之和）。 */
function estimateDecodedBytes(event: WorkerFrameDecoded): number {
  let total = 0;
  const addBuffer = (value: unknown): void => {
    const bytes = (value as { byteLength?: number } | null)?.byteLength;
    if (typeof bytes === 'number') {
      total += bytes;
    }
  };
  for (const column of event.columns) {
    const values = column.values as unknown;
    if (Array.isArray(values)) {
      for (const item of values) {
        addBuffer(item);
      }
    } else if (values !== null && values !== undefined) {
      addBuffer(values);
    }
    if (column.utf8) {
      addBuffer(column.utf8.offsets);
      addBuffer(column.utf8.bytes);
    }
    if (column.validity) {
      addBuffer(column.validity);
    }
    if (column.raw) {
      for (const buffer of column.raw.buffers) {
        addBuffer(buffer);
      }
    }
  }
  return total;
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
  const frameBudgetBytes = config?.frameBudgetBytes ?? DEFAULT_FRAME_BUDGET_BYTES;
  if (!Number.isFinite(frameBudgetBytes) || frameBudgetBytes <= 0) {
    throw new SdkError('SCS-FRAME-007', 'frameBudgetBytes must be positive');
  }
  return {
    baseUrl: (config?.baseUrl ?? '').replace(/\/$/, ''),
    firstFrameTimeoutMs,
    fallback: config?.fallback ?? 'auto',
    retry,
    decoder: config?.decoder ?? {},
    frameBudgetBytes,
    onDegrade: config?.onDegrade,
    onDecodeDegraded: config?.onDecodeDegraded,
  };
}

class StreamSessionImpl implements StreamSession {
  private readonly config: ResolvedConfig;
  private readonly dataset: string;
  private readonly columnsFilter: Set<string> | null;
  private readonly decoder: ArrowDecoder;
  private readonly cache: SchemaCache;
  private readonly budget: RetryBudget;
  private readonly prefetch = new PrefetchController();
  private readonly retained = new FrameWindow();
  private controller: AbortController | null = null;
  private reader: ReadableStreamDefaultReader<Uint8Array> | null = null;
  private modeValue: 'stream' | 'paged' | 'json' = 'stream';
  private schemaValue: CachedSchema | null = null;
  private queue: FrameResult[] = [];
  private waiters: Array<{ resolve: (value: FrameResult | null) => void; reject: (error: SdkError) => void }> = [];
  private drainWaiters: Array<() => void> = [];
  private headersByKey = new Map<string, FrameWireHeader>();
  private inFlight: Array<{ key: string; rowOffset: number; rowCount: number }> = [];
  private pendingDecodes = 0;
  private pageSettled: Deferred<void> | null = null;
  private finishRequested = false;
  private finished = false;
  private aborted = false;
  private opening = false;
  private failure: SdkError | null = null;
  private ready: Deferred<void> | null = null;
  /** 最后一个已解码帧的结束行，中断后从这里走 /frames。 */
  private lastDecodedRow = 0;
  /** 整个会话是否已做过流→分页切换（只切一次）。 */
  private switched = false;
  private sawEnd = false;
  /** 最近一次解码失败对应的 frameKey（用于按帧计重试）。 */
  private failedFrameKey: string | null = null;
  private degradeSignalValue: DegradeSignal | null = null;
  private decodeDegradedValue: DecodeDegradedInfo | null = null;
  private switchReasonValue: SdkError | null = null;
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
    if (decoder.degraded !== null) {
      // 降级必须可观测：建会话即发一次 decode-degraded，业务可上报/提示变慢。
      this.decodeDegradedValue = decoder.degraded;
      config.onDecodeDegraded?.(decoder.degraded);
    }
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

  get retryState(): RetryState {
    return this.budget.snapshot();
  }

  get degraded(): boolean {
    return this.modeValue === 'json';
  }

  get degradeSignal(): DegradeSignal | null {
    return this.degradeSignalValue;
  }

  get decodeDegraded(): DecodeDegradedInfo | null {
    return this.decodeDegradedValue;
  }

  get switchReason(): SdkError | null {
    return this.switchReasonValue;
  }

  async open(options: OpenOptions): Promise<void> {
    if (this.aborted) {
      throw new SdkError('SCS-NET-006', 'session aborted');
    }
    const mode = options.mode ?? 'auto';
    if (mode === 'paged') {
      await this.startPaged(this.startOffset);
      return;
    }

    this.opening = true;
    try {
      await withTimeout(this.startStream(this.startOffset), this.config.firstFrameTimeoutMs);
      return;
    } catch (error) {
      if (this.aborted) {
        throw new SdkError('SCS-NET-006', 'session aborted');
      }
      if (error instanceof TimeoutMarker) {
        // 首帧超时：直接走分页，不计重试预算；原因对外可观测（SCS-NET-004）。
        this.switchReasonValue = new SdkError(
          'SCS-NET-004',
          `first frame timeout after ${error.timeoutMs} ms`,
        );
        this.abortStream();
      } else {
        const sdkError = toSdkError(error);
        if (sdkError.code === 'SCS-NET-006') {
          throw sdkError;
        }
        if (!this.shouldRetry(sdkError)) {
          throw sdkError;
        }
        this.abortStream();
      }
      if (!this.canFallbackPaged()) {
        throw new SdkError('SCS-FALLBACK-004', 'streaming disabled and fallback is none');
      }
      // 流→分页切换不计预算；已解出的帧不重复拉取。
      await this.startPaged(Math.max(this.startOffset, this.lastDecodedRow));
      return;
    } finally {
      this.opening = false;
    }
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
      this.markConsumed(item);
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
    this.retained.clear();
    this.prefetch.reset();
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
    this.inFlight = [];
    this.pendingDecodes = 0;
    this.failedFrameKey = null;
    this.retained.clear();
    this.prefetch.reset();
    this.failure = null;
    this.finished = false;
    this.finishRequested = false;
    this.switched = true;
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
        this.removeInFlight(event.frameKey, event.rowOffset, event.rowCount);
        this.lastDecodedRow = Math.max(
          this.lastDecodedRow,
          event.rowOffset + event.rowCount,
        );
        const bytes = estimateDecodedBytes(event);
        if (!this.acceptFrameBytes(bytes)) {
          return;
        }
        const frame = this.mapDecoded(event);
        this.retained.push({
          frameKey: frame.frameKey,
          rowOffset: frame.rowOffset,
          rowCount: frame.rowCount,
          bytes,
        });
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
        const error = fromWireCode(event.code, event.message);
        if (this.pageSettled !== null) {
          this.pageSettled.reject(error);
          this.pageSettled = null;
          return;
        }
        this.fail(error);
      },
      onEnd: (event) => {
        if (event.reason === 'error') {
          this.fail(new SdkError('SCS-FALLBACK-002', 'stream ended with reason=error'));
          return;
        }
        if (this.modeValue === 'paged') {
          // /frames 每页都带 END；会话结束由「该页无 DATA」决定。
          return;
        }
        if (this.failedFrameKey !== null) {
          // 同一响应内已有帧失败：END 不作为成功完成信号，交给重试/降级逻辑。
          return;
        }
        this.requestFinish();
      },
      onError: (event) => {
        this.pendingDecodes = Math.max(0, this.pendingDecodes - 1);
        const pending = this.takeInFlight(event.frameKey, undefined);
        this.failedFrameKey = pending?.key ?? event.frameKey ?? null;
        const codecId = event.codecId === undefined ? undefined : parseCodecId(String(event.codecId));
        const context = {
          ...(codecId === undefined ? {} : { codecId }),
          ...(event.codecProfileVersion === undefined
            ? {}
            : { codecProfileVersion: event.codecProfileVersion }),
        };
        // 只有「Worker 失败后降级到主线程」这条路径把解码失败收敛成 SCS-DECODE-002；
        // 显式 `worker: false`（调试/测试）仍保留 wire 码映射与重试语义。
        const error =
          this.decoder.kind === 'inline' && this.decoder.degraded !== null
            ? new SdkError(
                'SCS-DECODE-002',
                `${event.code}: ${event.message}`,
                context,
              )
            : fromWireCode(event.code, event.message, context);
        if (this.pageSettled !== null) {
          this.pageSettled.reject(error);
          this.pageSettled = null;
          return;
        }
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

  /**
   * 单帧内存预算（SCS-DECODE-005）：先释放不可见帧，仍不足则终止并带上
   * `requiredBytes` / `availableBytes`。
   */
  private acceptFrameBytes(bytes: number): boolean {
    const limit = this.config.frameBudgetBytes;
    if (bytes > limit) {
      this.raiseDecodeBudget(bytes, limit, `frame requires ${bytes} B, window budget is ${limit} B`);
      return false;
    }
    let available = limit - this.retained.totalBytes;
    if (bytes > available) {
      // 先按 ±3 窗口淘汰不可见帧，再进一步释放最远的保留帧。
      this.retained.evict();
      available = limit - this.retained.totalBytes;
      while (bytes > available && this.retained.evictFarthest()) {
        available = limit - this.retained.totalBytes;
      }
    }
    if (bytes > available) {
      const reported = Math.max(0, available);
      this.raiseDecodeBudget(
        bytes,
        reported,
        `frame requires ${bytes} B, only ${reported} B available after releasing invisible frames`,
      );
      return false;
    }
    return true;
  }

  private raiseDecodeBudget(requiredBytes: number, availableBytes: number, detail: string): void {
    const error = new SdkError('SCS-DECODE-005', detail, { requiredBytes, availableBytes });
    if (this.pageSettled !== null) {
      this.pageSettled.reject(error);
      this.pageSettled = null;
      return;
    }
    this.fail(error);
  }

  private removeInFlight(frameKey: string, rowOffset: number, rowCount: number): void {    const index = this.inFlight.findIndex(
      (item) => item.key === frameKey || (item.rowOffset === rowOffset && item.rowCount === rowCount),
    );
    if (index >= 0) {
      this.inFlight.splice(index, 1);
    }
  }

  private takeInFlight(
    frameKey: string | undefined,
    rowOffset: number | undefined,
  ): { key: string; rowOffset: number; rowCount: number } | null {
    if (frameKey !== undefined) {
      const index = this.inFlight.findIndex((item) => item.key === frameKey);
      if (index >= 0) {
        return this.inFlight.splice(index, 1)[0] ?? null;
      }
    }
    if (rowOffset !== undefined) {
      const index = this.inFlight.findIndex((item) => item.rowOffset === rowOffset);
      if (index >= 0) {
        return this.inFlight.splice(index, 1)[0] ?? null;
      }
    }
    return this.inFlight.shift() ?? null;
  }

  private enqueue(result: FrameResult): void {
    const waiter = this.waiters.shift();
    if (waiter !== undefined) {
      this.markConsumed(result);
      waiter.resolve(result);
      return;
    }
    this.queue.push(result);
  }

  /** 消费一帧：更新预取目标与 ±3 帧保留窗口。 */
  private markConsumed(result: FrameResult): void {
    this.prefetch.onConsume(result.frame.rowOffset, result.frame.rowCount);
    this.retained.advanceTo(result.frame.frameKey);
  }

  private signalDrain(): void {
    if (this.queue.length < this.prefetch.targetFrames) {
      for (const resolve of this.drainWaiters.splice(0)) {
        resolve();
      }
    }
  }

  private waitForWindow(): Promise<void> {
    if (this.queue.length < this.prefetch.targetFrames) {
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
    this.sawEnd = false;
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
            if (this.sawEnd) {
              this.requestFinish();
            } else {
              // 截断：没有 END 帧即视为可重试的流中断。
              this.fail(new SdkError('SCS-FRAME-004', 'stream closed before END frame'));
            }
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
      this.inFlight.push({
        key: makeFrameKey(frame.prefix.schemaHash, frame.header.rowOffset, frame.header.rowCount),
        rowOffset: frame.header.rowOffset,
        rowCount: frame.header.rowCount,
      });
    }
    if (frame.header.frameType === 5) {
      this.sawEnd = true;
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
        this.failedFrameKey = null;
        const page = await this.fetchWithRetry(offset);
        if (page.dataFrames === 0) {
          this.requestFinish();
          return;
        }
        offset += page.rows;
        await this.waitForWindow();
      }
    } catch (error) {
      if (this.aborted) {
        return;
      }
      if (error instanceof BudgetExhausted) {
        this.enterJsonFallback(error.cause);
        return;
      }
      this.failFallback(toSdkError(error));
    }
  }

  private async fetchWithRetry(offset: number): Promise<FramesPage> {
    for (;;) {
      try {
        return await this.fetchPageAndDecode(offset);
      } catch (error) {
        const sdkError = toSdkError(error);
        if (this.aborted || sdkError.code === 'SCS-NET-006') {
          throw sdkError;
        }
        if (!this.shouldRetry(sdkError)) {
          throw sdkError;
        }
        const frameKey = this.failedFrameKey ?? this.pendingFrameKey(offset);
        if (this.budget.canRetry(frameKey)) {
          const attempt = this.budget.attemptsFor(frameKey) + 1;
          this.budget.recordRetry(frameKey);
          this.failedFrameKey = null;
          await sleep(this.backoff(attempt));
          if (this.aborted) {
            throw new SdkError('SCS-NET-006', 'aborted');
          }
          continue;
        }
        if (this.budget.exhausted) {
          throw new BudgetExhausted(sdkError);
        }
        // 单帧额度用完但整表预算未尽：按分页失败终止。
        throw sdkError;
      }
    }
  }

  private pendingFrameKey(offset: number): string {
    const hash = this.schemaValue?.schemaHash ?? '';
    let prefix = 0n;
    if (hash !== '') {
      try {
        prefix = BigInt(`0x${hash}`);
      } catch {
        prefix = 0n;
      }
    }
    return makeFrameKey(prefix, offset, 0);
  }

  /** 拉一页并把 DATA 帧解码完成后再返回；解码错误会拒绝，供帧级重试。 */
  private async fetchPageAndDecode(offset: number): Promise<FramesPage> {
    const page = await fetchFramesPage({
      baseUrl: this.config.baseUrl,
      dataset: this.dataset,
      offset,
      frameRows: FRAME_ROWS,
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
    if (status !== undefined && status >= 400 && status < 500) {
      return false;
    }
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
    if (this.opening && this.ready !== null && !this.ready.settled) {
      // 打开阶段尚未拿到首帧：交给 open() 决定（超时/可重试 → 分页，其余 → 终止）。
      if (this.shouldRetry(error)) {
        this.switchReasonValue = this.switchReasonValue ?? error;
      }
      this.ready.reject(error);
      return;
    }
    if (
      this.modeValue === 'stream' &&
      this.shouldRetry(error) &&
      this.canFallbackPaged() &&
      !this.switched
    ) {
      this.switchReasonValue = this.switchReasonValue ?? error;
      this.switchToPaged(this.lastDecodedRow);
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

  /** 流内可重试错误：关闭连接，从最后完整帧下一行切到 /frames，只切一次。 */
  private switchToPaged(from: number): void {
    if (this.switched || this.aborted || this.modeValue === 'json') {
      return;
    }
    this.switched = true;
    this.abortStream();
    this.inFlight = [];
    this.failedFrameKey = null;
    this.pendingDecodes = 0;
    this.finishRequested = false;
    this.finished = false;
    this.modeValue = 'paged';
    this.ready = new Deferred<void>();
    this.ready.promise.catch(() => undefined);
    void this.runPaged(Math.max(0, from));
  }

  /** 预算耗尽：进入 JSON 降级状态并发出信号，不请求 /api/v1。 */
  private enterJsonFallback(error: SdkError): void {
    if (this.aborted || this.modeValue === 'json') {
      return;
    }
    this.modeValue = 'json';
    this.abortStream();
    this.finished = true;
    this.finishRequested = true;
    this.retained.clear();
    this.prefetch.reset();
    this.degradeSignalValue = {
      reason: 'retry_budget_exhausted',
      state: this.budget.snapshot(),
      lastError: error,
    };
    this.config.onDegrade?.(this.degradeSignalValue);
    this.ready?.resolve();
    for (const waiter of this.waiters.splice(0)) {
      waiter.resolve(null);
    }
  }

  private terminal(error: SdkError): void {
    this.failure = error;
    this.finished = true;
    this.abortStream();
    this.retained.clear();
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
