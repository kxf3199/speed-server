/**
 * 前端指标打点（ADR-0001 v1.3.1 §5.1 `lib/metrics.ts`）。
 *
 * 只做观测，不参与渲染决策。
 */

export interface MetricsSnapshot {
  firstFrameMs: number | null;
  frames: number;
  bytes: number;
  lastDecodeMs: number | null;
  retainedFrames: number;
  retainedBytes: number;
}

export class MetricsRecorder {
  private streamStartedAt: number | null = null;
  private firstFrameAt: number | null = null;
  private frames = 0;
  private bytes = 0;
  private lastDecodeMs: number | null = null;
  private retainedFrames = 0;
  private retainedBytes = 0;

  markStreamStart(): void {
    this.streamStartedAt = performance.now();
    this.firstFrameAt = null;
  }

  markFirstFrame(): void {
    if (this.firstFrameAt === null) {
      this.firstFrameAt = performance.now() - (this.streamStartedAt ?? performance.now());
    }
  }

  get firstFrameMs(): number | null {
    return this.firstFrameAt;
  }

  recordFrame(byteLength: number, decodeMs: number): void {
    this.frames += 1;
    this.bytes += byteLength;
    this.lastDecodeMs = decodeMs;
  }

  recordRetained(frames: number, bytes: number): void {
    this.retainedFrames = frames;
    this.retainedBytes = bytes;
  }

  snapshot(): MetricsSnapshot {
    return {
      firstFrameMs: this.firstFrameAt,
      frames: this.frames,
      bytes: this.bytes,
      lastDecodeMs: this.lastDecodeMs,
      retainedFrames: this.retainedFrames,
      retainedBytes: this.retainedBytes,
    };
  }
}
