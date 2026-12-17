use super::{
    ScanCutItParams, ScanExtrudeItParams, ScanFilletItParams, ScanFindAllParams, ScanHoleItParams, ScanNestParams, ScanPatternItParams,
    ScanReconstructParams, ScanReconstructSelectionParams, ScanRestParams, ScanRevolveItParams, ScanShapeItParams, ScanShellItParams,
    ScanStackItParams, ScanToCadParams,
};
use crate::schema::input_schema_for;
use crate::schema::tests::assert_keys;

#[test]
fn schemas_and_the_key_check_agree() {
    assert_keys(input_schema_for::<ScanFindAllParams>(), &["body", "limit", "show", "tolerance"]);
    assert_keys(input_schema_for::<ScanReconstructParams>(), &["body", "selected", "tolerance"]);
    assert_keys(input_schema_for::<ScanReconstructSelectionParams>(), &["body", "into", "plug"]);
    assert_keys(input_schema_for::<ScanExtrudeItParams>(), &["body", "cut", "into", "pattern", "plug", "prism", "selected"]);
    assert_keys(input_schema_for::<ScanRevolveItParams>(), &["body", "into", "selected", "spokes", "wall"]);
    assert_keys(input_schema_for::<ScanCutItParams>(), &["body", "hole", "into", "selected"]);
    assert_keys(input_schema_for::<ScanShapeItParams>(), &["body", "into", "selected"]);
    assert_keys(input_schema_for::<ScanStackItParams>(), &["body", "direction", "features", "into", "selected"]);
    assert_keys(input_schema_for::<super::ScanCutBackItParams>(), &["body", "into"]);
    assert_keys(input_schema_for::<ScanRestParams>(), &["body", "into", "models", "rounds"]);
    assert_keys(input_schema_for::<ScanToCadParams>(), &["body", "clean", "rest", "scan", "second_try", "square", "tolerance", "want"]);
    assert_keys(input_schema_for::<ScanHoleItParams>(), &["body", "hole", "into", "selected", "thread"]);
    assert_keys(input_schema_for::<ScanNestParams>(), &["allowance", "body", "clearance", "deep", "margin", "prism", "selected", "turned"]);
    assert_keys(input_schema_for::<ScanPatternItParams>(), &["body", "feature", "hole", "into", "prism", "selected"]);
    assert_keys(input_schema_for::<ScanFilletItParams>(), &["body", "into", "selected"]);
    assert_keys(input_schema_for::<ScanShellItParams>(), &["body", "into", "selected"]);
}
