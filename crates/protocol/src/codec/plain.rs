//! `plain`：逻辑类型原样保留，唯一允许零拷贝视图绑定的 codec。

use arrow::array::ArrayRef;
use arrow::datatypes::DataType;

use super::{CodecId, ColumnCodec, EncodeScratch, EncodedColumn};
use crate::frame::ProtocolError;

#[derive(Debug, Default, Clone, Copy)]
pub struct PlainCodec;

impl ColumnCodec for PlainCodec {
    fn id(&self) -> CodecId {
        CodecId::Plain
    }

    fn can_encode(&self, _data_type: &DataType) -> bool {
        true
    }

    fn encode(
        &self,
        array: &ArrayRef,
        _scratch: &mut EncodeScratch,
    ) -> Result<EncodedColumn, ProtocolError> {
        Ok(EncodedColumn {
            array: array.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arrow::array::{Array, Int32Array};
    use std::sync::Arc;

    #[test]
    fn plain_is_identity() {
        let array: ArrayRef = Arc::new(Int32Array::from(vec![Some(1), None, Some(3)]));
        let encoded = PlainCodec
            .encode(&array, &mut EncodeScratch::default())
            .unwrap();
        assert_eq!(encoded.array.len(), 3);
        assert_eq!(encoded.array.null_count(), 1);
        assert_eq!(encoded.array.data_type(), array.data_type());
    }
}
