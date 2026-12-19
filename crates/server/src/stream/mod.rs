//! `/stream` 的 chunked 帧写出与背压。
//!
//! 生产者在 `spawn_blocking` 中逐帧读取 + 编码，通过容量 2 的通道施加上游背压；
//! 消费端在异步流中按 `HEARTBEAT_INTERVAL` 空闲判活，并在 shutdown 时用
//! END(`server_shutdown`) 收尾。

pub mod heartbeat;
pub mod writer;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use speedteam_dataset::{DatasetSource, SessionPlan};
use speedteam_protocol::{
    encode_end_frame, encode_error_frame, encode_heartbeat_frame, EndReason, ErrorBody, ErrorCode,
    ProtocolError,
};
use tokio::sync::{mpsc, watch};
use tracing::{debug, info, warn};

use self::heartbeat::HeartbeatTimer;
use self::writer::FrameWriter;
use crate::session::Prepared;

const PRODUCER_QUEUE: usize = 2;

enum ProducerMessage {
    Data(Bytes),
    Finished(ProducerOutcome),
}

enum ProducerOutcome {
    Completed,
    Failed(ErrorBody),
}

/// `/stream` 响应体参数。
pub struct StreamBodyArgs {
    pub source: Arc<dyn DatasetSource>,
    pub prepared: Arc<Prepared>,
    pub plan: SessionPlan,
    pub from: u64,
    pub include_schema: bool,
    pub heartbeat_interval: Duration,
    pub shutdown: watch::Receiver<bool>,
    /// 与 `shutdown` 配对的发送端；body 存活期间必须保持至少一个 sender。
    pub shutdown_keepalive: watch::Sender<bool>,
    /// `(bootstrap, steady)` Zstd 级别；回退 L6 时两者相同。
    pub zstd_levels: (i32, i32),
    /// 并发流许可；body 结束或客户端断开时释放。
    pub stream_permit: Option<tokio::sync::OwnedSemaphorePermit>,
}

/// 构造 `/stream` 的 chunked 响应体。
pub fn stream_body(args: StreamBodyArgs) -> Body {
    let StreamBodyArgs {
        source,
        prepared,
        plan,
        from,
        include_schema,
        heartbeat_interval,
        shutdown,
        shutdown_keepalive,
        zstd_levels,
        stream_permit,
    } = args;
    let _permit = stream_permit;
    let dataset = source.key().to_string();
    let rows_total = source.row_count();
    let frames_sent = Arc::new(AtomicU64::new(0));
    let schema_frame = include_schema.then(|| Bytes::from(prepared.schema_frame.clone()));
    let schema_hash = prepared.schema_hash.0;
    let profile = Arc::new(prepared.profile.clone());

    let (tx, mut rx) = mpsc::channel::<ProducerMessage>(PRODUCER_QUEUE);
    spawn_producer(
        Arc::clone(&source),
        Arc::clone(&profile),
        plan,
        from,
        schema_hash,
        Arc::clone(&frames_sent),
        shutdown.clone(),
        tx,
        zstd_levels,
    );

    let mut shutdown = shutdown;
    let mut timer = HeartbeatTimer::new(heartbeat_interval);
    let heartbeat_step = heartbeat_interval;

    let stream = async_stream::stream! {
        // 持有发送端，保证 body 存活期间 `changed()` 不会因 sender 释放而提前结束。
        let _shutdown_keepalive = shutdown_keepalive;
        if let Some(frame) = schema_frame {
            yield Ok::<Bytes, std::io::Error>(frame);
        }

        loop {
            if *shutdown.borrow() {
                yield Ok(end_frame(rows_total, frames_sent.load(Ordering::Relaxed), EndReason::ServerShutdown, schema_hash));
                info!(dataset = %dataset, "stream closed for graceful shutdown");
                break;
            }

            let deadline = tokio::time::Instant::from_std(timer.deadline());
            tokio::select! {
                biased;
                changed = shutdown.changed() => {
                    if changed.is_err() || *shutdown.borrow() {
                        yield Ok(end_frame(rows_total, frames_sent.load(Ordering::Relaxed), EndReason::ServerShutdown, schema_hash));
                        info!(dataset = %dataset, "stream closed for graceful shutdown");
                        break;
                    }
                }
                message = rx.recv() => {
                    match message {
                        Some(ProducerMessage::Data(frame)) => {
                            timer.on_data_write(Instant::now());
                            yield Ok(frame);
                        }
                        Some(ProducerMessage::Finished(ProducerOutcome::Completed)) => {
                            yield Ok(end_frame(rows_total, frames_sent.load(Ordering::Relaxed), EndReason::Complete, schema_hash));
                            break;
                        }
                        Some(ProducerMessage::Finished(ProducerOutcome::Failed(body))) => {
                            yield Ok(error_frame(&body, schema_hash));
                            break;
                        }
                        None => {
                            // 生产者 panic 或通道异常关闭，尽力发 INTERNAL_ERROR。
                            let body = ErrorBody::new(
                                ErrorCode::InternalError,
                                "stream producer terminated unexpectedly",
                                dataset.clone(),
                            );
                            yield Ok(error_frame(&body, schema_hash));
                            break;
                        }
                    }
                }
                _ = tokio::time::sleep_until(deadline) => {
                    yield Ok(Bytes::from(encode_heartbeat_frame()));
                    timer.on_heartbeat(Instant::now());
                    if heartbeat_step.is_zero() {
                        break;
                    }
                }
            }
        }
    };

    Body::from_stream(stream)
}

#[allow(clippy::too_many_arguments)]
fn spawn_producer(
    source: Arc<dyn DatasetSource>,
    profile: Arc<speedteam_protocol::CodecProfile>,
    plan: SessionPlan,
    from: u64,
    schema_hash: u64,
    frames_sent: Arc<AtomicU64>,
    shutdown: watch::Receiver<bool>,
    tx: mpsc::Sender<ProducerMessage>,
    levels: (i32, i32),
) {
    let dataset = source.key().to_string();
    tokio::task::spawn_blocking(move || {
        let mut writer = FrameWriter::new(schema_hash).with_levels(levels.0, levels.1);
        let rows_total = source.row_count();

        for span in plan.plan_from(from, rows_total) {
            if *shutdown.borrow() {
                return;
            }
            let batch = match source.read_batch(span.row_offset, span.row_count) {
                Ok(batch) => batch,
                Err(error) => {
                    let body = ErrorBody::new(
                        ErrorCode::DatasetReadError,
                        "failed to read dataset",
                        dataset.clone(),
                    )
                    .with_detail(error.to_string());
                    let _ =
                        tx.blocking_send(ProducerMessage::Finished(ProducerOutcome::Failed(body)));
                    return;
                }
            };
            if batch.num_rows() == 0 {
                let body = ErrorBody::new(
                    ErrorCode::DatasetReadError,
                    "dataset returned an empty frame",
                    dataset.clone(),
                )
                .with_detail(format!("row_offset={}", span.row_offset));
                let _ = tx.blocking_send(ProducerMessage::Finished(ProducerOutcome::Failed(body)));
                return;
            }

            match writer.data(&batch, &profile, span.row_offset) {
                Ok(frame) => {
                    frames_sent.store(writer.frames_sent(), Ordering::Relaxed);
                    if tx.blocking_send(ProducerMessage::Data(frame)).is_err() {
                        debug!(dataset = %dataset, "client aborted the stream");
                        return;
                    }
                }
                Err(error) => {
                    let body = match error {
                        ProtocolError::DeltaRangeViolation { .. } => ErrorBody::new(
                            ErrorCode::InternalError,
                            "codec assertion failed while encoding",
                            dataset.clone(),
                        )
                        .with_detail(error.to_string()),
                        other => ErrorBody::new(
                            ErrorCode::InternalError,
                            "failed to encode frame",
                            dataset.clone(),
                        )
                        .with_detail(other.to_string()),
                    };
                    let _ =
                        tx.blocking_send(ProducerMessage::Finished(ProducerOutcome::Failed(body)));
                    return;
                }
            }
        }

        let _ = tx.blocking_send(ProducerMessage::Finished(ProducerOutcome::Completed));
    });
}

fn end_frame(rows_total: u64, frames_sent: u64, reason: EndReason, schema_hash: u64) -> Bytes {
    match encode_end_frame(
        &speedteam_protocol::EndBody::new(rows_total, frames_sent, reason),
        schema_hash,
    ) {
        Ok(bytes) => Bytes::from(bytes),
        Err(error) => {
            warn!(%error, "failed to encode END frame");
            Bytes::new()
        }
    }
}

fn error_frame(body: &ErrorBody, schema_hash: u64) -> Bytes {
    match encode_error_frame(body, schema_hash) {
        Ok(bytes) => Bytes::from(bytes),
        Err(error) => {
            warn!(%error, "failed to encode ERROR frame");
            Bytes::new()
        }
    }
}
