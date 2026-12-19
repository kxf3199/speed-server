//! 数据集只读访问抽象。

use arrow::datatypes::SchemaRef;
use arrow::record_batch::RecordBatch;

use crate::DatasetError;

/// 只读数据集。`offset` 为绝对行号，越界返回空批而不是报错。
pub trait DatasetSource: Send + Sync {
    fn key(&self) -> &str;

    fn schema(&self) -> SchemaRef;

    fn row_count(&self) -> u64;

    fn read_batch(&self, offset: u64, limit: usize) -> Result<RecordBatch, DatasetError>;

    /// codec 判定样本；默认从 0 行读。
    fn sample(&self, rows: usize) -> Result<RecordBatch, DatasetError> {
        self.read_batch(0, rows)
    }
}
