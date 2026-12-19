/**
 * 预取与内存窗口（SDK 内部，不对外暴露参数）。
 *
 * - 常速预取 2 帧，快速滚动（> 3 屏/s）预取 3 帧；
 * - 内存保留当前帧 ±3 帧（最多 7 帧）；
 * - 零配置：调用方不传任何窗口/预取参数。
 *
 * 说明：v0.4 规格文本把该策略归在业务/UI 侧；本轮按产品要求收进 SDK 内部，
 * 对外仍只输出顺序帧。table 的 `FrameStore` 可复用本模块的策略与常量。
 */

export const PREFETCH_FRAMES_NORMAL = 2;
export const PREFETCH_FRAMES_FAST = 3;
export const WINDOW_RADIUS = 3;
export const MAX_RETAINED_FRAMES = WINDOW_RADIUS * 2 + 1;
export const FAST_SCROLL_SCREENS_PER_SECOND = 3;

/** 由两次消费位置估算滚动速度（屏/秒），与 table 的视口估算同口径。 */
export function estimateScreensPerSecond(
  previousRow: number,
  currentRow: number,
  elapsedMs: number,
  rowsPerScreen: number,
): number {
  if (elapsedMs <= 0 || rowsPerScreen <= 0) {
    return 0;
  }
  const screens = Math.abs(currentRow - previousRow) / rowsPerScreen;
  return (screens * 1000) / elapsedMs;
}

/** 消费速率 → 预取目标（2 或 3 帧）。 */
export class PrefetchController {
  private target: 2 | 3 = PREFETCH_FRAMES_NORMAL;
  private previousRow: number | null = null;
  private previousAt = 0;

  get targetFrames(): 2 | 3 {
    return this.target;
  }

  /** 每次消费一帧后调用；帧行数作为一屏的近似。 */
  onConsume(rowOffset: number, rowCount: number, nowMs: number = Date.now()): void {
    if (this.previousRow !== null && rowCount > 0) {
      const speed = estimateScreensPerSecond(
        this.previousRow,
        rowOffset,
        nowMs - this.previousAt,
        rowCount,
      );
      this.target = speed > FAST_SCROLL_SCREENS_PER_SECOND
        ? PREFETCH_FRAMES_FAST
        : PREFETCH_FRAMES_NORMAL;
    }
    this.previousRow = rowOffset;
    this.previousAt = nowMs;
  }

  reset(): void {
    this.target = PREFETCH_FRAMES_NORMAL;
    this.previousRow = null;
    this.previousAt = 0;
  }
}

export interface WindowFrame {
  frameKey: string;
  rowOffset: number;
  rowCount: number;
  /** 该帧解码后占用的字节数（用于 SCS-DECODE-005 内存预算）。 */
  bytes?: number;
}

/** 单帧解码后仍放不下时的内存预算默认值。 */
export const DEFAULT_FRAME_BUDGET_BYTES = 128 * 1024 * 1024;

/** 当前帧 ±3 帧的保留窗口；窗口外立即释放。 */
export class FrameWindow<T extends WindowFrame = WindowFrame> {
  private readonly frames = new Map<string, T>();
  private currentKey: string | null = null;

  push(frame: T): void {
    this.frames.set(frame.frameKey, frame);
  }

  get(frameKey: string): T | undefined {
    return this.frames.get(frameKey);
  }

  get size(): number {
    return this.frames.size;
  }

  /** 窗口内所有帧的字节总数。 */
  get totalBytes(): number {
    let total = 0;
    for (const frame of this.frames.values()) {
      total += frame.bytes ?? 0;
    }
    return total;
  }

  get current(): string | null {
    return this.currentKey;
  }

  /** 把当前帧推进到指定 key，并按 ±3 帧淘汰。 */
  advanceTo(frameKey: string): number {
    this.currentKey = frameKey;
    return this.evict();
  }

  /** 保留当前帧前后各 3 帧，返回被释放的帧数。 */
  evict(): number {
    if (this.currentKey === null) {
      return 0;
    }
    const ordered = [...this.frames.values()].sort(
      (left, right) => left.rowOffset - right.rowOffset,
    );
    const center = ordered.findIndex((frame) => frame.frameKey === this.currentKey);
    if (center < 0) {
      return 0;
    }
    const keep = new Set<string>();
    for (
      let index = Math.max(0, center - WINDOW_RADIUS);
      index <= Math.min(ordered.length - 1, center + WINDOW_RADIUS);
      index += 1
    ) {
      keep.add(ordered[index].frameKey);
    }
    let evicted = 0;
    for (const frame of ordered) {
      if (!keep.has(frame.frameKey)) {
        this.frames.delete(frame.frameKey);
        evicted += 1;
      }
    }
    return evicted;
  }

  /**
   * 释放一个「最远」的保留帧（不含当前帧），供内存预算不足时进一步腾挪。
   *
   * 返回是否真的释放了帧；只剩当前帧时返回 false。
   */
  evictFarthest(): boolean {
    const entries = [...this.frames.values()];
    if (entries.length === 0) {
      return false;
    }
    if (this.currentKey === null) {
      this.frames.delete(entries[0].frameKey);
      return true;
    }
    const current = this.frames.get(this.currentKey);
    if (current === undefined) {
      return false;
    }
    let target: T | null = null;
    let targetDistance = -1;
    for (const frame of this.frames.values()) {
      if (frame.frameKey === this.currentKey) {
        continue;
      }
      const distance = Math.abs(frame.rowOffset - current.rowOffset);
      if (distance > targetDistance) {
        targetDistance = distance;
        target = frame;
      }
    }
    if (target === null) {
      return false;
    }
    this.frames.delete(target.frameKey);
    return true;
  }

  keys(): string[] {
    return [...this.frames.keys()];
  }

  clear(): void {
    this.frames.clear();
    this.currentKey = null;
  }
}
