/**
 * `@speedteam/decode-worker` 公共出口。
 */

export { collectTransferables, DecoderClient } from './client.ts';
export type {
  DecodeErrorEvent,
  DecoderHandlers,
  EndEvent,
  FrameDecodedEvent,
  SchemaReadyEvent,
  ServerErrorEvent,
} from './client.ts';
export { crc32, crc32Parts, payloadPrefixBytes } from './checksum.ts';
export { FrameDecoder } from './dispatch.ts';
export { DecodeError } from './errors.ts';
export { inflateZstd } from './inflate.ts';
export { buildColumns } from './recordBatch.ts';
export { restoreDelta32, restoreDelta64 } from './restore/delta.ts';
export { logicalTypeOf, parseSchemaPayload, splitSchemaPayload } from './schemaParser.ts';
export type {
  DecodedColumnWire,
  FramePrefix,
  FrameTiming,
  MainToWorker,
  ParsedSchema,
  WorkerToMain,
} from './types.ts';
export { startDecodeWorker } from './worker.ts';
