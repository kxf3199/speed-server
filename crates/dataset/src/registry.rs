//! 数据集注册表：启动时扫描 fixtures 根目录下的 `*.parquet`。
//!
//! `/readyz` 的判定口径：至少一个数据集，且全部数据集 `row_count > 0`。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tracing::info;

use crate::parquet_source::ParquetSource;
use crate::source::DatasetSource;
use crate::DatasetError;

/// 注册表可观测状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryStats {
    pub datasets: usize,
    pub total_rows: u64,
    /// 加载成功但 `row_count == 0` 的数据集 key。
    pub empty_datasets: Vec<String>,
}

/// 只读数据集注册表；`load` 后不再变更。
#[derive(Debug)]
pub struct DatasetRegistry {
    root: PathBuf,
    datasets: BTreeMap<String, Arc<ParquetSource>>,
}

impl DatasetRegistry {
    /// 扫描根目录下的 Parquet 文件；目录不存在或非法文件都会报错。
    pub fn load(root: &Path) -> Result<Self, DatasetError> {
        if !root.is_dir() {
            return Err(DatasetError::InvalidRoot(root.to_path_buf()));
        }

        let mut paths: Vec<PathBuf> = std::fs::read_dir(root)?
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("parquet"))
            })
            .collect();
        paths.sort();

        let mut datasets = BTreeMap::new();
        for path in paths {
            let key = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default()
                .to_string();
            if datasets.contains_key(&key) {
                return Err(DatasetError::DuplicateKey(key));
            }
            let source = ParquetSource::open(&key, &path)?;
            info!(
                dataset = %key,
                rows = source.row_count(),
                path = %path.display(),
                "dataset registered"
            );
            datasets.insert(key, Arc::new(source));
        }

        Ok(Self {
            root: root.to_path_buf(),
            datasets,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn get(&self, key: &str) -> Option<Arc<dyn DatasetSource>> {
        self.datasets
            .get(key)
            .map(|source| Arc::clone(source) as Arc<dyn DatasetSource>)
    }

    pub fn contains(&self, key: &str) -> bool {
        self.datasets.contains_key(key)
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.datasets.keys().map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.datasets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.datasets.is_empty()
    }

    pub fn stats(&self) -> RegistryStats {
        let mut total_rows = 0u64;
        let mut empty_datasets = Vec::new();
        for (key, source) in &self.datasets {
            let rows = source.row_count();
            total_rows += rows;
            if rows == 0 {
                empty_datasets.push(key.clone());
            }
        }
        RegistryStats {
            datasets: self.datasets.len(),
            total_rows,
            empty_datasets,
        }
    }

    /// `/readyz` 判定：非空且无零行数据集。
    pub fn is_ready(&self) -> bool {
        let stats = self.stats();
        stats.datasets > 0 && stats.empty_datasets.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_missing_root() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nope");
        assert!(matches!(
            DatasetRegistry::load(&missing),
            Err(DatasetError::InvalidRoot(_))
        ));
    }

    #[test]
    fn empty_root_is_not_ready() {
        let dir = tempfile::tempdir().unwrap();
        let registry = DatasetRegistry::load(dir.path()).unwrap();
        assert!(registry.is_empty());
        assert_eq!(registry.stats().datasets, 0);
        assert!(!registry.is_ready());
    }

    #[test]
    fn loads_datasets_sorted_by_key() {
        let dir = tempfile::tempdir().unwrap();
        test_support::write_parquet(&dir.path().join("users.parquet"), 10, 1_000);
        test_support::write_parquet(&dir.path().join("sales.parquet"), 2_500, 1_000);
        std::fs::write(dir.path().join("README.txt"), b"ignored").unwrap();

        let registry = DatasetRegistry::load(dir.path()).unwrap();
        assert_eq!(registry.keys().collect::<Vec<_>>(), vec!["sales", "users"]);
        assert!(registry.is_ready());

        let stats = registry.stats();
        assert_eq!(stats.datasets, 2);
        assert_eq!(stats.total_rows, 2_510);
        assert!(stats.empty_datasets.is_empty());

        let sales = registry.get("sales").expect("sales registered");
        assert_eq!(sales.row_count(), 2_500);
        assert_eq!(sales.read_batch(2_499, 10).unwrap().num_rows(), 1);
        assert!(registry.get("missing").is_none());
    }

    #[test]
    fn zero_row_dataset_blocks_readiness() {
        let dir = tempfile::tempdir().unwrap();
        test_support::write_parquet(&dir.path().join("empty.parquet"), 0, 1_000);
        let registry = DatasetRegistry::load(dir.path()).unwrap();
        assert_eq!(registry.stats().empty_datasets, vec!["empty".to_string()]);
        assert!(!registry.is_ready());
    }

    #[test]
    fn invalid_parquet_file_fails_loudly() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("broken.parquet"), b"not parquet").unwrap();
        assert!(DatasetRegistry::load(dir.path()).is_err());
    }
}

/// 测试与示例共用的 Parquet 夹具写入工具。
#[cfg(test)]
pub(crate) mod test_support {
    use std::fs::File;
    use std::path::Path;
    use std::sync::Arc;

    use arrow::array::{ArrayRef, Int64Array, StringArray};
    use arrow::datatypes::{DataType, Field, Schema};
    use arrow::record_batch::RecordBatch;
    use parquet::arrow::ArrowWriter;

    pub(crate) fn fixture_schema() -> Arc<Schema> {
        Arc::new(Schema::new(vec![
            Field::new("id", DataType::Int64, false),
            Field::new("name", DataType::Utf8, true),
            Field::new("region", DataType::Utf8, true),
        ]))
    }

    /// 写入 `rows` 行、按 `row_group_size` 切分 row group 的 Parquet 文件。
    pub(crate) fn write_parquet(path: &Path, rows: i64, row_group_size: usize) {
        let schema = fixture_schema();
        let ids: ArrayRef = Arc::new(Int64Array::from_iter_values(0..rows));
        let names: ArrayRef = Arc::new(StringArray::from_iter_values(
            (0..rows).map(|i| format!("name-{i:07}")),
        ));
        let regions: ArrayRef = Arc::new(StringArray::from_iter_values(
            (0..rows).map(|i| format!("region-{}", i % 5)),
        ));
        let batch = RecordBatch::try_new(schema.clone(), vec![ids, names, regions]).unwrap();

        let file = File::create(path).unwrap();
        let mut writer = ArrowWriter::try_new(file, schema, None).unwrap();
        // 按 row_group_size 分块写入并 flush，显式控制 row group 边界。
        let chunk = row_group_size.max(1) as i64;
        let mut start = 0i64;
        while start < rows {
            let len = (rows - start).min(chunk) as usize;
            writer.write(&batch.slice(start as usize, len)).unwrap();
            writer.flush().unwrap();
            start += len as i64;
        }
        writer.close().unwrap();
    }
}
