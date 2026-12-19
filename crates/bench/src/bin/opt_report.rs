//! 优化对照实验：命中率 / Zstd 等级 / 帧行数 / 载荷冗余，一次运行产出 JSON。
//!
//! 用法：
//! ```bash
//! cargo run --release -p speedteam-bench --bin opt-report -- \
//!   --path fixtures/sales-5m.parquet --rows 40000 --page 4000 \
//!   --out /tmp/opt-report.json
//! ```
//!
//! 统计口径与线上一致：单帧字节 = 36 B 帧头 + 12 B 前缀 + Zstd 压缩体；
//! 窗口总量 = 全部 DATA 帧 + 一次 SCHEMA 帧 + 一次 END 帧。

use std::collections::BTreeMap;
use std::fs::File;
use std::sync::Arc;

use arrow::array::{Array, ArrayRef, RecordBatch};
use arrow::compute::concat_batches;
use arrow::datatypes::{DataType, SchemaRef};
use arrow::ipc::writer::{write_message, DictionaryTracker, IpcDataGenerator, IpcWriteOptions};
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use serde_json::json;
use speedteam_protocol::codec::delta;
use speedteam_protocol::{
    build_codec_schema, encode_data_payload, encode_end_frame, encode_schema_frame,
    encode_schema_message, plan_profile, CodecId, CodecProfile, EndBody, EndReason, ProfileConfig,
    SchemaStats,
};

const FRAME_HEADER_LEN: usize = 36;
const PREFIX_LEN: usize = 12;

struct Args {
    path: String,
    rows: usize,
    page: usize,
    sample_rows: usize,
    out: Option<String>,
}

impl Args {
    fn parse() -> Self {
        let mut args = Self {
            path: "fixtures/sales-5m.parquet".to_string(),
            rows: 40_000,
            page: 4_000,
            sample_rows: 2_000,
            out: None,
        };
        let raw: Vec<String> = std::env::args().skip(1).collect();
        let mut index = 0;
        while index < raw.len() {
            let key = raw[index].as_str();
            let value = raw.get(index + 1).cloned().unwrap_or_default();
            match key {
                "--path" => args.path = value,
                "--rows" => args.rows = value.parse().expect("--rows"),
                "--page" => args.page = value.parse().expect("--page"),
                "--sample-rows" => args.sample_rows = value.parse().expect("--sample-rows"),
                "--out" => args.out = Some(value),
                other => panic!("unknown argument {other}"),
            }
            index += 2;
        }
        args
    }
}

fn read_head(path: &str, rows: usize) -> RecordBatch {
    let builder = ParquetRecordBatchReaderBuilder::try_new(File::open(path).expect("open parquet"))
        .expect("parquet reader");
    let schema: SchemaRef = builder.schema().clone();
    let reader = builder
        .with_batch_size(8_192)
        .with_limit(rows)
        .build()
        .expect("builder");
    let batches: Vec<RecordBatch> = reader.collect::<Result<_, _>>().expect("read batches");
    concat_batches(&schema, &batches).expect("concat")
}

fn plan_sample(batch: &RecordBatch, sample_rows: usize) -> CodecProfile {
    let sample = batch.slice(0, sample_rows.min(batch.num_rows()));
    let config = ProfileConfig {
        sample_rows: u32::try_from(sample.num_rows()).unwrap_or(u32::MAX),
        ..ProfileConfig::default()
    };
    plan_profile(&sample, &config)
}

fn schema_hash_of(profile: &CodecProfile, schema: &SchemaRef) -> (u64, Vec<u8>) {
    let physical = build_codec_schema(schema, 1, profile).expect("physical schema");
    let message = encode_schema_message(&physical).expect("schema message");
    let hash = speedteam_protocol::schema_hash(&message);
    (hash.0, message)
}

/// 与 `payload::encode_payload` 等价，但可指定 Zstd 等级。
fn seal_len(body: &[u8], level: i32) -> usize {
    let compressed = zstd::bulk::compress(body, level).expect("zstd");
    FRAME_HEADER_LEN + PREFIX_LEN + compressed.len()
}

/// 单帧明文拆成「字典消息」与「RecordBatch 消息」，用于冗余归因。
struct FrameParts {
    body_len: usize,
    dict_bytes: Vec<u8>,
    dict_count: usize,
    batch_bytes: Vec<u8>,
}

#[allow(deprecated)]
fn split_payload(batch: &RecordBatch, profile: &CodecProfile) -> FrameParts {
    let physical = speedteam_protocol::build_frame_batch(batch, profile).expect("physical batch");
    split_physical(&physical)
}

/// 已经是物理承载 batch 时的拆分（用于「改物理宽度」的实验）。
#[allow(deprecated)]
fn split_physical(physical: &RecordBatch) -> FrameParts {
    let options = IpcWriteOptions::default();
    let generator = IpcDataGenerator::default();
    let mut tracker = DictionaryTracker::new(false);
    let dictionary_columns = physical
        .schema()
        .fields()
        .iter()
        .filter(|field| matches!(field.data_type(), DataType::Dictionary(_, _)))
        .count();
    for _ in 0..dictionary_columns {
        tracker.next_dict_id();
    }
    let (dictionaries, record_batch) = generator
        .encoded_batch(physical, &mut tracker, &options)
        .expect("encoded batch");

    let mut dict_bytes = Vec::new();
    let mut dict_count = 0usize;
    for dictionary in dictionaries {
        write_message(&mut dict_bytes, dictionary, &options).expect("dict message");
        dict_count += 1;
    }
    let mut batch_bytes = Vec::new();
    write_message(&mut batch_bytes, record_batch, &options).expect("batch message");

    FrameParts {
        body_len: dict_bytes.len() + batch_bytes.len(),
        dict_count,
        dict_bytes,
        batch_bytes,
    }
}

/// 物理 batch → 明文载荷（与 `encode_data_payload` 同布局，跳过 codec 变换）。
fn payload_of_physical(parts: &FrameParts) -> Vec<u8> {
    [parts.dict_bytes.as_slice(), parts.batch_bytes.as_slice()].concat()
}

/// 按逻辑行数统计列的物理字节（slicing 会让 `to_data()` 带出整段缓冲）。
fn logical_bytes(array: &ArrayRef, len: usize) -> usize {
    match array.data_type() {
        DataType::Utf8 => {
            let values = array
                .as_any()
                .downcast_ref::<arrow::array::StringArray>()
                .expect("utf8");
            let offsets = values.value_offsets();
            let used = (offsets[len] - offsets[0]).max(0) as usize;
            used + 4 * (len + 1)
        }
        DataType::Int8 | DataType::UInt8 => len,
        DataType::Int16 | DataType::UInt16 => 2 * len,
        DataType::Int32 | DataType::Float32 | DataType::UInt32 => 4 * len,
        DataType::Int64 | DataType::Float64 => 8 * len,
        DataType::Dictionary(key, _) => {
            let width = match **key {
                DataType::Int8 => 1,
                DataType::Int16 => 2,
                DataType::Int32 => 4,
                DataType::Int64 => 8,
                _ => 4,
            };
            let values = dictionary_values(array);
            width * len + logical_bytes(&values, values.len())
        }
        _ => array
            .to_data()
            .buffers()
            .iter()
            .map(|buffer| buffer.len())
            .sum(),
    }
}

/// IPC 对齐 padding（按缓冲逐个向上取整到 8 字节）。
fn padding_bytes(array: &ArrayRef, len: usize) -> usize {
    let pad = |value: usize| (8 - value % 8) % 8;
    let bitmap = if array.null_count() > 0 {
        pad(len.div_ceil(8))
    } else {
        0
    };
    match array.data_type() {
        DataType::Utf8 => {
            let values = array
                .as_any()
                .downcast_ref::<arrow::array::StringArray>()
                .expect("utf8");
            let offsets = values.value_offsets();
            let used = (offsets[len] - offsets[0]).max(0) as usize;
            bitmap + pad(4 * (len + 1)) + pad(used)
        }
        DataType::Dictionary(key, _) => {
            let values = dictionary_values(array);
            let key_width = match **key {
                DataType::Int8 => 1,
                DataType::Int16 => 2,
                _ => 4,
            };
            bitmap + pad(key_width * len) + padding_bytes(&values, values.len())
        }
        other => {
            let width = match other {
                DataType::Int8 | DataType::UInt8 => 1,
                DataType::Int16 | DataType::UInt16 => 2,
                DataType::Int32 | DataType::Float32 | DataType::UInt32 => 4,
                _ => 8,
            };
            bitmap + pad(width * len)
        }
    }
}

/// IPC 消息元数据长度（flatbuffer，不含 8 B continuation/长度前缀与对齐填充）。
fn metadata_len(message: &[u8]) -> usize {
    if message.len() < 8 {
        return 0;
    }
    u32::from_le_bytes([message[4], message[5], message[6], message[7]]) as usize
}

/// 最近秩百分位。
fn percentile(values: &[f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let index = ((p / 100.0 * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len()) - 1;
    sorted[index]
}

fn codec_label(codec: CodecId) -> &'static str {
    codec.as_metadata()
}

fn main() {
    let args = Args::parse();
    let batch = read_head(&args.path, args.rows);
    let schema = batch.schema();
    let profile = plan_sample(&batch, args.sample_rows);
    assert_eq!(profile.decisions.len(), batch.num_columns());
    let (schema_hash, schema_message) = schema_hash_of(&profile, &schema);

    // ---------- 1) 命中率：逐列统计与规则 ----------
    let mut columns = Vec::new();
    for (index, (field, decision)) in schema.fields().iter().zip(&profile.decisions).enumerate() {
        columns.push(json!({
            "index": index,
            "name": field.name(),
            "type": field.data_type().to_string(),
            "ndv_ratio": decision.stats.ndv_ratio,
            "monotonic_ratio": decision.stats.monotonic_ratio,
            "run_ratio": decision.stats.run_ratio,
            "non_null_rows": decision.stats.non_null_rows,
            "codec": codec_label(decision.codec),
            "rule": decision.rule.as_str(),
        }));
    }

    // ---------- 2) 全帧消融：把单列改成另一种 codec 后，首帧字节差 ----------
    let frame_rows = args.page;
    let first_frame = batch.slice(0, frame_rows.min(batch.num_rows()));
    let base_first = encode_data_payload(&first_frame, &profile).expect("baseline payload");
    let base_first_zstd = seal_len(&base_first, speedteam_protocol::ZSTD_LEVEL);

    let mut ablation = Vec::new();
    for (index, field) in schema.fields().iter().enumerate() {
        let current = profile.decisions[index].codec;
        let alternatives: Vec<CodecId> = match field.data_type() {
            DataType::Utf8 | DataType::LargeUtf8 | DataType::Binary => {
                vec![CodecId::Plain, CodecId::Dictionary]
            }
            other if delta::group_of(other).is_some() => vec![CodecId::Plain, CodecId::Delta],
            _ => vec![CodecId::Plain],
        };
        let mut rows = Vec::new();
        for candidate in alternatives {
            if candidate == current {
                continue;
            }
            let mut decisions = profile.decisions.clone();
            decisions[index].codec = candidate;
            let candidate_profile = CodecProfile::new(decisions);
            let size = encode_data_payload(&first_frame, &candidate_profile)
                .map(|payload| seal_len(&payload, speedteam_protocol::ZSTD_LEVEL))
                .ok();
            rows.push(json!({
                "codec": codec_label(candidate),
                "frameBytes": size,
                "deltaVsCurrent": size.map(|value| value as i64 - base_first_zstd as i64),
            }));
        }
        if rows.iter().any(|row| row["codec"] == codec_label(current)) {
            rows.push(json!({
                "codec": codec_label(current),
                "frameBytes": base_first_zstd,
                "deltaVsCurrent": 0,
            }));
        }
        ablation.push(json!({
            "index": index,
            "name": field.name(),
            "current": codec_label(current),
            "alternatives": rows,
        }));
    }

    // 逐列物理宽度（无消息元数据；按逻辑行数计，避免 slicing 带出整段缓冲）。
    let physical = speedteam_protocol::build_frame_batch(&first_frame, &profile).expect("physical");
    let mut column_widths = Vec::new();
    for (index, field) in physical.schema().fields().iter().enumerate() {
        let bytes = logical_bytes(&physical.column(index), first_frame.num_rows());
        column_widths.push(json!({
            "index": index,
            "name": field.name(),
            "codec": codec_label(profile.decisions[index].codec),
            "physicalBytes": bytes,
            "bytesPerRow": bytes as f64 / first_frame.num_rows() as f64,
        }));
    }

    // ---------- 3) Zstd 等级 × 帧行数：同窗口传输字节与编码耗时 ----------
    let levels = [3, 6, 9, 19];
    let pages = [args.page, if args.page == 4_000 { 2_000 } else { 4_000 }];
    let mut level_rows = Vec::new();
    let mut page_rows_out = Vec::new();
    let end_frame = encode_end_frame(
        &EndBody::new(args.rows as u64, 0, EndReason::Complete),
        schema_hash,
    )
    .expect("end frame");

    for page in pages {
        for level in levels {
            let mut total = 0usize;
            let mut encode_ms = 0f64;
            let mut frame_ms: Vec<f64> = Vec::new();
            let mut frames = 0usize;
            let mut first_frame_bytes = 0usize;
            let mut first_frame_ms = 0f64;
            let mut offset = 0usize;
            while offset < batch.num_rows() {
                let len = page.min(batch.num_rows() - offset);
                let slice = batch.slice(offset, len);
                let started = std::time::Instant::now();
                let payload = encode_data_payload(&slice, &profile).expect("payload");
                let frame = seal_len(&payload, level);
                let elapsed = started.elapsed().as_secs_f64() * 1e3;
                if offset == 0 {
                    first_frame_bytes = frame;
                    first_frame_ms = elapsed;
                }
                total += frame;
                encode_ms += elapsed;
                frame_ms.push(elapsed);
                frames += 1;
                offset += len;
            }
            let schema_frame = {
                let stats = SchemaStats::from_profile(&profile);
                encode_schema_frame(&schema_message, Some(&stats), schema_hash).expect("schema")
            };
            let total_with_schema = total + schema_frame.len() + end_frame.len();
            let row = json!({
                "frameRows": page,
                "zstdLevel": level,
                "dataFrames": frames,
                "dataBytes": total,
                "schemaBytes": schema_frame.len(),
                "endBytes": end_frame.len(),
                "streamBytes": total_with_schema,
                "bytesPerRow": total_with_schema as f64 / batch.num_rows() as f64,
                "encodeMsTotal": encode_ms,
                "encodeMsPerFrameMean": encode_ms / frames as f64,
                "encodeMsP50": percentile(&frame_ms, 50.0),
                "encodeMsP95": percentile(&frame_ms, 95.0),
                "firstFrameBytes": first_frame_bytes,
                "firstFrameEncodeMs": first_frame_ms,
            });
            if page == args.page {
                level_rows.push(row.clone());
            }
            page_rows_out.push(row);
        }
    }

    // ---------- 4) 载荷冗余 ----------
    let parts = split_payload(&first_frame, &profile);
    let alignment: usize = (0..physical.num_columns())
        .map(|index| padding_bytes(&physical.column(index), first_frame.num_rows()))
        .sum();

    // 每帧字典重复：第 2..N 帧的字典部分可回收（估算 = 帧总量 - 仅 RecordBatch 量和）。
    let mut dict_repeat_savings = 0usize;
    let mut dict_total_bytes = 0usize;
    let mut frame_index = 0usize;
    let mut offset = 0usize;
    let mut dict_repeat_by_level: BTreeMap<i32, usize> = BTreeMap::new();
    for level in [3, 9, 19] {
        dict_repeat_by_level.insert(level, 0);
    }
    while offset < batch.num_rows() {
        let len = args.page.min(batch.num_rows() - offset);
        let slice = batch.slice(offset, len);
        let parts = split_payload(&slice, &profile);
        let body = payload_of_physical(&parts);
        dict_total_bytes += parts.dict_bytes.len();
        if frame_index > 0 {
            for level in [3, 9, 19] {
                let full = seal_len(&body, level);
                let without_dict = seal_len(&parts.batch_bytes, level);
                *dict_repeat_by_level.get_mut(&level).expect("level") +=
                    full.saturating_sub(without_dict);
            }
        }
        offset += len;
        frame_index += 1;
    }
    dict_repeat_savings = dict_repeat_by_level[&3];

    let stats = SchemaStats::from_profile(&profile);
    let schema_with_stats = encode_schema_frame(&schema_message, Some(&stats), schema_hash)
        .expect("schema with stats")
        .len();
    let schema_without_stats = encode_schema_frame(&schema_message, None, schema_hash)
        .expect("schema without stats")
        .len();
    let stats_json_len = speedteam_protocol::encode_stats_json(&stats)
        .expect("stats json")
        .len();

    let mut per_column_raw = BTreeMap::new();
    for (index, field) in physical.schema().fields().iter().enumerate() {
        per_column_raw.insert(
            field.name().to_string(),
            json!({
                "codec": codec_label(profile.decisions[index].codec),
                "physicalBytes": logical_bytes(&physical.column(index), first_frame.num_rows()),
            }),
        );
    }

    let redundancy = json!({
        "frame": {
            "frameRows": first_frame.num_rows(),
            "uncompressedBody": parts.body_len,
            "compressedFrame": base_first_zstd,
            "headerPlusPrefix": FRAME_HEADER_LEN + PREFIX_LEN,
            "dictMessages": parts.dict_count,
            "dictBytes": parts.dict_bytes.len(),
            "dictMessageMetaBytes": 8 * parts.dict_count,
            "recordBatchMessageBytes": parts.batch_bytes.len(),
            "recordBatchMetadataBytes": metadata_len(&parts.batch_bytes),
            "alignmentPaddingBytes": alignment,
            "shape": "zstd(字典消息 + RecordBatch 消息)",
        },
        "window": {
            "frames": frame_index,
            "dictBytesAllFrames": dict_total_bytes,
            "dictRepeatReclaimableBytes": dict_repeat_savings,
            "dictRepeatReclaimableByLevel": dict_repeat_by_level,
            "headerPrefixAllFrames": frame_index * (FRAME_HEADER_LEN + PREFIX_LEN),
        },
        "schema": {
            "schemaFrameWithStats": schema_with_stats,
            "schemaFrameWithoutStats": schema_without_stats,
            "statsJsonBytes": stats_json_len,
            "statsReclaimableBytes": schema_with_stats - schema_without_stats,
        },
    });

    // ---------- 5) 结构性提案：各项可回收字节 ----------
    let mut proposals = Vec::new();

    // (a) 帧边界：整窗口单帧 vs 现有 4000 行分帧（>4000 行属协议硬界变更）。
    let whole_body = encode_data_payload(&batch, &profile).expect("whole payload");
    for level in [3, 9, 19] {
        let framed = page_rows_out
            .iter()
            .find(|row| {
                row["frameRows"].as_u64() == Some(args.page as u64)
                    && row["zstdLevel"].as_u64() == Some(level as u64)
            })
            .and_then(|row| row["dataBytes"].as_u64())
            .unwrap_or(0) as usize;
        let single = seal_len(&whole_body, level);
        proposals.push(json!({
            "id": "frame_boundary_single_40k",
            "note": "把 4 万行放进 1 个 DATA 帧（当前硬界 4000 行，需协议变更）",
            "zstdLevel": level,
            "framedDataBytes": framed,
            "singleFrameBytes": single,
            "reclaimableBytes": framed.saturating_sub(single),
        }));
    }

    // (b) 字典键宽 Int8/Int16（物理承载固定 Dictionary<Int32, T>，需 profile 变更）。
    {
        let mut narrowed: Vec<ArrayRef> = physical.columns().to_vec();
        let mut fields: Vec<Arc<arrow::datatypes::Field>> = physical.schema().fields().to_vec();
        let mut narrowed_columns = 0usize;
        for index in 0..physical.num_columns() {
            let data_type = physical.schema().field(index).data_type().clone();
            let DataType::Dictionary(key, value_type) = data_type else {
                continue;
            };
            if !matches!(*key, DataType::Int32) {
                continue;
            }
            let dict = physical
                .column(index)
                .as_any()
                .downcast_ref::<arrow::array::DictionaryArray<arrow::datatypes::Int32Type>>()
                .expect("dictionary");
            let distinct = dict.values().len();
            let array: ArrayRef = if distinct <= i8::MAX as usize {
                narrow_dict_keys::<arrow::datatypes::Int8Type>(dict)
            } else if distinct <= i16::MAX as usize {
                narrow_dict_keys::<arrow::datatypes::Int16Type>(dict)
            } else {
                continue;
            };
            narrowed_columns += 1;
            fields[index] = Arc::new(fields[index].as_ref().clone().with_data_type(
                DataType::Dictionary(
                    if distinct <= i8::MAX as usize {
                        Box::new(DataType::Int8)
                    } else {
                        Box::new(DataType::Int16)
                    },
                    value_type.clone(),
                ),
            ));
            narrowed[index] = array;
        }
        if narrowed_columns > 0 {
            let schema = Arc::new(arrow::datatypes::Schema::new_with_metadata(
                fields,
                physical.schema().metadata().clone(),
            ));
            let batch_narrow = RecordBatch::try_new(schema, narrowed).expect("narrow batch");
            let parts_narrow = split_physical(&batch_narrow);
            let body = payload_of_physical(&parts_narrow);
            for level in [3, 9, 19] {
                proposals.push(json!({
                    "id": "dict_key_width",
                    "note": format!("{narrowed_columns} 个字典列键宽 4 B → 1/2 B（物理承载变更，需 profile 变更）"),
                    "zstdLevel": level,
                    "baselineFrameBytes": seal_len(&payload_of_physical(&parts), level),
                    "narrowedFrameBytes": seal_len(&body, level),
                    "reclaimablePerFrameBytes": seal_len(&payload_of_physical(&parts), level)
                        .saturating_sub(seal_len(&body, level)),
                }));
            }
        }
    }

    // (c) Int32 列收窄到 Int8/Int16（规则表未覆盖，需 profile 变更）。
    {
        let mut columns_narrow: Vec<ArrayRef> = first_frame.columns().to_vec();
        let mut touched = Vec::new();
        let mut fields: Vec<Arc<arrow::datatypes::Field>> = first_frame.schema().fields().to_vec();
        for index in 0..first_frame.num_columns() {
            let DataType::Int32 = first_frame.schema().field(index).data_type() else {
                continue;
            };
            let values = first_frame
                .column(index)
                .as_any()
                .downcast_ref::<arrow::array::Int32Array>()
                .expect("int32");
            let (min, max) = (0..values.len()).fold((i32::MAX, i32::MIN), |acc, row| {
                (acc.0.min(values.value(row)), acc.1.max(values.value(row)))
            });
            let (array, data_type): (ArrayRef, DataType) = if min >= 0 && max <= u8::MAX as i32 {
                (
                    Arc::new(
                        arrow::compute::cast(first_frame.column(index), &DataType::UInt8)
                            .expect("cast uint8"),
                    ),
                    DataType::UInt8,
                )
            } else if min >= i16::MIN as i32 && max <= i16::MAX as i32 {
                (
                    Arc::new(
                        arrow::compute::cast(first_frame.column(index), &DataType::Int16)
                            .expect("cast int16"),
                    ),
                    DataType::Int16,
                )
            } else {
                continue;
            };
            touched.push(first_frame.schema().field(index).name().clone());
            fields[index] = Arc::new(fields[index].as_ref().clone().with_data_type(data_type));
            columns_narrow[index] = array;
        }
        if !touched.is_empty() {
            let schema = Arc::new(arrow::datatypes::Schema::new_with_metadata(
                fields,
                first_frame.schema().metadata().clone(),
            ));
            let batch_narrow = RecordBatch::try_new(schema, columns_narrow).expect("int narrow");
            for level in [3, 9, 19] {
                let base = seal_len(&base_first, level);
                let narrow = encode_data_payload(&batch_narrow, &profile)
                    .map(|payload| seal_len(&payload, level))
                    .unwrap_or(0);
                proposals.push(json!({
                    "id": "int_narrowing",
                    "note": format!("Int32 → Int8/Int16：{}（需 profile 变更）", touched.join(",")),
                    "zstdLevel": level,
                    "baselineFrameBytes": base,
                    "narrowedFrameBytes": narrow,
                    "reclaimablePerFrameBytes": base.saturating_sub(narrow),
                }));
            }
        }
    }

    // (d) 单调文本前缀剥离 + 数字 delta（order_no 形如 order-00012345）。
    {
        let index = schema
            .fields()
            .iter()
            .position(|field| field.name() == "order_no");
        if let Some(index) = index {
            let strings = first_frame
                .column(index)
                .as_any()
                .downcast_ref::<arrow::array::StringArray>()
                .expect("utf8");
            let numeric: Vec<i32> = (0..strings.len())
                .map(|row| {
                    strings.value(row)[6..]
                        .parse::<i32>()
                        .expect("order number suffix")
                })
                .collect();
            let mut columns_proxy: Vec<ArrayRef> = first_frame.columns().to_vec();
            columns_proxy[index] = Arc::new(arrow::array::Int32Array::from(numeric));
            let mut fields: Vec<Arc<arrow::datatypes::Field>> =
                first_frame.schema().fields().to_vec();
            fields[index] = Arc::new(
                fields[index]
                    .as_ref()
                    .clone()
                    .with_data_type(DataType::Int32),
            );
            let schema_proxy = Arc::new(arrow::datatypes::Schema::new_with_metadata(
                fields,
                first_frame.schema().metadata().clone(),
            ));
            let batch_proxy = RecordBatch::try_new(schema_proxy, columns_proxy).expect("proxy");
            let mut decisions = profile.decisions.clone();
            decisions[index].codec = CodecId::Delta;
            let profile_proxy = CodecProfile::new(decisions);
            for level in [3, 9, 19] {
                let base = seal_len(&base_first, level);
                let proxy = encode_data_payload(&batch_proxy, &profile_proxy)
                    .map(|payload| seal_len(&payload, level))
                    .unwrap_or(0);
                proposals.push(json!({
                    "id": "text_prefix_delta",
                    "note": "order_no 剥掉常量前缀后按 Int32 delta 承载（新 codec，需 profile 变更）",
                    "zstdLevel": level,
                    "baselineFrameBytes": base,
                    "proxyFrameBytes": proxy,
                    "reclaimablePerFrameBytes": base.saturating_sub(proxy),
                }));
            }
        }
    }

    // ---------- 6) 组合场景：Int 收窄 + 前缀 delta + 字典键宽 + 字典跨帧复用 ----------
    let order_index = schema
        .fields()
        .iter()
        .position(|field| field.name() == "order_no");
    let mut combined_decisions = profile.decisions.clone();
    if let Some(index) = order_index {
        combined_decisions[index].codec = CodecId::Delta;
    }
    let combined_profile = CodecProfile::new(combined_decisions);
    let mut combined_by_level: BTreeMap<i32, serde_json::Value> = BTreeMap::new();
    for level in [9, 19] {
        let mut total = 0usize;
        let mut dict_cost = 0usize;
        let mut offset = 0usize;
        let mut frame_no = 0usize;
        while offset < batch.num_rows() {
            let len = args.page.min(batch.num_rows() - offset);
            let slice = batch.slice(offset, len);
            let logical = transform_slice(&slice, order_index);
            let physical_opt = speedteam_protocol::build_frame_batch(&logical, &combined_profile)
                .expect("combined physical");
            let (narrowed, _) = narrow_dict_batch(&physical_opt);
            let parts = split_physical(&narrowed);
            let body = payload_of_physical(&parts);
            let full = seal_len(&body, level);
            total += full;
            if frame_no > 0 {
                dict_cost += full.saturating_sub(seal_len(&parts.batch_bytes, level));
            }
            offset += len;
            frame_no += 1;
        }
        let with_reuse = total.saturating_sub(dict_cost);
        let gzip = 3_091_849f64;
        combined_by_level.insert(
            level,
            json!({
                "zstdLevel": level,
                "dataBytesNoReuse": total,
                "dictReuseSavings": dict_cost,
                "dataBytesWithReuse": with_reuse,
                "streamBytesWithReuse": with_reuse + schema_with_stats - 598 + end_frame.len(),
                "ratioOfGzip": (with_reuse + schema_with_stats - 598 + end_frame.len()) as f64 / gzip,
            }),
        );
    }

    // ---------- 7) 逐列压缩归属（单列帧，含消息开销，近似可加） ----------
    let mut column_compressed = Vec::new();
    let mut sum3 = 0usize;
    let mut sum19 = 0usize;
    for (index, field) in schema.fields().iter().enumerate() {
        let single_schema = Arc::new(arrow::datatypes::Schema::new(vec![field.as_ref().clone()]));
        let single = RecordBatch::try_new(single_schema, vec![first_frame.column(index).clone()])
            .expect("single column batch");
        let single_profile = CodecProfile::new(vec![profile.decisions[index]]);
        let Ok(payload) = encode_data_payload(&single, &single_profile) else {
            continue;
        };
        let at3 = seal_len(&payload, 3);
        let at19 = seal_len(&payload, 19);
        sum3 += at3;
        sum19 += at19;
        column_compressed.push(json!({
            "index": index,
            "name": field.name(),
            "codec": codec_label(profile.decisions[index].codec),
            "bytesL3": at3,
            "bytesL19": at19,
        }));
    }

    let report = json!({
        "generatedAt": chrono_like_now(),
        "path": args.path,
        "rows": batch.num_rows(),
        "columns": batch.num_columns(),
        "sampleRows": args.sample_rows,
        "baseline": {
            "frameRows": args.page,
            "zstdLevel": 3,
            "firstFrameBytes": base_first_zstd,
            "streamBytes": level_rows.iter()
                .find(|row| row["zstdLevel"] == 3)
                .map(|row| row["streamBytes"].clone()),
        },
        "columnStats": columns,
        "columnWidths": column_widths,
        "ablation": ablation,
        "levelAndPage": page_rows_out,
        "redundancy": redundancy,
        "proposals": proposals,
        "combinedScenario": combined_by_level,
        "columnCompressed": column_compressed,
        "columnCompressedSum": {"bytesL3": sum3, "bytesL19": sum19},
        "perColumnRaw": per_column_raw,
    });

    let text = serde_json::to_string_pretty(&report).expect("json");
    match &args.out {
        Some(path) => {
            std::fs::write(path, format!("{text}\n")).expect("write report");
            println!("wrote {path}");
        }
        None => println!("{text}"),
    }
}

/// 取字典值数组（任意键宽）。
fn dictionary_values(array: &ArrayRef) -> ArrayRef {
    let key = match array.data_type() {
        DataType::Dictionary(key, _) => (**key).clone(),
        _ => return array.clone(),
    };
    match key {
        DataType::Int8 => array
            .as_any()
            .downcast_ref::<arrow::array::DictionaryArray<arrow::datatypes::Int8Type>>()
            .expect("dict i8")
            .values()
            .clone(),
        DataType::Int16 => array
            .as_any()
            .downcast_ref::<arrow::array::DictionaryArray<arrow::datatypes::Int16Type>>()
            .expect("dict i16")
            .values()
            .clone(),
        _ => array
            .as_any()
            .downcast_ref::<arrow::array::DictionaryArray<arrow::datatypes::Int32Type>>()
            .expect("dict i32")
            .values()
            .clone(),
    }
}

/// 把物理 batch 的所有字典列键宽降到 Int8/Int16（仅 Int32 键需要）。
fn narrow_dict_batch(physical: &RecordBatch) -> (RecordBatch, usize) {
    let mut columns: Vec<ArrayRef> = physical.columns().to_vec();
    let mut fields: Vec<Arc<arrow::datatypes::Field>> = physical.schema().fields().to_vec();
    let mut narrowed = 0usize;
    for index in 0..physical.num_columns() {
        let data_type = physical.schema().field(index).data_type().clone();
        let DataType::Dictionary(key, value_type) = data_type else {
            continue;
        };
        // profile v3 已按基数选窄键，Int8/Int16 无需再收。
        if !matches!(*key, DataType::Int32) {
            continue;
        }
        let dict = physical
            .column(index)
            .as_any()
            .downcast_ref::<arrow::array::DictionaryArray<arrow::datatypes::Int32Type>>()
            .expect("dictionary");
        let distinct = dict.values().len();
        let (array, key_type): (ArrayRef, DataType) = if distinct <= i8::MAX as usize {
            (
                narrow_dict_keys::<arrow::datatypes::Int8Type>(dict),
                DataType::Int8,
            )
        } else if distinct <= i16::MAX as usize {
            (
                narrow_dict_keys::<arrow::datatypes::Int16Type>(dict),
                DataType::Int16,
            )
        } else {
            continue;
        };
        narrowed += 1;
        fields[index] = Arc::new(
            fields[index]
                .as_ref()
                .clone()
                .with_data_type(DataType::Dictionary(Box::new(key_type), value_type.clone())),
        );
        columns[index] = array;
    }
    let schema = Arc::new(arrow::datatypes::Schema::new_with_metadata(
        fields,
        physical.schema().metadata().clone(),
    ));
    (
        RecordBatch::try_new(schema, columns).expect("narrow batch"),
        narrowed,
    )
}

/// 组合场景的逻辑变换：Int32 收窄 + order_no 常量前缀剥离（转 Int32 数字）。
fn transform_slice(slice: &RecordBatch, order_index: Option<usize>) -> RecordBatch {
    let mut columns: Vec<ArrayRef> = slice.columns().to_vec();
    let mut fields: Vec<Arc<arrow::datatypes::Field>> = slice.schema().fields().to_vec();
    for index in 0..slice.num_columns() {
        if Some(index) == order_index {
            let strings = slice
                .column(index)
                .as_any()
                .downcast_ref::<arrow::array::StringArray>()
                .expect("utf8");
            let numeric: Vec<i32> = (0..strings.len())
                .map(|row| strings.value(row)[6..].parse::<i32>().expect("suffix"))
                .collect();
            columns[index] = Arc::new(arrow::array::Int32Array::from(numeric));
            fields[index] = Arc::new(
                fields[index]
                    .as_ref()
                    .clone()
                    .with_data_type(DataType::Int32),
            );
            continue;
        }
        let DataType::Int32 = fields[index].data_type() else {
            continue;
        };
        let values = slice
            .column(index)
            .as_any()
            .downcast_ref::<arrow::array::Int32Array>()
            .expect("int32");
        if values.len() == 0 {
            continue;
        }
        let (min, max) = (0..values.len()).fold((i32::MAX, i32::MIN), |acc, row| {
            (acc.0.min(values.value(row)), acc.1.max(values.value(row)))
        });
        let (target, cast_to) = if min >= 0 && max <= u8::MAX as i32 {
            (DataType::UInt8, DataType::UInt8)
        } else if min >= i16::MIN as i32 && max <= i16::MAX as i32 {
            (DataType::Int16, DataType::Int16)
        } else {
            continue;
        };
        columns[index] = Arc::new(arrow::compute::cast(&values, &cast_to).expect("cast narrow"));
        fields[index] = Arc::new(fields[index].as_ref().clone().with_data_type(target));
    }
    let schema = Arc::new(arrow::datatypes::Schema::new_with_metadata(
        fields,
        slice.schema().metadata().clone(),
    ));
    RecordBatch::try_new(schema, columns).expect("transformed batch")
}

/// 把 Dictionary<Int32, T> 的键改窄到 K（Int8/Int16）。
fn narrow_dict_keys<K>(
    dict: &arrow::array::DictionaryArray<arrow::datatypes::Int32Type>,
) -> ArrayRef
where
    K: arrow::datatypes::ArrowDictionaryKeyType,
    K::Native: TryFrom<i32> + Copy,
{
    let keys: arrow::array::PrimitiveArray<K> = (0..dict.len())
        .map(|row| {
            if dict.is_null(row) {
                None
            } else {
                K::Native::try_from(dict.keys().value(row)).ok()
            }
        })
        .collect();
    Arc::new(
        arrow::array::DictionaryArray::<K>::try_new(keys, Arc::clone(dict.values()))
            .expect("narrow dictionary"),
    )
}

fn chrono_like_now() -> String {
    // 避免引入 chrono：用系统时间秒数即可。
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_secs())
        .unwrap_or(0);
    format!("unix:{secs}")
}
