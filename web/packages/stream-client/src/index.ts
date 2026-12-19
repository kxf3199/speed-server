/**
 * `@speedteam/stream-client` 公共出口（协议与数据层，不含 UI）。
 *
 * 稳定级别见 README：`createStreamClient` / `ERROR_CATALOG` 为「0.x 可能破坏」，
 * 其余入口为 staging；wire 类型来自 `./generated`（计划稳定）。
 */

export { createStreamClient, RetryBudget, STREAM_ACCEPT } from './client.ts';
export type {
  ClientConfig,
  DecodedFrame,
  DegradeSignal,
  FrameResult,
  OpenOptions,
  RetryConfig,
  RetryState,
  StreamClient,
  StreamSession,
} from './client.ts';

export { createArrowDecoder } from './decoder.ts';
export type {
  ArrowDecoder,
  ArrowDecoderOptions,
  DecodeDegradedInfo,
  DecodeEnvironment,
  DecoderHandlers,
} from './decoder.ts';

export {
  ERROR_CATALOG,
  SdkError,
  catalogSize,
  fromWireCode,
  isSdkErrorCode,
  toSdkError,
} from './errors.ts';
export type { ErrorLayer, ErrorMeta, SdkErrorCode, SdkErrorContext } from './errors.ts';

export { FrameStreamParser } from './frameStream.ts';
export type { StreamFrame } from './frameStream.ts';

export { FRAMES_ACCEPT, fetchFramesPage, parseFramesResponse } from './frames.ts';
export type { FramesPage, FramesPageRequest, ParsedFramesResponse } from './frames.ts';

export {
  DEFAULT_FRAME_BUDGET_BYTES,
  FAST_SCROLL_SCREENS_PER_SECOND,
  FrameWindow,
  MAX_RETAINED_FRAMES,
  PREFETCH_FRAMES_FAST,
  PREFETCH_FRAMES_NORMAL,
  PrefetchController,
  WINDOW_RADIUS,
  estimateScreensPerSecond,
} from './prefetch.ts';
export type { WindowFrame } from './prefetch.ts';

export {
  SUPPORTED_SCHEMA_VERSIONS,
  getSchemaCache,
  loadSchema,
  schemaFromReady,
} from './schema.ts';
export type { CachedSchema, LoadSchemaInput, SchemaCache } from './schema.ts';

export * from './generated.ts';
