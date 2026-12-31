/**
 * SDK 的独立 Worker chunk。
 *
 * 消费方需要自己产出这个 chunk（这里是 Vite 的 `?worker&url`），
 * 再用 `decoder.workerUrl` 指给客户端；不传则 SDK 用 `new URL('./decoder.worker.ts',
 * import.meta.url)` 的默认值。
 */

import { startDecodeWorker } from '@speedteam/decode-worker';

startDecodeWorker();
