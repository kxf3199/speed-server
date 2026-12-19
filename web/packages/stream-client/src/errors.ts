/**
 * 统一错误目录（契约 §3.2，v0.6 起共 27 个 SCS-* 码）。
 *
 * v1.0 变更：删除 `SCS-FRAME-008`（空闲超时，ADR 不再要求客户端定时器），见 `sdk/MIGRATION.md`。
 * v0.6 变更：`SCS-SCHEMA-004` 固定表示 `CODEC_PROFILE_UNSUPPORTED`；原「列描述非法」顺延为
 * `SCS-SCHEMA-005`，号码不复用。
 * wire 上的 `ErrorBody.code` 仍是 ADR 的 SCREAMING_SNAKE_CASE，不因 SDK 改名。
 */

import type { CodecId, ErrorCode as WireErrorCode } from '@speedteam/protocol-ts';

export type ErrorLayer =
  | 'schema'
  | 'frame'
  | 'decode'
  | 'network'
  | 'fallback'
  /** 服务端·流内 ERROR 帧（唯一对外表现）。 */
  | 'server';

export interface ErrorMeta {
  layer: ErrorLayer;
  retryable: boolean;
  userMessage: string;
  /** 默认自动恢复动作（文档口径，不是运行时调度）。 */
  recovery: 'retry' | 'degrade' | 'rebuild' | 'release' | 'none';
}

export const ERROR_CATALOG = {
  'SCS-SCHEMA-001': { layer: 'schema', retryable: false, userMessage: '数据已更新，正在重新同步', recovery: 'rebuild' },
  'SCS-SCHEMA-002': { layer: 'schema', retryable: false, userMessage: '数据格式无法读取，请刷新页面', recovery: 'degrade' },
  'SCS-SCHEMA-003': { layer: 'schema', retryable: false, userMessage: '当前页面版本过旧，请升级后重试', recovery: 'none' },
  'SCS-SCHEMA-004': { layer: 'schema', retryable: false, userMessage: '数据编码格式不支持，请升级后重试', recovery: 'degrade' },
  'SCS-SCHEMA-005': { layer: 'schema', retryable: false, userMessage: '数据字段异常，请稍后重试', recovery: 'degrade' },
  'SCS-FRAME-001': { layer: 'frame', retryable: false, userMessage: '数据通道异常，正在切换备用通道', recovery: 'degrade' },
  'SCS-FRAME-002': { layer: 'frame', retryable: false, userMessage: '数据通道异常，正在切换备用通道', recovery: 'degrade' },
  'SCS-FRAME-003': { layer: 'frame', retryable: false, userMessage: '收到未知数据块，已跳过', recovery: 'degrade' },
  'SCS-FRAME-004': { layer: 'frame', retryable: true, userMessage: '数据块不完整，正在重试', recovery: 'retry' },
  'SCS-FRAME-005': { layer: 'frame', retryable: true, userMessage: '数据校验失败，正在重试', recovery: 'retry' },
  'SCS-FRAME-006': { layer: 'frame', retryable: false, userMessage: '数据顺序异常，正在重新同步', recovery: 'degrade' },
  'SCS-FRAME-007': { layer: 'frame', retryable: false, userMessage: '分帧参数异常，请联系管理员', recovery: 'none' },
  'SCS-DECODE-001': { layer: 'decode', retryable: true, userMessage: '数据解压失败，正在重试', recovery: 'retry' },
  'SCS-DECODE-002': { layer: 'decode', retryable: false, userMessage: '数据解析失败，正在切换备用通道', recovery: 'degrade' },
  'SCS-DECODE-003': { layer: 'decode', retryable: false, userMessage: '数据字典缺失，正在重新同步', recovery: 'rebuild' },
  'SCS-DECODE-004': { layer: 'decode', retryable: false, userMessage: '后台解码不可用，正在切换备用通道', recovery: 'degrade' },
  'SCS-DECODE-005': { layer: 'decode', retryable: false, userMessage: '数据量超出内存预算，已释放历史帧', recovery: 'release' },
  'SCS-NET-001': { layer: 'network', retryable: true, userMessage: '网络连接失败，请检查网络', recovery: 'retry' },
  'SCS-NET-002': { layer: 'network', retryable: true, userMessage: '服务暂时不可用，请稍后重试', recovery: 'retry' },
  'SCS-NET-003': { layer: 'network', retryable: false, userMessage: '服务返回格式异常，已切换备用通道', recovery: 'degrade' },
  'SCS-NET-004': { layer: 'network', retryable: false, userMessage: '加载超时，已切换分页模式', recovery: 'degrade' },
  'SCS-NET-005': { layer: 'network', retryable: true, userMessage: '连接中断，正在恢复', recovery: 'degrade' },
  'SCS-NET-006': { layer: 'network', retryable: false, userMessage: '已取消加载', recovery: 'none' },
  'SCS-FALLBACK-001': { layer: 'fallback', retryable: false, userMessage: '当前浏览器不支持流式加载，已切换兼容模式', recovery: 'degrade' },
  'SCS-FALLBACK-002': { layer: 'fallback', retryable: false, userMessage: '分页加载失败，请重试', recovery: 'none' },
  'SCS-FALLBACK-003': { layer: 'fallback', retryable: false, userMessage: '加载失败，请稍后重试', recovery: 'none' },
  'SCS-FALLBACK-004': { layer: 'fallback', retryable: false, userMessage: '流式加载不可用，请联系管理员', recovery: 'none' },
  'SCS-SRV-001': { layer: 'server', retryable: false, userMessage: '服务端读取数据失败，请稍后重试', recovery: 'none' },
  'SCS-SRV-002': { layer: 'server', retryable: false, userMessage: '服务正在重启，请稍后重试', recovery: 'none' },
  'SCS-SRV-003': { layer: 'server', retryable: false, userMessage: '服务端内部错误，请稍后重试', recovery: 'none' },
} as const satisfies Record<string, ErrorMeta>;

export type SdkErrorCode = keyof typeof ERROR_CATALOG;

export function isSdkErrorCode(value: string): value is SdkErrorCode {
  return Object.prototype.hasOwnProperty.call(ERROR_CATALOG, value);
}

export interface SdkErrorContext {
  frameIndex?: number;
  rowOffset?: number;
  httpStatus?: number;
  schemaVersion?: number;
  /** `SCS-SCHEMA-004`：命中列的 wire CodecId（含保留值 4 / RLE）。 */
  codecId?: CodecId;
  /** `SCS-SCHEMA-004`：codec profile 版本。 */
  codecProfileVersion?: number;
  /** `SCS-DECODE-005`：本帧需要的字节数。 */
  requiredBytes?: number;
  /** `SCS-DECODE-005`：释放不可见帧后窗口仍可用的字节数。 */
  availableBytes?: number;
  /** `SCS-SRV-*`：对应的 wire 码（`DATASET_READ_ERROR` / `SERVER_SHUTDOWN` / `INTERNAL_ERROR`）。 */
  wireCode?: string;
}

export class SdkError extends Error {
  readonly code: SdkErrorCode;
  readonly layer: ErrorLayer;
  readonly retryable: boolean;
  readonly context: SdkErrorContext;
  /** `SCS-SCHEMA-004`：命中列的 CodecId（客户端从 SCHEMA 元数据检出时填）。 */
  readonly codecId?: CodecId;
  /** `SCS-SCHEMA-004`：schema 级 codec_profile_version。 */
  readonly codecProfileVersion?: number;

  constructor(code: SdkErrorCode, detail: string, context: SdkErrorContext = {}, cause?: unknown) {
    super(`${code}: ${detail}`);
    this.name = 'SdkError';
    this.code = code;
    this.layer = ERROR_CATALOG[code].layer;
    this.retryable = ERROR_CATALOG[code].retryable;
    this.context = context;
    this.codecId = context.codecId;
    this.codecProfileVersion = context.codecProfileVersion;
    if (cause !== undefined) {
      (this as { cause?: unknown }).cause = cause;
    }
  }

  get userMessage(): string {
    return ERROR_CATALOG[this.code].userMessage;
  }
}

/** ADR wire 错误码 → SCS 码（ERROR 帧与开流前 HTTP 错误体）。 */
const WIRE_TO_SDK: Record<WireErrorCode, SdkErrorCode> = {
  PROTOCOL_VERSION_UNSUPPORTED: 'SCS-FRAME-002',
  // v1.0：CODEC_PROFILE_UNSUPPORTED 专指未知 CodecId / RLE 保留值 4 / profile 版本不支持，
  // 与「schema 版本不支持」分开，映射到 SCS-SCHEMA-004。
  CODEC_PROFILE_UNSUPPORTED: 'SCS-SCHEMA-004',
  SCHEMA_VERSION_UNSUPPORTED: 'SCS-SCHEMA-003',
  SCHEMA_HASH_MISMATCH: 'SCS-SCHEMA-001',
  FRAME_TOO_LARGE: 'SCS-FRAME-004',
  CHECKSUM_MISMATCH: 'SCS-FRAME-005',
  FRAME_ORDER_VIOLATION: 'SCS-FRAME-006',
  DECOMPRESS_ERROR: 'SCS-DECODE-001',
  PROTOCOL_ERROR: 'SCS-FRAME-001',
  // 流内 ERROR 帧只有这三种码，各自有独立对外码（不再复用 FALLBACK-002 / NET-005）。
  DATASET_READ_ERROR: 'SCS-SRV-001',
  SERVER_SHUTDOWN: 'SCS-SRV-002',
  INTERNAL_ERROR: 'SCS-SRV-003',
  INVALID_QUERY: 'SCS-NET-002',
  DATASET_NOT_FOUND: 'SCS-NET-002',
  DATASET_UNAVAILABLE: 'SCS-NET-002',
};

/**
 * 从 `detail` 文本里补出 codec 字段。
 *
 * 线上 ErrorBody 仍是冻结的 `{code,message,retryable,dataset,detail}`，
 * 因此 codec_id / codec_profile_version 以 detail 文本携带（`codec: 4`、
 * `codec_profile_version: 3`），SDK 解析后放进 `SdkError.context` 供业务读取。
 */
const CODEC_NAME_TO_ID: Record<string, CodecId> = {
  plain: 1,
  dictionary: 2,
  delta: 3,
  rle: 4,
};

/** 把 detail 里的 codec 取值（数值或名字）归一成 wire CodecId。 */
export function parseCodecId(raw: string): CodecId | undefined {
  const numeric = Number(raw);
  if (Number.isInteger(numeric) && numeric >= 1 && numeric <= 4) {
    return numeric as CodecId;
  }
  return CODEC_NAME_TO_ID[raw];
}

function codecContextFromDetail(detail: string): SdkErrorContext {
  const context: SdkErrorContext = {};
  const codec = /codec(?!_profile_version)[^:\n]*:\s*(\S+)/.exec(detail);
  if (codec !== null) {
    const parsed = parseCodecId(codec[1]);
    if (parsed !== undefined) {
      context.codecId = parsed;
    }
  }
  const profile = /codec_profile_version:\s*(\S+)/.exec(detail);
  if (profile !== null) {
    const parsed = Number(profile[1]);
    if (Number.isFinite(parsed)) {
      context.codecProfileVersion = parsed;
    }
  }
  return context;
}

export function fromWireCode(code: string, detail: string, context: SdkErrorContext = {}): SdkError {
  const mapped = (WIRE_TO_SDK as Record<string, SdkErrorCode | undefined>)[code];
  if (mapped !== undefined) {
    const merged =
      mapped === 'SCS-SCHEMA-004'
        ? { ...codecContextFromDetail(detail), ...context }
        : mapped.startsWith('SCS-SRV-')
          ? { ...context, wireCode: code }
          : context;
    return new SdkError(mapped, `${code}: ${detail}`, merged);
  }
  // 未知 HTTP 状态：统一按服务不可用处理；4xx 由客户端按 status 判为不可重试。
  if (code.startsWith('HTTP_')) {
    return new SdkError('SCS-NET-002', `${code}: ${detail}`, context);
  }
  return new SdkError('SCS-FALLBACK-003', `${code}: ${detail}`, context);
}

/** 未知异常统一映射为 SCS-FALLBACK-003，保留 cause。 */
export function toSdkError(error: unknown): SdkError {
  if (error instanceof SdkError) {
    return error;
  }
  if (error instanceof DOMException && error.name === 'AbortError') {
    return new SdkError('SCS-NET-006', error.message, {}, error);
  }
  if (error instanceof Error) {
    return new SdkError('SCS-FALLBACK-003', error.message, {}, error);
  }
  return new SdkError('SCS-FALLBACK-003', String(error), {}, error);
}

/** 错误码目录与契约条目数一致性由测试保证。 */
export function catalogSize(): number {
  return Object.keys(ERROR_CATALOG).length;
}
