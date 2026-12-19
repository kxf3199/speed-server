//! HTTP 路由骨架。
//!
//! 已实现：`/healthz`、`/readyz`。
//! 未实现（等 ADR v1.1 定稿）：`/api/v2/datasets/{dataset}/stream`、
//! `/api/v2/datasets/{dataset}/frames` 的帧体编码与写出。开流前的参数校验、
//! 响应头常量与错误码映射已在此模块固化，后续接线不需要改协议层。

pub mod health;
pub mod negotiate;
