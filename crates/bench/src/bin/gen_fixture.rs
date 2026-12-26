//! 生成 500 万 × 30 列的基准 fixture（数据文件不入库，脚本入库）。
//!
//! 列分布按 v1.0 验收口径：单调列（delta 命中）、低基数列（dictionary 命中）、
//! 高基数文本与浮点（plain + Zstd）、少量可空列。ADR §7.1 原文未随团队材料下发，
//! 这里把「列名 / 类型 / 基数」全部写成常量，便于与 ADR 对齐后一处替换。
//!
//! 用法：
//! ```bash
//! cargo run -p speedteam-bench --bin gen-fixture --release -- \
//!   --rows 5000000 --out fixtures/sales-5m.parquet
//! ```

use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use arrow::array::{
    ArrayRef, Float32Array, Float64Array, Int32Array, Int64Array, Int8Array, StringArray,
};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use parquet::arrow::ArrowWriter;
use parquet::basic::Compression;
use parquet::file::properties::WriterProperties;

const DEFAULT_ROWS: u64 = 5_000_000;
const DEFAULT_BATCH: usize = 65_536;
const DEFAULT_JSON_SAMPLE: u64 = 200_000;

/// 单列定义：名字 + 类型 + 基数（文本列取前 N 个取值循环）。
struct ColumnSpec {
    name: &'static str,
    kind: Kind,
}

#[derive(Clone, Copy)]
enum Kind {
    /// 单调递增 Int64，步长固定（delta 命中）。
    Monotonic(i64),
    /// 低基数文本，基数为 N（dictionary 命中）。
    Dict(&'static [&'static str]),
    /// 高基数文本，基数 N（plain + Zstd）。
    HighCard(&'static str, u64),
    /// Int32 低基数整数。
    IntLow(i32),
    F64,
    F32,
    I8Flag,
    NullableText(&'static str, u64, u8),
}

const REGIONS: [&str; 8] = [
    "cn-east", "cn-north", "cn-south", "cn-west", "ap-east", "ap-south", "eu-west", "us-east",
];
const CHANNELS: [&str; 6] = ["web", "app", "mini", "store", "partner", "api"];
const STATUS: [&str; 5] = ["paid", "shipped", "done", "refund", "hold"];
const CATEGORIES: [&str; 12] = [
    "food", "drink", "home", "tech", "kids", "beauty", "sport", "auto", "book", "pet", "office",
    "gift",
];
const SEGMENTS: [&str; 4] = ["smb", "ka", "gov", "edu"];
const DEVICES: [&str; 3] = ["ios", "android", "pc"];
const CURRENCIES: [&str; 5] = ["CNY", "USD", "EUR", "JPY", "HKD"];
const WAREHOUSES: [&str; 10] = [
    "wh-a1", "wh-a2", "wh-b1", "wh-b2", "wh-c1", "wh-c2", "wh-d1", "wh-d2", "wh-e1", "wh-e2",
];
const TAGS: [&str; 50] = [
    "t00", "t01", "t02", "t03", "t04", "t05", "t06", "t07", "t08", "t09", "t10", "t11", "t12",
    "t13", "t14", "t15", "t16", "t17", "t18", "t19", "t20", "t21", "t22", "t23", "t24", "t25",
    "t26", "t27", "t28", "t29", "t30", "t31", "t32", "t33", "t34", "t35", "t36", "t37", "t38",
    "t39", "t40", "t41", "t42", "t43", "t44", "t45", "t46", "t47", "t48", "t49",
];

fn columns() -> Vec<ColumnSpec> {
    vec![
        ColumnSpec {
            name: "id",
            kind: Kind::Monotonic(1),
        },
        ColumnSpec {
            name: "event_ts",
            kind: Kind::Monotonic(1_000),
        },
        ColumnSpec {
            name: "updated_at",
            kind: Kind::Monotonic(500),
        },
        ColumnSpec {
            name: "region",
            kind: Kind::Dict(&REGIONS),
        },
        ColumnSpec {
            name: "channel",
            kind: Kind::Dict(&CHANNELS),
        },
        ColumnSpec {
            name: "status",
            kind: Kind::Dict(&STATUS),
        },
        ColumnSpec {
            name: "category",
            kind: Kind::Dict(&CATEGORIES),
        },
        ColumnSpec {
            name: "segment",
            kind: Kind::Dict(&SEGMENTS),
        },
        ColumnSpec {
            name: "device",
            kind: Kind::Dict(&DEVICES),
        },
        ColumnSpec {
            name: "currency",
            kind: Kind::Dict(&CURRENCIES),
        },
        ColumnSpec {
            name: "warehouse",
            kind: Kind::Dict(&WAREHOUSES),
        },
        ColumnSpec {
            name: "tag",
            kind: Kind::Dict(&TAGS),
        },
        ColumnSpec {
            name: "sku",
            kind: Kind::HighCard("sku", 200_000),
        },
        ColumnSpec {
            name: "order_no",
            kind: Kind::HighCard("order", u64::MAX),
        },
        ColumnSpec {
            name: "customer",
            kind: Kind::HighCard("cus", 150_000),
        },
        ColumnSpec {
            name: "city",
            kind: Kind::HighCard("city", 300),
        },
        ColumnSpec {
            name: "note",
            kind: Kind::HighCard("note", 1_000),
        },
        ColumnSpec {
            name: "batch",
            kind: Kind::HighCard("batch", 20),
        },
        ColumnSpec {
            name: "amount",
            kind: Kind::F64,
        },
        ColumnSpec {
            name: "discount",
            kind: Kind::F64,
        },
        ColumnSpec {
            name: "unit_price",
            kind: Kind::F64,
        },
        ColumnSpec {
            name: "weight",
            kind: Kind::F64,
        },
        ColumnSpec {
            name: "qty",
            kind: Kind::IntLow(500),
        },
        ColumnSpec {
            name: "product_id",
            kind: Kind::IntLow(5_000),
        },
        ColumnSpec {
            name: "store_id",
            kind: Kind::IntLow(200),
        },
        ColumnSpec {
            name: "supplier_id",
            kind: Kind::IntLow(50),
        },
        ColumnSpec {
            name: "is_new",
            kind: Kind::I8Flag,
        },
        ColumnSpec {
            name: "is_refund",
            kind: Kind::I8Flag,
        },
        ColumnSpec {
            name: "coupon_code",
            kind: Kind::NullableText("cpn", 100, 5),
        },
        ColumnSpec {
            name: "score",
            kind: Kind::F32,
        },
    ]
}

fn schema_of(specs: &[ColumnSpec]) -> Arc<Schema> {
    let fields: Vec<Field> = specs
        .iter()
        .map(|spec| match spec.kind {
            Kind::Monotonic(_) => Field::new(spec.name, DataType::Int64, false),
            Kind::Dict(_) | Kind::HighCard(_, _) | Kind::NullableText(_, _, _) => Field::new(
                spec.name,
                DataType::Utf8,
                matches!(spec.kind, Kind::NullableText(_, _, _)),
            ),
            Kind::IntLow(_) => Field::new(spec.name, DataType::Int32, false),
            Kind::F64 => Field::new(spec.name, DataType::Float64, false),
            Kind::F32 => Field::new(spec.name, DataType::Float32, false),
            Kind::I8Flag => Field::new(spec.name, DataType::Int8, false),
        })
        .collect();
    Arc::new(Schema::new(fields))
}

/// 确定性 LCG，避免引入 rand 依赖。
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0
    }

    fn pick(&mut self, modulo: u64) -> u64 {
        self.next() % modulo
    }
}

fn build_batch(
    specs: &[ColumnSpec],
    schema: Arc<Schema>,
    start: u64,
    len: usize,
    lcg: &mut Lcg,
) -> RecordBatch {
    let mut arrays: Vec<ArrayRef> = Vec::with_capacity(specs.len());
    for spec in specs {
        let array: ArrayRef = match spec.kind {
            Kind::Monotonic(step) => Arc::new(Int64Array::from(
                (0..len)
                    .map(|offset| ((start + offset as u64) as i64) * step)
                    .collect::<Vec<_>>(),
            )),
            Kind::Dict(values) => Arc::new(StringArray::from(
                (0..len)
                    .map(|_| values[lcg.pick(values.len() as u64) as usize])
                    .collect::<Vec<_>>(),
            )),
            Kind::HighCard(prefix, cardinality) => {
                let modulo = if cardinality == u64::MAX {
                    u64::MAX
                } else {
                    cardinality
                };
                Arc::new(StringArray::from(
                    (0..len)
                        .map(|offset| {
                            let value = if cardinality == u64::MAX {
                                start + offset as u64
                            } else {
                                lcg.pick(modulo)
                            };
                            format!("{prefix}-{value:08}")
                        })
                        .collect::<Vec<_>>(),
                ))
            }
            Kind::IntLow(modulo) => Arc::new(Int32Array::from(
                (0..len)
                    .map(|_| lcg.pick(modulo as u64) as i32)
                    .collect::<Vec<_>>(),
            )),
            Kind::F64 => Arc::new(Float64Array::from(
                (0..len)
                    .map(|_| (lcg.pick(1_000_000) as f64) / 100.0)
                    .collect::<Vec<_>>(),
            )),
            Kind::F32 => Arc::new(Float32Array::from(
                (0..len)
                    .map(|_| (lcg.pick(10_000) as f32) / 100.0)
                    .collect::<Vec<_>>(),
            )),
            Kind::I8Flag => Arc::new(Int8Array::from(
                (0..len).map(|_| lcg.pick(2) as i8).collect::<Vec<_>>(),
            )),
            Kind::NullableText(prefix, cardinality, null_pct) => Arc::new(StringArray::from(
                (0..len)
                    .map(|_| {
                        if lcg.pick(100) < u64::from(null_pct) {
                            None
                        } else {
                            Some(format!("{prefix}-{:05}", lcg.pick(cardinality)))
                        }
                    })
                    .collect::<Vec<Option<String>>>(),
            )),
        };
        arrays.push(array);
    }
    RecordBatch::try_new(schema, arrays).expect("batch")
}

/// 用与 parquet 相同的数据源统计 JSON 体积（只统计前 `sample` 行，线性外推）。
fn json_bytes_per_row(specs: &[ColumnSpec], start: u64, len: usize, lcg: &mut Lcg) -> u64 {
    let mut total: u64 = 0;
    for offset in 0..len {
        let mut map = serde_json::Map::with_capacity(specs.len());
        for spec in specs {
            let value = match spec.kind {
                Kind::Monotonic(step) => {
                    serde_json::Value::from(((start + offset as u64) as i64) * step)
                }
                Kind::Dict(values) => {
                    serde_json::Value::from(values[lcg.pick(values.len() as u64) as usize])
                }
                Kind::HighCard(prefix, cardinality) => {
                    let value = if cardinality == u64::MAX {
                        start + offset as u64
                    } else {
                        lcg.pick(cardinality)
                    };
                    serde_json::Value::from(format!("{prefix}-{value:08}"))
                }
                Kind::IntLow(modulo) => serde_json::Value::from(lcg.pick(modulo as u64) as i64),
                Kind::F64 => serde_json::Value::from((lcg.pick(1_000_000) as f64) / 100.0),
                Kind::F32 => serde_json::Value::from((lcg.pick(10_000) as f64) / 100.0),
                Kind::I8Flag => serde_json::Value::from(lcg.pick(2) as i64),
                Kind::NullableText(prefix, cardinality, null_pct) => {
                    if lcg.pick(100) < u64::from(null_pct) {
                        serde_json::Value::Null
                    } else {
                        serde_json::Value::from(format!("{prefix}-{:05}", lcg.pick(cardinality)))
                    }
                }
            };
            map.insert(spec.name.to_string(), value);
        }
        total += serde_json::to_vec(&serde_json::Value::Object(map))
            .map(|bytes| bytes.len() as u64)
            .unwrap_or(0);
    }
    total
}

fn arg_value(args: &[String], key: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == key)
        .and_then(|index| args.get(index + 1).cloned())
}

fn main() -> io::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let rows: u64 = arg_value(&args, "--rows")
        .map(|value| value.parse().expect("--rows"))
        .unwrap_or(DEFAULT_ROWS);
    let batch_rows: usize = arg_value(&args, "--batch")
        .map(|value| value.parse().expect("--batch"))
        .unwrap_or(DEFAULT_BATCH);
    let json_sample: u64 = arg_value(&args, "--json-sample")
        .map(|value| value.parse().expect("--json-sample"))
        .unwrap_or(DEFAULT_JSON_SAMPLE);
    let out = PathBuf::from(
        arg_value(&args, "--out").unwrap_or_else(|| "fixtures/sales-5m.parquet".to_string()),
    );

    let specs = columns();
    let schema = schema_of(&specs);
    let file = File::create(&out)?;
    let properties = WriterProperties::builder()
        .set_compression(Compression::ZSTD(Default::default()))
        .build();
    let mut writer = ArrowWriter::try_new(file, Arc::clone(&schema), Some(properties))
        .map_err(|error| io::Error::other(error.to_string()))?;

    let mut lcg = Lcg(0x5eed_0000_1234_5678);
    let mut written: u64 = 0;
    let started = std::time::Instant::now();
    while written < rows {
        let len = std::cmp::min(batch_rows as u64, rows - written) as usize;
        let batch = build_batch(&specs, Arc::clone(&schema), written, len, &mut lcg);
        writer
            .write(&batch)
            .map_err(|error| io::Error::other(error.to_string()))?;
        written += len as u64;
        if written % (batch_rows as u64 * 16) == 0 || written == rows {
            eprintln!(
                "rows={written}/{} elapsed={:.1}s",
                rows,
                started.elapsed().as_secs_f64()
            );
        }
    }
    writer
        .close()
        .map_err(|error| io::Error::other(error.to_string()))?;

    // 可选：把同样 N 行写成 JSON 数组文件，供「同数据 JSON + gzip」实测对比。
    if let Some(json_out) = arg_value(&args, "--json-out") {
        use std::io::Write;
        let mut json_lcg = Lcg(0x5eed_0000_1234_5678);
        let mut file = std::io::BufWriter::new(File::create(&json_out)?);
        let sample = std::cmp::min(json_sample, rows) as usize;
        let mut done = 0usize;
        file.write_all(b"[")?;
        while done < sample {
            let len = std::cmp::min(batch_rows, sample - done);
            for offset in 0..len {
                let mut map = serde_json::Map::with_capacity(specs.len());
                for spec in &specs {
                    let value = match spec.kind {
                        Kind::Monotonic(step) => {
                            serde_json::Value::from(((done + offset) as i64) * step)
                        }
                        Kind::Dict(values) => serde_json::Value::from(
                            values[json_lcg.pick(values.len() as u64) as usize],
                        ),
                        Kind::HighCard(prefix, cardinality) => {
                            let value = if cardinality == u64::MAX {
                                (done + offset) as u64
                            } else {
                                json_lcg.pick(cardinality)
                            };
                            serde_json::Value::from(format!("{prefix}-{value:08}"))
                        }
                        Kind::IntLow(modulo) => {
                            serde_json::Value::from(json_lcg.pick(modulo as u64) as i64)
                        }
                        Kind::F64 => {
                            serde_json::Value::from((json_lcg.pick(1_000_000) as f64) / 100.0)
                        }
                        Kind::F32 => {
                            serde_json::Value::from((json_lcg.pick(10_000) as f64) / 100.0)
                        }
                        Kind::I8Flag => serde_json::Value::from(json_lcg.pick(2) as i64),
                        Kind::NullableText(prefix, cardinality, null_pct) => {
                            if json_lcg.pick(100) < u64::from(null_pct) {
                                serde_json::Value::Null
                            } else {
                                serde_json::Value::from(format!(
                                    "{prefix}-{:05}",
                                    json_lcg.pick(cardinality)
                                ))
                            }
                        }
                    };
                    map.insert(spec.name.to_string(), value);
                }
                if done + offset > 0 {
                    file.write_all(b",")?;
                }
                serde_json::to_writer(&mut file, &serde_json::Value::Object(map)).unwrap();
            }
            done += len;
        }
        file.write_all(b"]")?;
        file.flush()?;
        eprintln!("json written: {json_out} rows={sample}");
    }

    // JSON 体积：同一数据源（重放同样的 LCG 序列）取前 N 行，线性外推到全表。
    let mut json_lcg = Lcg(0x5eed_0000_1234_5678);
    let sample = std::cmp::min(json_sample, rows) as usize;
    let mut sample_bytes: u64 = 0;
    let mut done = 0usize;
    while done < sample {
        let len = std::cmp::min(batch_rows, sample - done);
        sample_bytes += json_bytes_per_row(&specs, done as u64, len, &mut json_lcg);
        done += len;
    }
    let json_total = (sample_bytes as f64 / sample as f64 * rows as f64) as u64;

    let parquet_bytes = std::fs::metadata(&out)?.len();
    let report = serde_json::json!({
        "out": out.display().to_string(),
        "rows": rows,
        "columns": specs.len(),
        "batch_rows": batch_rows,
        "parquet_bytes": parquet_bytes,
        "parquet_mib": parquet_bytes as f64 / 1024.0 / 1024.0,
        "json_sample_rows": sample,
        "json_bytes_estimated": json_total,
        "json_mib_estimated": json_total as f64 / 1024.0 / 1024.0,
        "json_over_parquet": json_total as f64 / parquet_bytes as f64,
        "elapsed_seconds": started.elapsed().as_secs_f64(),
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
    Ok(())
}
