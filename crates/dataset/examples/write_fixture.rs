//! 生成一个 Parquet 夹具，便于本地跑 `/healthz`、`/readyz` 与后续联调。
//!
//! 用法：
//! ```bash
//! cargo run -p speedteam-dataset --example write-fixture -- fixtures/sales.parquet 5000
//! ```

use std::fs::File;
use std::path::PathBuf;
use std::sync::Arc;

use arrow::array::{ArrayRef, Int64Array, StringArray};
use arrow::datatypes::{DataType, Field, Schema};
use arrow::record_batch::RecordBatch;
use parquet::arrow::ArrowWriter;
use parquet::file::properties::WriterProperties;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(
        args.next()
            .unwrap_or_else(|| "fixtures/sales.parquet".to_string()),
    );
    let rows: i64 = args
        .next()
        .unwrap_or_else(|| "5000".to_string())
        .parse()
        .expect("rows must be a number");

    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let schema = Arc::new(Schema::new(vec![
        Field::new("id", DataType::Int64, false),
        Field::new("name", DataType::Utf8, true),
        Field::new("region", DataType::Utf8, true),
    ]));
    let ids: ArrayRef = Arc::new(Int64Array::from_iter_values(0..rows));
    let names: ArrayRef = Arc::new(StringArray::from_iter_values(
        (0..rows).map(|i| format!("name-{i:07}")),
    ));
    let regions: ArrayRef = Arc::new(StringArray::from_iter_values(
        (0..rows).map(|i| format!("region-{}", i % 5)),
    ));
    let batch = RecordBatch::try_new(schema.clone(), vec![ids, names, regions])?;

    let props = WriterProperties::builder()
        .set_max_row_group_size(100_000)
        .build();
    let mut writer = ArrowWriter::try_new(File::create(&out)?, schema, Some(props))?;
    if rows > 0 {
        writer.write(&batch)?;
    }
    writer.close()?;

    println!("wrote {rows} rows to {}", out.display());
    Ok(())
}
