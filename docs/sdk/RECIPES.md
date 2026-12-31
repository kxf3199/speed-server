# Recipes：把 SDK 接进真实页面

> **接口冻结 v1.0.1 · 未发布（源码接入）**
> 代码基线 `main` @ `852508e`。全部片段只用原生 DOM 与 SDK 公共 API；不含 Vue、组件库、状态管理。每条 Recipe 都写明**输入 / 预期 / 失败表现 / 不做什么**。

前置：页面已用 SDK 渲染过首屏（见 [QUICKSTART](QUICKSTART.md)）。所有片段假设：

```ts
// 未发布（源码接入）
import { SdkError, createStreamClient, toSdkError, type StreamSession } from '@speedteam/stream-client';

const client = createStreamClient({ baseUrl: '', firstFrameTimeoutMs: 5_000 });
```

## 1. 无限滚动（原生滚动容器）

**输入**：`/stream` 可用，页面有一个固定高度的滚动容器。
**预期**：滚到底部时 `await session.next()` 追加下一帧，不一次性拉全表。
**失败表现**：`next()` 抛错 → 按 §5 展示；到 END 时 `next()` 返回 `null`。
**不做什么**：不做虚拟滚动、不做固定行高回收——SDK 只给顺序帧。

```ts
// 未发布（源码接入）
async function mountInfiniteScroll(container: HTMLElement, session: StreamSession): Promise<void> {
  const tbody = container.querySelector('tbody')!;
  let done = false;
  let loading = false;

  async function appendFrame(): Promise<void> {
    if (done || loading) return;
    loading = true;
    try {
      const result = await session.next();
      if (result === null) {
        done = true;
        return;
      }
      renderRows(tbody, result);   // 见 QUICKSTART §6
    } finally {
      loading = false;
    }
  }

  container.addEventListener('scroll', () => {
    const nearBottom = container.scrollTop + container.clientHeight >= container.scrollHeight - 64;
    if (nearBottom) void appendFrame();
  });

  await appendFrame();   // 首屏
}
```

## 2. 按 `ColumnDescriptor` 动态渲染列

**输入**：`session.schema.columns`（`SchemaReadyColumn[]`）。
**预期**：列名、逻辑类型、对齐方式都由 schema 推导，不写死列。
**失败表现**：列缺失时（服务端删列）该列不渲染；新增列自动出现。
**不做什么**：不实现列宽拖拽 / 排序 / 筛选。

```ts
// 未发布（源码接入）
function renderHeader(headRow: HTMLTableRowElement, session: StreamSession): void {
  headRow.replaceChildren(
    ...session.schema.columns.map((column) => {
      const th = document.createElement('th');
      th.textContent = column.name;
      th.title = `${column.logicalType} · ${column.codec}`;
      th.style.textAlign = ['int8', 'int16', 'int32', 'int64', 'uint8', 'uint16', 'uint32',
        'uint64', 'float32', 'float64', 'decimal128', 'decimal256'].includes(column.logicalType)
        ? 'right'
        : 'left';
      // 宽度建议：短类型给固定宽度，文本给最小宽度
      th.style.minWidth = column.logicalType === 'utf8' ? '140px' : '90px';
      return th;
    }),
  );
}
```

## 3. 跳到指定行

**输入**：用户输入目标行号 `N`。
**预期**：`client.open(dataset, { offset: N })` 从 `N` 开始；`/stream` 用 `from=N`，降级后 `/frames` 用 `offset=N`。
**失败表现**：`N ≥ 总行数` 时收到 `SCHEMA + END(complete)` 且没有 DATA，`next()` 返回 `null`。
**不做什么**：不做「跳转后回滚」——回到顶部请重新 `open({ offset: 0 })`。

```ts
// 未发布（源码接入）
async function jumpTo(dataset: string, row: number): Promise<StreamSession> {
  const next = await client.open(dataset, { offset: row });
  return next;   // 旧 session 记得 close()，见 §4
}
```

分页路径（强制走 `/frames`，便于定位降级问题）：

```ts
// 未发布（源码接入）
const session = await client.open('sales', { offset: 10_000, mode: 'paged' });
// session.mode === 'paged'；每页仍是 2000 行，frameIndex 每次响应从 0 重新开始
```

## 4. 页面卸载 / 切路由时取消

**输入**：单页应用切路由、或组件卸载。
**预期**：`abort()` 立即关闭连接，不重试、不占预算、不泄漏 Worker；之后 `next()` 返回 `null`（示例实测：已缓冲的一帧可能已取出，随后连续 `null`，**不会抛错**）。
**失败表现**：只有「传输层被 signal 中断」的路径才会抛 `SCS-NET-006`（控制路径，不是故障）。
**不做什么**：不等待「优雅结束」；`abort` 不发应用层结束帧。

```ts
// 未发布（源码接入）
const controller = new AbortController();
const session = await client.open('sales', { signal: controller.signal });

window.addEventListener('pagehide', () => {
  controller.abort();
  session.close();     // 释放 Worker 与帧窗口
});
```

## 5. 错误态：按 layer 展示不同动作

**输入**：`next()` / `open()` 抛出的任意错误。
**预期**：`code` 决定文案，`layer` 决定动作组；`retryable` 决定是否显示「重试」。
**失败表现**：无（这是错误处理本身）。
**不做什么**：不弹 toast、不自动刷新页面、不把 `detail` 直接给用户看。

| `layer` | 建议主文案 | 建议动作 |
| --- | --- | --- |
| `network` | 目录 `userMessage`（如「连接中断，正在恢复」） | 重试 / 切分页 |
| `schema` | 「页面版本过旧，请升级」 | 刷新页面（升级后重进） |
| `frame` | 「数据通道异常」 | 重试（仅 `retryable`） |
| `decode` | 「解析失败 / 已降级」 | 重试 / 上报 |
| `fallback` | 「分页加载失败」 | 重试 |
| `server` | 「服务端错误，请稍后重试」 | 稍后重试 |

```ts
// 未发布（源码接入）
function renderError(error: unknown, actions: { retry: () => void; reload: () => void; paged: () => void }): void {
  const sdkError = toSdkError(error);
  const box = document.querySelector('#error') as HTMLElement;
  box.replaceChildren();

  const text = document.createElement('p');
  text.textContent = sdkError.userMessage;
  box.appendChild(text);

  if (sdkError.retryable) box.appendChild(button('重试', actions.retry));
  if (sdkError.layer === 'schema') box.appendChild(button('刷新页面', actions.reload));
  if (sdkError.layer === 'network' || sdkError.layer === 'fallback') {
    box.appendChild(button('切换分页', actions.paged));
  }
}

function button(label: string, onClick: () => void): HTMLButtonElement {
  const element = document.createElement('button');
  element.textContent = label;
  element.addEventListener('click', onClick);
  return element;
}
```

## 6. 首帧超时后的降级提示与手动恢复

**输入**：网络慢或网关 buffering 导致首帧超过 `firstFrameTimeoutMs`（默认 5 s）。
**预期**：`session.mode` 自动变 `'paged'`，`session.switchReason?.code === 'SCS-NET-004'`，数据继续出。
**失败表现**：分页也失败 → `SCS-FALLBACK-002` 或预算耗尽 → `onDegrade`。
**不做什么**：不自动重开 `/stream`（流式连接**不重开**）；要不要恢复成流式由业务显式决定。

```ts
// 未发布（源码接入）
const client = createStreamClient({
  firstFrameTimeoutMs: 5_000,
  onDegrade: (signal) => {
    console.warn('预算耗尽', signal.reason, signal.lastError.code, signal.state);
  },
});

const session = await client.open('sales');
await session.next();
if (session.switchReason !== null) {
  hint.textContent = `已切换分页模式（${session.switchReason.code}）`;
}

// 手动恢复：从当前行重建流式会话（示例取最后一次渲染到的行号）
const resumed = await client.open('sales', { offset: lastRenderedRow });
```

## 7. Worker 不可用或崩溃

**输入**：CSP 禁止 blob/worker、资源不足、Worker 脚本 404。
**预期**：自动切主线程解码，`onDecodeDegraded` 触发（`SCS-DECODE-004`），会话继续出数据。
**失败表现**：主线程也解不出 → `SCS-DECODE-002`。
**不做什么**：不静默降级（必须上报/提示），也不要据此中止会话。

```ts
// 未发布（源码接入）
import decoderWorkerUrl from './decoder.worker.ts?worker&url';

const client = createStreamClient({
  decoder: { workerUrl: decoderWorkerUrl },
  onDecodeDegraded: (info) => {
    // 可观测：至少打点，别静默
    metrics.increment('sdk.decode_degraded', { code: info.code });
    console.warn(info.code, info.reason, info.environment);
  },
});
```

排查：面板 Network 里看 worker chunk 是否 200；`curl -sI <base>/assets/decoder.worker-*.js` 看 `Content-Type` 是否 JS。

## 8. 预取与内存窗口（不需要你实现）

**输入**：无。
**预期**：常速预取 2 帧、快速滚动（>3 屏/s）预取 3 帧、内存保留当前帧 ±3 帧（最多 7 帧），帧交出后窗口外立即释放；`frameBudgetBytes` 默认 128 MiB。
**失败表现**：窗口装不下 → 先释放不可见帧，仍不足抛 `SCS-DECODE-005`（硬错误，带 `requiredBytes` / `availableBytes`）。
**不做什么**：**不要**自己实现预取 / 缓存整表；SDK 不暴露任何窗口或预取参数，写了也配不上。

需要自己管的是「渲染层保留多少行」：

```ts
// 未发布（源码接入）
const MAX_DOM_ROWS = 3_000;
function trimRows(tbody: HTMLTableSectionElement): void {
  while (tbody.rows.length > MAX_DOM_ROWS) {
    tbody.deleteRow(0);   // 只裁 DOM，SDK 侧窗口由它自己维护
  }
}
```

## 9. 只读列子集与列缺失

**输入**：只需要 3 列，或服务端新增/删除了列。
**预期**：`open(dataset, { columns: ['id', 'region', 'amount'] })` 后 `result.frame.columns` 只含这些列。
**失败表现**：请求的列不存在 → 该列被忽略（不抛错）；运行时列缺失就是没有那一项。
**不做什么**：不做列名别名映射（要映射请在渲染层做）。

```ts
// 未发布（源码接入）
const session = await client.open('sales', { columns: ['id', 'region', 'amount'] });

const wanted = new Map(session.schema.columns.map((column) => [column.name, column]));
const headRow = document.querySelector<HTMLTableRowElement>('#head')!;
headRow.replaceChildren(
  ...[...wanted.keys()]
    .filter((name) => session.schema.columns.some((column) => column.name === name))
    .map((name) => {
      const th = document.createElement('th');
      th.textContent = name;
      return th;
    }),
);
```

列缺失的稳妥写法：渲染时以 `result.frame.columns` 为准（它已经是过滤后的结果），不要按 schema 顺序硬下标取值。

## 附：Recipe 验收记录

本轮用示例服务端（`127.0.0.1:18090`）实跑，Node 脚本直接调用 `web/packages/stream-client/src/index.ts`（`decoder: { worker: false }`）：

| Recipe | 验证方式 | 实测结果 |
| --- | --- | --- |
| 1 无限滚动 | headless Chrome 打开示例页面，滚动触发追加 | 通过（`mode=stream`，3,000 行封顶） |
| 2 动态列 | 表头由 `session.schema.columns` 生成 | 通过（`id,region,channel,amount,ts`） |
| 3 跳行 | `open('sales', { offset: 99999 })` | 通过（首帧 `null`，服务端仅回 SCHEMA+END） |
| 4 取消 | `open(...)` 后 `abort()` 再连续 `next()` | 通过（已缓冲帧可取出，其后连续 `null`，不抛错） |
| 5 错误态 | `open('nope')` | 通过（`SCS-NET-002`，`httpStatus=404`） |
| 6 首帧超时 | `firstFrameTimeoutMs: 1` | 通过（`mode=paged`，`switchReason.code=SCS-NET-004`） |
| 7 Worker 降级 | 浏览器路径（示例页面已产出 worker chunk，未触发降级） | 仅路径跑通；降级分支由 `stream-client` 单测覆盖，未在本轮示例里强制触发 |
| 8 窗口预算 | `frameBudgetBytes: 1` | 通过（`SCS-DECODE-005`） |
| 9 列子集 | `columns: ['id', 'region']` | 通过（`id,region`） |
