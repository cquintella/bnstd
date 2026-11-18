#[cfg(test)]
mod tests {
    use super::*;
    use bn_types::IntegerType;

    #[test]
    fn module_constants_match_the_runtime_codes() {
        let module = include_str!("../../../modules/bn/BNData.bn");
        for (name, value) in bn_core_data::codes::ALL {
            let line = format!("EXPORT CONST {name} AS INTEGER = {value}");
            assert!(module.contains(&line), "BNData.bn lacks `{line}`");
        }
    }

    #[test]
    fn copy_integer_adapter_rejects_out_of_range_value() {
        let mut provider = DataProvider::default();
        let frame = bn_core_data::DataFrameResource {
            columns: vec![bn_core_data::DataFrameColumn {
                name: "col".to_string(),
                values: vec![Value::Integer(3_000_000_000, IntegerType::Int64)],
            }],
        };
        provider.frames.insert(1, frame);
        let res = provider.frames.get(&1).unwrap();
        let adapter = |value: &Value| match value {
            Value::Integer(number, _) => {
                let ok_i32 = bn_core_data::copy_integer_element(*number)?;
                Ok(Value::Integer(i128::from(ok_i32), IntegerType::Int32))
            }
            _ => unreachable!(),
        };
        let err = bn_core_data::copy_dataframe_column(res, "col", 1, adapter).unwrap_err();
        assert_eq!(
            err,
            DataFailure::InvalidFormat("integer out of range".into())
        );
        assert_eq!(err.code(), bn_core_data::codes::INVALID_FORMAT);
    }
}
