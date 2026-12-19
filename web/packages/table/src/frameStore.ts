/**
 * 帧缓存（ADR-0001 v1.3.1 §3.8 / §5.2）。
 *
 * - 键统一为 `frameKey`，`frameIndex` 只用于单次响应内的顺序校验；
 * - 按行命中必须带当前 schema hash 前缀过滤；
 * - 内存保留当前视口所在帧 ±3 帧，最多 7 帧。
 */

import type { DecodedFrame, FrameKey, FrameStore } from './types.ts';

const MAX_RETAINED = 7;
const WINDOW_RADIUS = 3;

export class MemoryFrameStore implements FrameStore {
  private readonly frames = new Map<FrameKey, DecodedFrame>();
  private bytes = 0;
  private schemaHash: string | null = null;

  put(frame: DecodedFrame): void {
    const existing = this.frames.get(frame.frameKey);
    if (existing) {
      this.bytes -= existing.byteLength;
    }
    this.frames.set(frame.frameKey, frame);
    this.bytes += frame.byteLength;
  }

  getByKey(frameKey: FrameKey): DecodedFrame | undefined {
    return this.frames.get(frameKey);
  }

  frameAtRow(rowIndex: number, currentSchemaHash: string): DecodedFrame | undefined {
    if (rowIndex < 0) {
      return undefined;
    }
    const prefix = `${currentSchemaHash}:`;
    for (const [key, frame] of this.frames) {
      if (!key.startsWith(prefix)) {
        continue;
      }
      if (rowIndex >= frame.rowOffset && rowIndex < frame.rowOffset + frame.rowCount) {
        return frame;
      }
    }
    return undefined;
  }

  resetForSchema(schemaHash: string): void {
    this.frames.clear();
    this.bytes = 0;
    this.schemaHash = schemaHash;
  }

  evictOutsideWindow(centerRowIndex: number): number {
    const ordered = [...this.frames.values()].sort((left, right) => left.rowOffset - right.rowOffset);
    if (ordered.length <= MAX_RETAINED) {
      return 0;
    }
    let center = ordered.findIndex(
      (frame) =>
        centerRowIndex >= frame.rowOffset && centerRowIndex < frame.rowOffset + frame.rowCount,
    );
    if (center < 0) {
      center = ordered.findIndex((frame) => frame.rowOffset > centerRowIndex);
      center = center < 0 ? ordered.length - 1 : Math.max(0, center - 1);
    }
    const keep = new Set<FrameKey>();
    for (let index = Math.max(0, center - WINDOW_RADIUS); index <= Math.min(ordered.length - 1, center + WINDOW_RADIUS); index += 1) {
      keep.add(ordered[index].frameKey);
    }
    let evicted = 0;
    for (const frame of ordered) {
      if (!keep.has(frame.frameKey)) {
        this.frames.delete(frame.frameKey);
        this.bytes -= frame.byteLength;
        evicted += 1;
      }
    }
    return evicted;
  }

  get retained(): number {
    return this.frames.size;
  }

  get retainedBytes(): number {
    return this.bytes;
  }

  get currentSchemaHash(): string | null {
    return this.schemaHash;
  }

  clearFrames(): void {
    this.frames.clear();
    this.bytes = 0;
  }
}
