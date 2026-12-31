/**
 * 最小示例页面：`createStreamClient` → `open` → `next` → 原生 DOM 渲染。
 *
 * 只用原生 DOM，不含任何 UI 框架 / 组件库 / 状态管理：
 * SDK 只给 `ColumnView`，表格由业务自己拼。
 */

import { SdkError, createStreamClient, type DecodedFrame, type FrameResult } from '@speedteam/stream-client';

import decoderWorkerUrl from './decoder.worker.ts?worker&url';

/** `ColumnView` 由 `@speedteam/protocol-ts` 定义，这里从 `DecodedFrame` 上取别名即可。 */
type ColumnView = DecodedFrame['columns'][number];

/** 最多渲染多少行（示例只演示链路，不做虚拟滚动）。 */
const MAX_ROWS = 3_000;

const statusEl = document.querySelector<HTMLParagraphElement>('#status')!;
const metaEl = document.querySelector<HTMLParagraphElement>('#meta')!;
const headEl = document.querySelector<HTMLTableRowElement>('#head')!;
const bodyEl = document.querySelector<HTMLTableSectionElement>('#rows')!;
const textDecoder = new TextDecoder();

function setStatus(text: string): void {
  statusEl.textContent = text;
}

function buildHeader(names: string[]): void {
  headEl.replaceChildren(
    ...names.map((name) => {
      const cell = document.createElement('th');
      cell.textContent = name;
      return cell;
    }),
  );
}

/** 只在需要时取单元格文本：utf8 走 offsets+bytes，数值走 typed array。 */
function cellText(column: ColumnView, row: number): string {
  if (column.validity !== undefined && column.validity !== null && column.validity[row] === 0) {
    return '∅';
  }
  if (column.utf8 !== undefined) {
    const { offsets, bytes } = column.utf8;
    return textDecoder.decode(bytes.subarray(offsets[row], offsets[row + 1]));
  }
  const values = column.values;
  if (values === null) {
    return '';
  }
  if (Array.isArray(values)) {
    return `${values[row].byteLength} B`;
  }
  const value = (values as unknown as ArrayLike<number | bigint>)[row];
  return typeof value === 'bigint' ? value.toString() : String(value);
}

/** 把一帧的 `ColumnView` 铺成 `<tr>`。 */
function appendRows(result: FrameResult, budget: number): number {
  const { columns, rowCount } = result.frame;
  const rows = Math.min(rowCount, budget);
  const fragment = document.createDocumentFragment();
  for (let row = 0; row < rows; row += 1) {
    const tr = document.createElement('tr');
    for (const column of columns) {
      const td = document.createElement('td');
      td.textContent = cellText(column, row);
      tr.appendChild(td);
    }
    fragment.appendChild(tr);
  }
  bodyEl.appendChild(fragment);
  return rows;
}

async function main(): Promise<void> {
  const client = createStreamClient({
    // 同源部署：baseUrl 留空即当前页面 origin（示例页面由示例服务端托管）。
    // 前后端分域部署时改成 'http://127.0.0.1:18090'，并自行配置 CORS / 代理。
    baseUrl: '',
    firstFrameTimeoutMs: 5_000,
    retry: { perFrame: 1, total: 3 },
    // Worker 独立 chunk 由本工程构建产出，这里显式指定，避免打包器猜路径。
    decoder: { workerUrl: decoderWorkerUrl },
    // 预算耗尽只进状态 + 发信号：怎么提示由业务决定，SDK 不弹提示。
    onDegrade: (signal) => {
      setStatus(`重试预算耗尽（${signal.reason}）：${signal.lastError.code}`);
    },
    // Worker 不可用会切主线程解码，必须可观测，不能静默。
    onDecodeDegraded: (info) => {
      setStatus(`已切主线程解码（${info.code}）：${info.reason}`);
    },
  });

  const session = await client.open('sales');
  buildHeader(session.schema.columns.map((column) => column.name));

  let rendered = 0;
  let frames = 0;
  try {
    while (rendered < MAX_ROWS) {
      const result = await session.next();
      if (result === null) {
        break;
      }
      if (frames === 0) {
        // Quickstart 的验收点：首帧把 schema_hash / frame_index / 字节数打到控制台。
        console.log(
          `[sdk] mode=${session.mode} schema_hash=${session.schema.schemaHash} ` +
            `frame_index=${result.frame.frameIndex} rows=${result.frame.rowCount} ` +
            `compressed_bytes=${result.meta.compressedBytes}`,
        );
      }
      rendered += appendRows(result, MAX_ROWS - rendered);
      frames += 1;
    }
  } finally {
    session.close();
  }

  metaEl.textContent =
    `schema_hash=${session.schema.schemaHash} · schema_version=${session.schema.schemaVersion} · ` +
    `列数=${session.schema.columns.length}`;
  setStatus(`完成：mode=${session.mode} 帧数=${frames} 渲染行数=${rendered}`);
}

main().catch((error: unknown) => {
  if (error instanceof SdkError) {
    // 错误提示由业务展示：这里只把码打到页面上，不做 toast / 弹窗。
    setStatus(`失败：${error.code}（${error.layer}）`);
    console.error('[sdk] sdk error', error.code, error.context);
    return;
  }
  setStatus(`失败：${error instanceof Error ? error.message : String(error)}`);
  console.error(error);
});
