//! Parquet 只读数据源。
//!
//! 首期约束：不缓存全量列存；按请求行范围定位 row group 后即时读取。
//! 不做投影下推（首期固定全列），列裁剪留到 v1.1 之后。

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arrow::compute::concat_batches;
use arrow::datatypes::SchemaRef;
use arrow::record_batch::RecordBatch;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use parquet::file::metadata::ParquetMetaData;
use tracing::debug;

use crate::source::DatasetSource;
use crate::DatasetError;

/// 基于 Parquet 文件的只读数据集。
#[derive(Debug)]
pub struct ParquetSource {
    key: String,
    path: PathBuf,
    schema: SchemaRef,
    row_count: u64,
    /// 每个 row group 的行数，用于把绝对行号映射到 row group。
    row_groups: Vec<u64>,
    metadata: Arc<ParquetMetaData>,
}

impl ParquetSource {
    /// 打开文件并读取元数据（不物化数据）。
    pub fn open(key: impl Into<String>, path: impl Into<PathBuf>) -> Result<Self, DatasetError> {
        let key = key.into();
        let path = path.into();
        let builder = ParquetRecordBatchReaderBuilder::try_new(File::open(&path)?)?;
        let schema = builder.schema().clone();
        let metadata = builder.metadata().clone();
        let row_groups: Vec<u64> = metadata
            .row_groups()
            .iter()
            .map(|group| group.num_rows() as u64)
            .collect();
        let row_count = row_groups.iter().sum();

        debug!(
            dataset = %key,
            rows = row_count,
            row_groups = row_groups.len(),
            "parquet source opened"
        );

        Ok(Self {
            key,
            path,
            schema,
            row_count,
            row_groups,
            metadata,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn row_group_count(&self) -> usize {
        self.row_groups.len()
    }

    pub fn metadata(&self) -> &ParquetMetaData {
        &self.metadata
    }

    /// 把绝对行范围映射为 `(row_groups, 组内起始偏移, 读取行数)`。
    fn locate(&self, offset: u64, limit: usize) -> Option<(Vec<usize>, usize, usize)> {
        if limit == 0 || offset >= self.row_count {
            return None;
        }
        let take = ((self.row_count - offset) as usize).min(limit);

        let mut groups = Vec::new();
        let mut rows_before = 0u64;
        let mut local_offset = 0usize;
        for (index, group_rows) in self.row_groups.iter().copied().enumerate() {
            let group_end = rows_before + group_rows;
            if group_end <= offset {
                rows_before = group_end;
                continue;
            }
            if groups.is_empty() {
                local_offset = (offset - rows_before) as usize;
            }
            groups.push(index);
            if group_end >= offset + take as u64 {
                break;
            }
            rows_before = group_end;
        }

        Some((groups, local_offset, take))
    }
}

impl DatasetSource for ParquetSource {
    fn key(&self) -> &str {
        &self.key
    }

    fn schema(&self) -> SchemaRef {
        self.schema.clone()
    }

    fn row_count(&self) -> u64 {
        self.row_count
    }

    fn read_batch(&self, offset: u64, limit: usize) -> Result<RecordBatch, DatasetError> {
        let Some((row_groups, local_offset, take)) = self.locate(offset, limit) else {
            return Ok(RecordBatch::new_empty(self.schema.clone()));
        };

        let builder = ParquetRecordBatchReaderBuilder::try_new(File::open(&self.path)?)?;
        let reader = builder
            .with_row_groups(row_groups)
            .with_batch_size(take)
            .with_offset(local_offset)
            .with_limit(take)
            .build()?;

        let batches: Vec<RecordBatch> = reader.collect::<Result<_, _>>()?;
        if batches.is_empty() {
            return Ok(RecordBatch::new_empty(self.schema.clone()));
        }
        Ok(concat_batches(&self.schema, &batches)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::test_support::write_parquet;
    use arrow::array::{Array, Int64Array};
    use std::sync::Arc;

    fn fixture(rows: i64) -> (tempfile::TempDir, ParquetSource) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sales.parquet");
        write_parquet(&path, rows, 1_000);
        let source = ParquetSource::open("sales", &path).unwrap();
        (dir, source)
    }

    #[test]
    fn reads_metadata_without_materializing() {
        let (_dir, source) = fixture(2_500);
        assert_eq!(source.row_count(), 2_500);
        assert_eq!(source.row_group_count(), 3);
        assert_eq!(source.schema().fields().len(), 3);
        assert_eq!(source.schema().field(0).name(), "id");
    }

    #[test]
    fn reads_first_frame() {
        let (_dir, source) = fixture(5_000);
        let batch = source.read_batch(0, 1_000).unwrap();
        assert_eq!(batch.num_rows(), 1_000);
        let ids = batch
            .column(0)
            .as_any()
            .downcast_ref::<Int64Array>()
            .unwrap();
        assert_eq!(ids.value(0), 0);
        assert_eq!(ids.value(999), 999);
    }

    #[test]
    fn reads_across_row_group_boundary() {
        let (_dir, source) = fixture(5_000);
        let batch = source.read_batch(500, 2_000).unwrap();
        assert_eq!(batch.num_rows(), 2_000);
        let ids = batch
            .column(0)
            .as_any()
            .downcast_ref::<Int64Array>()
            .unwrap();
        // 跨越 1000 行 row group 边界仍连续。
        assert_eq!(ids.value(0), 500);
        assert_eq!(ids.value(499), 999);
        assert_eq!(ids.value(500), 1_000);
        assert_eq!(ids.value(1_999), 2_499);
    }

    #[test]
    fn tail_batch_is_truncated() {
        let (_dir, source) = fixture(2_500);
        let batch = source.read_batch(2_000, 2_000).unwrap();
        assert_eq!(batch.num_rows(), 500);
        let ids = batch
            .column(0)
            .as_any()
            .downcast_ref::<Int64Array>()
            .unwrap();
        assert_eq!(ids.value(0), 2_000);
        assert_eq!(ids.value(499), 2_499);
    }

    #[test]
    fn out_of_range_returns_empty_batch() {
        let (_dir, source) = fixture(1_500);
        let batch = source.read_batch(1_500, 1_000).unwrap();
        assert_eq!(batch.num_rows(), 0);
        assert_eq!(batch.num_columns(), 3);
        let zero = source.read_batch(10, 0).unwrap();
        assert_eq!(zero.num_rows(), 0);
    }

    #[test]
    fn sample_defaults_to_head() {
        let (_dir, source) = fixture(2_500);
        let sample = source.sample(2_000).unwrap();
        assert_eq!(sample.num_rows(), 2_000);
        let small = source.read_batch(0, 100).unwrap();
        assert_eq!(small.num_rows(), 100);
    }

    #[test]
    fn expose_trait_object() {
        let (_dir, source) = fixture(10);
        let dynamic: Arc<dyn DatasetSource> = Arc::new(source);
        assert_eq!(dynamic.key(), "sales");
        assert_eq!(dynamic.row_count(), 10);
    }
}
