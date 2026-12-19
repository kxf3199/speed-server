/**
 * Worker 入口：app 侧用 `new Worker(new URL('./worker/entry.ts', import.meta.url), { type: 'module' })`
 * 包一层，再调用 `startDecodeWorker()`。
 */

import { collectTransferables } from './client.ts';
import { FrameDecoder } from './dispatch.ts';
import type { MainToWorker, WorkerToMain } from './types.ts';

interface WorkerScope {
  onmessage: ((event: MessageEvent<MainToWorker>) => void) | null;
  postMessage(message: WorkerToMain, transfer?: Transferable[]): void;
}

export function startDecodeWorker(): void {
  const scope = self as unknown as WorkerScope;
  const decoder = new FrameDecoder();

  scope.onmessage = (event: MessageEvent<MainToWorker>) => {
    for (const message of decoder.handle(event.data)) {
      scope.postMessage(message, collectTransferables(message));
    }
  };
}
