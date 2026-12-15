use super::calculation::*;
use super::expr::*;
use super::parameter::*;
use super::table::*;
use super::*;

#[test]
fn indexed_table_text_requires_valid_byte_lengths_and_matching_native_metadata() {
    let bytes = object_group(
        include_bytes!(
            "../../../../tests/fixtures/numeric_parameter_table_all_unnamed_native_created.gsp"
        ),
        15,
    );
    assert!(TableGroup::parse(&bytes).is_ok());
    let rs = records(&bytes, 0).unwrap();
    for (offset, value) in [
        (rs[1].payload, 2),
        (rs[2].payload + 16, 4),
        (rs[2].end - 1, b'!'),
    ] {
        let mut invalid = bytes.clone();
        invalid[offset] = value;
        assert!(TableGroup::parse(&invalid).is_err());
    }
    let mut layout = bytes[rs[2].payload..rs[2].end].to_vec();
    let at = layout.windows(4).position(|text| text == b"1.00").unwrap();
    layout[at..at + 4].copy_from_slice("é00".as_bytes());
    assert!(indexed_table_parts(&layout).is_none());
}

#[test]
fn native_binary_fraction_rounding_avoids_false_decimal_ties() {
    // Independent native scalar controls: 3/40, 1/8, and -1/8 at precision 2.
    assert_eq!(format_numeric_value(3. / 40., 2), "0.07");
    assert_eq!(format_numeric_value(1. / 8., 2), "0.13");
    assert_eq!(format_numeric_value(-1. / 8., 2), "-0.13");
    assert_eq!(format_numeric_value(-3. / 40., 2), "-0.07");
}

#[test]
fn parameter_calculation_chain_imports_and_evaluates() {
    let native =
        include_bytes!("../../../../tests/fixtures/parameter_calculation_chain_native.gsp");
    let expected = [2., 4., 5., 5., 2.5];
    for (ordinal, value) in (2..=6).zip(expected) {
        let group =
            super::ParameterCalculationGroup::parse(&super::object_group(native, ordinal)).unwrap();
        assert_eq!(group.source_id(), 1);
        assert_eq!(group.value(2.), Some(value));
        assert!(group.expression("t₁").contains("t₁"));
    }
}
#[test]
fn measured_two_digit_native_group_imports() {
    let native =
        include_bytes!("../../../../tests/fixtures/calculation_length_times_twelve_native.gsp");
    let group = super::object_group(native, 5);
    let parsed = super::MeasuredCalculationGroup::parse(&group).unwrap();
    assert_eq!(parsed.factor(), 12);
}

#[test]
fn multiple_source_calculations_indexes_units_bounds_and_remap() {
    let group = ParameterCalculationGroup::from_sources(
        &[2, 4, 6],
        "sqrt((v1+v2)*v3)",
        (10, 30),
        &[NumericUnit::Scalar; 3],
    )
    .unwrap();
    assert_eq!(group.sources(), vec![2, 4, 6]);
    assert_eq!(
        group.value_for_sources(&[2., 3., 5.], &[NumericUnit::Scalar; 3]),
        Some(5.)
    );
    assert_eq!(group.anchor(), (10, 30));
    assert_eq!(
        group.remap_sources(&[8, 10, 12]).unwrap().sources(),
        vec![8, 10, 12]
    );
    let length = ParameterCalculationGroup::from_sources(
        &[2, 4],
        "(a+b)/2",
        (10, 30),
        &[NumericUnit::Length; 2],
    )
    .unwrap();
    assert_eq!(length.unit(), NumericUnit::Length);
    assert_eq!(
        length.value_for_sources(&[2., 4.], &[NumericUnit::Length; 2]),
        Some(3.)
    );
    let angle = ParameterCalculationGroup::from_sources(
        &[2, 4],
        "v1/v2",
        (10, 30),
        &[NumericUnit::Degrees, NumericUnit::Scalar],
    )
    .unwrap();
    assert_eq!(angle.unit(), NumericUnit::Degrees);
    assert_eq!(
        angle.value_for_sources(&[90., 2.], &[NumericUnit::Degrees, NumericUnit::Scalar]),
        Some(45.)
    );
    let mixed = ParameterCalculationGroup::from_sources(
        &[2, 4],
        "v1+v2",
        (10, 30),
        &[NumericUnit::Degrees, NumericUnit::Scalar],
    )
    .unwrap();
    assert_eq!(mixed.unit(), NumericUnit::Scalar);
    assert_eq!(
        mixed.value_for_sources(&[90., 2.], &[NumericUnit::Degrees, NumericUnit::Scalar]),
        Some(92.)
    );
    assert!(
        ParameterCalculationGroup::from_sources(
            &[2, 4],
            "v3+1",
            (10, 30),
            &[NumericUnit::Scalar; 2]
        )
        .is_err()
    );
    let ids = (1..=51).collect::<Vec<_>>();
    let expr = (1..=51)
        .map(|i| format!("v{i}"))
        .collect::<Vec<_>>()
        .join("+");
    let largest =
        ParameterCalculationGroup::from_sources(&ids, &expr, (10, 30), &[NumericUnit::Scalar; 51])
            .unwrap();
    assert_eq!(
        largest.value_for_sources(&[1.; 51], &[NumericUnit::Scalar; 51]),
        Some(51.)
    );
    assert!(
        ParameterCalculationGroup::from_sources(
            &[1; 257],
            "v1",
            (10, 30),
            &[NumericUnit::Scalar; 257]
        )
        .is_err()
    );
    let mut invalid_index = largest.as_bytes().to_vec();
    let numeric = records(&invalid_index, 0).unwrap()[2];
    let last = numeric.end - 2;
    invalid_index[last..last + 2].copy_from_slice(&0x6033_u16.to_le_bytes());
    assert!(ParameterCalculationGroup::parse(&invalid_index).is_err());
    let boundary = ParameterCalculationGroup::from_sources(
        &[1; 256],
        "v256",
        (10, 30),
        &[NumericUnit::Scalar; 256],
    )
    .unwrap();
    assert_eq!(
        boundary.value_for_sources(&[2.; 256], &[NumericUnit::Scalar; 256]),
        Some(2.)
    );
    assert!(
        ParameterCalculationGroup::from_sources(
            &[1; 256],
            "v257",
            (10, 30),
            &[NumericUnit::Scalar; 256],
        )
        .is_err()
    );
    let mut broken = group.as_bytes().to_vec();
    broken[44..48].copy_from_slice(&2_u32.to_le_bytes());
    assert!(ParameterCalculationGroup::parse(&broken).is_err());
}

#[test]
fn source_free_expressions_functions_units_and_undefined_values() {
    for (expression, value, unit) in [
        (
            "pi+e",
            CALCULATOR_PI + std::f64::consts::E,
            NumericUnit::Scalar,
        ),
        ("1.25*4+.5", 5.5, NumericUnit::Scalar),
        ("100+3", 103., NumericUnit::Scalar),
        ("10000000000", 1e10, NumericUnit::Scalar),
        ("sqrt(2)^2", 2., NumericUnit::Scalar),
        ("sin(30°)", 0.5, NumericUnit::Scalar),
        ("asin(.5)", 30., NumericUnit::Degrees),
        ("-0.5+2", 1.5, NumericUnit::Scalar),
        ("-2^2", -4., NumericUnit::Scalar),
        ("(-2)^2", 4., NumericUnit::Scalar),
        ("2^-3", 0.125, NumericUnit::Scalar),
        ("round(-4.5)", -4., NumericUnit::Scalar),
        ("-30°", -30., NumericUnit::Degrees),
    ] {
        let mut group = CalculationGroup::from_expression(expression).unwrap();
        assert_eq!(group.unit(), unit);
        assert!((group.value() - value).abs() < 1e-12, "{expression}");
        group.set_anchor((150, 200)).unwrap();
        assert_eq!(group.anchor(), (150, 200));
        assert_eq!(CalculationGroup::parse(group.as_bytes()).unwrap(), group);
    }
    let mixed_literal = CalculationGroup::from_expression("30°+2").unwrap();
    assert_eq!(mixed_literal.unit(), NumericUnit::Scalar);
    assert_eq!(mixed_literal.value(), 32.);
    for expression in ["0/0", "sqrt(-1)", "asin(2)"] {
        let group = CalculationGroup::from_expression(expression).unwrap();
        assert!(group.evaluated_value().is_none());
        assert_eq!(group.value_text(), "undefined");
    }
    for (expression, text) in [("1/0", "∞"), ("-1/0", "−∞"), ("ln(0)", "−∞")] {
        let group = CalculationGroup::from_expression(expression).unwrap();
        assert!(group.evaluated_value().is_none());
        assert_eq!(group.value_text(), text);
    }
    for expression in [
        "v+2",
        "sin()",
        "(2+3",
        "2)3",
        "1".repeat(MAX_CALCULATION_TOKENS + 1).as_str(),
    ] {
        assert!(
            CalculationGroup::from_expression(expression).is_err(),
            "{expression}"
        );
    }
    assert_eq!(
        CalculationGroup::from_expression("2+3").unwrap().as_bytes(),
        CalculationGroup::literal_two_plus_three().as_bytes()
    );
    assert!(
        CalculationGroup::from_expression("asin(.5)")
            .unwrap()
            .value_text()
            .ends_with('°')
    );
}

#[test]
fn source_free_quantity_expressions_keep_dimensions_and_edit_history_data() {
    for (expression, value, unit) in [
        ("0.3 cm", 0.3, NumericUnit::Length),
        ("2 cm+3 cm", 5., NumericUnit::Length),
        ("2 cm*3 cm", 6., NumericUnit::Area),
        ("sqrt(3 cm*3 cm)", 3., NumericUnit::Length),
        ("3 cm/2 cm", 1.5, NumericUnit::Scalar),
        ("sin(pi rad/6)", 0.5, NumericUnit::Scalar),
        ("abs(-pi rad/6)", 30., NumericUnit::Degrees),
        ("1.+2.", 3., NumericUnit::Scalar),
    ] {
        let group = CalculationGroup::from_expression(expression).unwrap();
        assert_eq!(group.unit(), unit, "{expression}");
        assert!(
            (group.evaluated_value().unwrap() - value).abs() < 1e-12,
            "{expression}"
        );
        assert_eq!(CalculationGroup::parse(group.as_bytes()).unwrap(), group);
    }
    let mut length = CalculationGroup::from_expression("0.3 cm").unwrap();
    length.set_expression("sqrt(2 cm*2 cm)").unwrap();
    assert_eq!(length.unit(), NumericUnit::Length);
    assert_eq!(length.evaluated_value(), Some(2.));
    let retained = length.clone();
    assert!(length.set_expression("3").is_err());
    assert_eq!(length, retained);
    let mut malformed = retained.as_bytes().to_vec();
    malformed[16..18].copy_from_slice(&50_u16.to_le_bytes());
    assert!(CalculationGroup::parse(&malformed).is_err());
    let undefined = CalculationGroup::from_expression("sqrt(-1*(1 cm)^2)").unwrap();
    assert_eq!(undefined.unit(), NumericUnit::Length);
    assert_eq!(undefined.evaluated_value(), None);
}

#[test]
fn inverse_functions_constants_units_and_domains() {
    for (expression, expected, unit) in [
        ("asin(n)", 30., NumericUnit::Degrees),
        ("acos(n)", 60., NumericUnit::Degrees),
        ("atan(n)", 26.56505117707799, NumericUnit::Degrees),
        ("sin(asin(n))", 0.5, NumericUnit::Scalar),
        ("n+pi", 0.5 + CALCULATOR_PI, NumericUnit::Scalar),
        ("n+π", 0.5 + CALCULATOR_PI, NumericUnit::Scalar),
        ("n+e", 0.5 + std::f64::consts::E, NumericUnit::Scalar),
        ("acos(n)+10°", 70., NumericUnit::Degrees),
    ] {
        let group =
            ParameterCalculationGroup::from_expression(1, "n", expression, (10, 30)).unwrap();
        assert_eq!(group.unit(), unit);
        assert!(
            (group.value(0.5).unwrap() - expected).abs() < 1e-12,
            "{expression}"
        );
        assert_eq!(
            ParameterCalculationGroup::parse(group.as_bytes()).unwrap(),
            group
        );
    }
    for function in ["asin", "acos"] {
        let group =
            ParameterCalculationGroup::from_expression(1, "n", &format!("{function}(n)"), (10, 30))
                .unwrap();
        assert!(group.value(1.01).is_none());
        assert!(group.value(-1.01).is_none());
        assert!(group.value(1.).is_some());
        assert!(group.value(-1.).is_some());
        let quantity = ParameterCalculationGroup::from_expression_with_source_unit(
            1,
            "v",
            &format!("{function}(v)"),
            (10, 30),
            NumericUnit::Degrees,
        )
        .unwrap();
        assert_eq!(quantity.unit(), NumericUnit::Degrees);
        assert_eq!(
            quantity.value_with_source_unit(0.5, NumericUnit::Degrees),
            group.value(0.5)
        );
    }
    let prefix = ParameterCalculationGroup::from_expression(1, "p", "p+pi", (10, 30)).unwrap();
    assert_eq!(prefix.value(2.), Some(2. + CALCULATOR_PI));
    let e_parameter = ParameterCalculationGroup::from_expression(1, "e", "e+1", (10, 30)).unwrap();
    assert_eq!(e_parameter.value(2.), Some(3.));
    assert!(ParameterCalculationGroup::from_expression(1, "n", "pi+e", (10, 30)).is_err());
    let mixed = ParameterCalculationGroup::from_expression(1, "n", "asin(n)+n", (10, 30)).unwrap();
    assert_eq!(mixed.unit(), NumericUnit::Scalar);
    assert!((mixed.value(0.5).unwrap() - 30.5).abs() < 1e-12);
}

#[test]
fn calculator_functions_nested_units_and_domains() {
    for (expression, expected) in [
        ("sin(n)", 0.5),
        ("cos(n)", 3_f64.sqrt() / 2.),
        ("tan(n)", 1. / 3_f64.sqrt()),
        ("abs(n-33)", 3.),
        ("sqrt(n+6)", 6.),
        ("ln(n-29)", 0.),
        ("log(n+70)", 2.),
        ("sgn(n-33)", -1.),
        ("round(n/12)", 3.),
        ("trunc(n/12)", 2.),
        ("sqrt(abs(n-34))", 2.),
        ("sin (n)+cos(n+60)", 0.5),
    ] {
        let group =
            ParameterCalculationGroup::from_expression(1, "n", expression, (10, 30)).unwrap();
        assert!(
            (group.value(30.).unwrap() - expected).abs() < 1e-12,
            "{expression}"
        );
        assert_eq!(
            ParameterCalculationGroup::parse(group.as_bytes()).unwrap(),
            group
        );
    }
    for expression in [
        "sin(n",
        "sin n",
        "sqrt()",
        "sin(n))",
        "ln((n)",
        "unknown(n)",
    ] {
        assert!(
            ParameterCalculationGroup::from_expression(1, "n", expression, (10, 30)).is_err(),
            "{expression}"
        );
    }
    for expression in ["sqrt(n-31)", "ln(n-30)", "log(n-31)"] {
        let group =
            ParameterCalculationGroup::from_expression(1, "n", expression, (10, 30)).unwrap();
        assert!(group.value(30.).is_none(), "{expression}");
    }
    let tangent = ParameterCalculationGroup::from_expression(1, "n", "tan(n)", (10, 30)).unwrap();
    assert!((tangent.value(90.).unwrap() / -286411383293069.44 - 1.).abs() < 1e-12);
    let decimal = ParameterCalculationGroup::from_expression(1, "n", "n*0.15", (10, 30)).unwrap();
    assert_eq!(decimal.value(-30.), Some(-4.5));
    let angle = ParameterCalculationGroup::from_expression_with_source_unit(
        1,
        "v",
        "sin(v/2)",
        (10, 30),
        NumericUnit::Degrees,
    )
    .unwrap();
    assert_eq!(angle.unit(), NumericUnit::Scalar);
    assert!(
        (angle
            .value_with_source_unit(60., NumericUnit::Degrees)
            .unwrap()
            - 0.5)
            .abs()
            < 1e-12
    );
    let length = ParameterCalculationGroup::from_expression_with_source_unit(
        1,
        "v",
        "abs(v-v*2)",
        (10, 30),
        NumericUnit::Length,
    )
    .unwrap();
    assert_eq!(length.unit(), NumericUnit::Length);
    assert_eq!(
        length.value_with_source_unit(3., NumericUnit::Length),
        Some(3.)
    );
    let sine_length = ParameterCalculationGroup::from_expression_with_source_unit(
        1,
        "v",
        "sin(v)",
        (10, 30),
        NumericUnit::Length,
    )
    .unwrap();
    assert_eq!(sine_length.unit(), NumericUnit::Scalar);
    assert!(
        (sine_length
            .value_with_source_unit(30., NumericUnit::Length)
            .unwrap()
            - 0.5)
            .abs()
            < 1e-12
    );
    for (expression, expected) in [("round(n*0.15)", -4.), ("trunc(n*0.15)", -4.)] {
        let group =
            ParameterCalculationGroup::from_expression(1, "n", expression, (10, 30)).unwrap();
        assert_eq!(group.value(-30.), Some(expected));
    }
    let zero = ParameterCalculationGroup::from_expression(1, "n", "sgn(n)", (10, 30)).unwrap();
    assert_eq!(zero.value(-0.), Some(0.));
}

#[test]
fn quantity_functions_preserve_rounding_units_and_strip_log_and_sign_units() {
    use NumericUnit::{Area, Compound, Degrees, Length, Scalar};
    for unit in [
        Length,
        Area,
        Degrees,
        Compound {
            length: 4,
            degrees: 0,
        },
    ] {
        for (expression, expected_unit) in [
            ("ln(v)", Scalar),
            ("log(v)", Scalar),
            ("sgn(v)", Scalar),
            ("round(v)", unit),
            ("trunc(v)", unit),
        ] {
            let mut group = ParameterCalculationGroup::from_expression_with_source_unit(
                1,
                "v",
                expression,
                (10, 30),
                unit,
            )
            .unwrap();
            assert_eq!(group.unit(), expected_unit);
            for value in [4.5_f64, -4.5, 0.] {
                let expected = match expression {
                    "ln(v)" => (value > 0.).then(|| value.ln()),
                    "log(v)" => (value > 0.).then(|| value.log10()),
                    "sgn(v)" => Some(if value == 0. { 0. } else { value.signum() }),
                    "round(v)" => Some((value + 0.5).floor()),
                    _ => Some(value.trunc()),
                };
                assert_eq!(group.value_for_sources(&[value], &[unit]), expected);
            }
            group.set_precision(0).unwrap();
            group.set_anchor((50, 90)).unwrap();
            let remapped = group.remap_source(7).unwrap();
            assert_eq!(remapped.unit(), expected_unit);
            assert_eq!(
                ParameterCalculationGroup::parse(remapped.as_bytes())
                    .unwrap()
                    .with_source_units(&[unit])
                    .unwrap()
                    .unit(),
                expected_unit
            );
        }
    }
    for (expression, expected_unit, expected) in [
        ("round(sqrt(v))", Length, 3.),
        ("ln(round(v))", Scalar, 8_f64.ln()),
        ("round(ln(v))", Scalar, 2.),
    ] {
        let group = ParameterCalculationGroup::from_expression_with_source_unit(
            1,
            "v",
            expression,
            (10, 30),
            Area,
        )
        .unwrap();
        assert_eq!(group.unit(), expected_unit);
        assert_eq!(group.value_for_sources(&[7.9173], &[Area]), Some(expected));
    }
}

#[test]
fn dimensional_roots_powers_and_unit_algebra() {
    use NumericUnit::{Area, Compound, Degrees, Length, Scalar};
    for (unit, expression, value, expected_unit, expected_value, suffix) in [
        (Area, "sqrt(v)", 9., Length, 3., " cm"),
        (Length, "sqrt(v)", 9., Scalar, 3., ""),
        (Degrees, "sqrt(v)", 90., Scalar, 90_f64.sqrt(), ""),
        (Area, "v^0.5", 9., Scalar, 3., ""),
        (
            Area,
            "v^2",
            9.,
            Compound {
                length: 4,
                degrees: 0,
            },
            81.,
            " cm⁴",
        ),
        (
            Degrees,
            "v^2",
            90.,
            Compound {
                length: 0,
                degrees: 2,
            },
            8100.,
            "°²",
        ),
        (Area, "sqrt(v^2)", 9., Area, 9., " cm²"),
        (Area, "sqrt(sqrt(v^2))", 9., Length, 3., " cm"),
        (Length, "v^(1+2)", 2., Scalar, 8., ""),
        (Length, "v^-2", 2., Scalar, 0.25, ""),
        (Area, "v^(2)", 9., Scalar, 81., ""),
        (Length, "v^2.0", 3., Area, 9., " cm²"),
        (Length, "v^sqrt(4)", 3., Scalar, 9., ""),
        (Area, "v*v/v", 9., Area, 9., " cm²"),
    ] {
        let mut group = ParameterCalculationGroup::from_expression_with_source_unit(
            1,
            "v",
            expression,
            (10, 30),
            unit,
        )
        .unwrap();
        assert_eq!(group.unit(), expected_unit, "{expression}");
        assert_eq!(
            group.value_for_sources(&[value], &[unit]),
            Some(expected_value)
        );
        assert_eq!(group.unit().suffix(), suffix);
        group.set_precision(5).unwrap();
        group.set_anchor((50, 80)).unwrap();
        let remapped = group.remap_source(7).unwrap();
        assert_eq!(remapped.unit(), expected_unit);
        assert_eq!(
            ParameterCalculationGroup::parse(remapped.as_bytes())
                .unwrap()
                .with_source_units(&[unit])
                .unwrap()
                .unit(),
            expected_unit
        );
    }
    let negative = ParameterCalculationGroup::from_expression_with_source_unit(
        1,
        "v",
        "sqrt(v)",
        (10, 30),
        Area,
    )
    .unwrap();
    assert_eq!(negative.value_for_sources(&[-1.], &[Area]), None);
    let source_power =
        ParameterCalculationGroup::from_sources(&[1, 2], "v1^v2", (10, 30), &[Length, Scalar])
            .unwrap();
    assert_eq!(source_power.unit(), Scalar);
    assert_eq!(
        source_power.value_for_sources(&[3., 2.], &[Length, Scalar]),
        Some(9.)
    );
    let mut retained_header = negative.as_bytes().to_vec();
    retained_header[16..18].copy_from_slice(&49u16.to_le_bytes());
    let restored = ParameterCalculationGroup::parse(&retained_header)
        .unwrap()
        .with_source_units(&[Area])
        .unwrap();
    assert_eq!(restored.unit(), Length);
    assert_eq!(restored.value_for_sources(&[9.], &[Area]), Some(3.));
    assert_eq!(restored.as_bytes(), retained_header);
    let literal = CalculationGroup::from_expression("90°^2").unwrap();
    assert_eq!(literal.value_text(), "8100.00°²");
}

#[test]
fn original_table_roundtrips_and_anchor_moves() {
    let original = table_template();
    let mut table = TableGroup::parse(original).unwrap();
    assert_eq!(table.source_id(), 1);
    assert_eq!(table.anchor(), (10, 38));
    table.set_anchor((100, 116));
    TableGroup::parse(table.as_bytes()).unwrap();
    let dragged = include_bytes!("../../../../tests/fixtures/table_table_dragged.gsp");
    let rs = records(dragged, 4).unwrap();
    let start = rs
        .iter()
        .filter(|r| r.kind == record_kind::GOBJ_HEADER)
        .nth(1)
        .unwrap()
        .start;
    let end = rs
        .iter()
        .filter(|r| r.kind == record_kind::GOBJ_END)
        .nth(1)
        .unwrap()
        .end;
    assert_eq!(table.as_bytes(), &dragged[start..end]);
}

#[test]
fn generated_table_has_valid_refs_and_rejects_other_parameter_values() {
    let source = include_bytes!("../../../../tests/fixtures/table_parameter_default.gsp");
    let output = append_default_parameter_table(source, (100, 116)).unwrap();
    let rs = records(&output, 4).unwrap();
    let start = rs
        .iter()
        .filter(|r| r.kind == record_kind::GOBJ_HEADER)
        .nth(1)
        .unwrap()
        .start;
    let end = rs
        .iter()
        .filter(|r| r.kind == record_kind::GOBJ_END)
        .nth(1)
        .unwrap()
        .end;
    assert_eq!(
        TableGroup::parse(&output[start..end]).unwrap().anchor(),
        (100, 116)
    );
    assert!(
        append_default_parameter_table(
            include_bytes!("../../../../tests/fixtures/table_parameter_custom.gsp"),
            (10, 38)
        )
        .is_err()
    );
}

#[test]
fn second_snapshot_matches_original_saved_table() {
    let mut table = TableGroup::default_snapshot();
    table.set_anchor((100, 116));
    table.add_default_snapshot().unwrap();
    assert_eq!(table.rows(), 2);
    let original = include_bytes!("../../../../tests/fixtures/table_parameter_two_rows.gsp");
    let rs = records(original, 4).unwrap();
    let start = rs
        .iter()
        .filter(|r| r.kind == record_kind::GOBJ_HEADER)
        .nth(1)
        .unwrap()
        .start;
    let end = rs
        .iter()
        .filter(|r| r.kind == record_kind::GOBJ_END)
        .nth(1)
        .unwrap()
        .end;
    assert_eq!(table.as_bytes(), &original[start..end]);
    TableGroup::parse(table.as_bytes()).unwrap();
    table.remove_last_snapshot().unwrap();
    assert_eq!(table.rows(), 1);
}

#[test]
fn parameter_move_matches_original_and_blank_insertion_is_bounded() {
    let mut parameter = ParameterGroup::default_value();
    assert_eq!(parameter.name(), "t[1]");
    assert_eq!(parameter.value(), 1.0);
    ParameterGroup::parse(parameter.as_bytes()).unwrap();
    parameter.set_anchor((140, 95)).unwrap();
    let dragged = include_bytes!("../../../../tests/fixtures/table_parameter_dragged.gsp");
    assert_eq!(parameter.as_bytes(), object_group(dragged, 1));
    let blank = include_bytes!("../../../../tests/fixtures/text_object_blank.gsp");
    let output = append_default_parameter(blank, (140, 95)).unwrap();
    assert_eq!(object_group(&output, 1), parameter.as_bytes());
    assert!(append_default_parameter(&output, (10, 5)).is_err());
}

#[test]
fn animation_preserves_a_narrow_native_caption_box() {
    let mut parameter = ParameterGroup::default_value();
    parameter.set_value(486.).unwrap();
    let rs = records(&parameter.bytes, 0).unwrap();
    let right = rs
        .iter()
        .find(|record| record.kind == record_kind::NUMBER_BOX)
        .unwrap()
        .payload
        + 4;
    let edge = parameter.anchor().0 + 8;
    parameter.bytes[right..right + 2].copy_from_slice(&edge.to_le_bytes());
    let mut parameter = ParameterGroup::parse(parameter.as_bytes()).unwrap();
    let bbox = parameter.bbox();
    for value in [0., 486., -100., 0.] {
        parameter.set_animated_value(value).unwrap();
        assert_eq!(parameter.value(), value);
        assert_eq!(parameter.bbox(), bbox);
        ParameterGroup::parse(parameter.as_bytes()).unwrap();
    }
}

#[test]
fn animated_parameter_keeps_precise_native_value_and_domain() {
    let bytes = include_bytes!("../../../../tests/fixtures/parameter_animated_native_saved.gsp");
    let group = object_group(bytes, 1);
    let mut parameter = ParameterGroup::parse(&group).unwrap();
    assert!((parameter.value() - 1.957).abs() < 1e-12);
    assert_eq!(parameter.animation_domain(), (-100., 100.));
    assert_eq!(parameter.as_bytes(), group);
    parameter.set_value(2.5).unwrap();
    assert_eq!(parameter.value(), 2.5);
    ParameterGroup::parse(parameter.as_bytes()).unwrap();
    for (bytes, range) in [
        (
            include_bytes!(
                "../../../../tests/fixtures/action_animation_parameter_native_rate2.gsp"
            )
            .as_slice(),
            5.7..5.8,
        ),
        (
            include_bytes!(
                "../../../../tests/fixtures/action_animation_parameter_native_discrete.gsp"
            )
            .as_slice(),
            6.7..6.9,
        ),
    ] {
        let original = object_group(bytes, 1);
        let parsed = ParameterGroup::parse(&original).unwrap();
        assert!(range.contains(&parsed.value()));
        assert_eq!(parsed.as_bytes(), original);
    }
}

#[test]
fn named_parameter_decodes_and_matches_original_groups() {
    let custom = object_group(
        include_bytes!("../../../../tests/fixtures/table_parameter_custom.gsp"),
        1,
    );
    let parsed = ParameterGroup::parse(&custom).unwrap();
    assert_eq!(parsed.name(), "a");
    assert_eq!(parsed.value(), 2.5);
    assert_eq!(parsed.precision(), 2);
    assert_eq!(ParameterGroup::parse(&custom).unwrap().as_bytes(), custom);

    let speed = object_group(NAMED_PARAMETER, 1);
    let parsed = ParameterGroup::parse(&speed).unwrap();
    assert_eq!(parsed.name(), "speed");
    assert_eq!(parsed.value(), 2.5);
    assert_eq!(parsed.precision(), 1);
    assert_eq!(
        ParameterGroup::named("speed", 2.5).unwrap().as_bytes(),
        speed
    );
    assert_eq!(
        ParameterGroup::named("speed", 3.25).unwrap().as_bytes(),
        object_group(
            include_bytes!(
                "../../../../tests/fixtures/table_parameter_speed_precision2_original.gsp"
            ),
            1
        )
    );
    let original_test = object_group(
        include_bytes!("../../../../tests/fixtures/table_parameter_test_original.gsp"),
        1,
    );
    let original_test = ParameterGroup::parse(&original_test).unwrap();
    let generated_test = ParameterGroup::named("test", 2.5).unwrap();
    assert_eq!(generated_test.name(), "test");
    assert_eq!(generated_test.bbox(), original_test.bbox());
    assert_eq!(ParameterGroup::named("test", 3.25).unwrap().name(), "test");
    assert!(ParameterGroup::named("3bad", 1.).is_err());
}

#[test]
fn named_parameter_tables_match_original_saved_groups() {
    for (document, parameter_id, table_id) in [
        (
            include_bytes!("../../../../tests/fixtures/table_named_speed_snapshot_original.gsp")
                .as_slice(),
            1,
            2,
        ),
        (
            include_bytes!(
                "../../../../tests/fixtures/table_named_speed_precision2_snapshot_original.gsp"
            )
            .as_slice(),
            1,
            2,
        ),
        (
            include_bytes!("../../../../tests/fixtures/table_named_test_late_source_original.gsp")
                .as_slice(),
            5,
            7,
        ),
    ] {
        let parameter = ParameterGroup::parse(&object_group(document, parameter_id)).unwrap();
        let original = object_group(document, table_id);
        let table = TableGroup::parse(&original).unwrap();
        assert_eq!(table.source_id(), parameter_id as u32);
        assert_eq!(table.named_label_value().unwrap().0, parameter.name());
        assert_eq!(
            TableGroup::named_snapshot(parameter_id as u32, &parameter, table.anchor())
                .unwrap()
                .as_bytes(),
            original
        );
        assert!(table.clone().add_default_snapshot().is_err());
    }
    let original =
        include_bytes!("../../../../tests/fixtures/table_named_speed_two_rows_original.gsp");
    let parameter = ParameterGroup::parse(&object_group(original, 1)).unwrap();
    let two_rows = object_group(original, 2);
    let parsed = TableGroup::parse(&two_rows).unwrap();
    assert_eq!(parsed.named_label_values().unwrap().1, ["2.5", "2.5"]);
    let mut generated = TableGroup::named_snapshot(1, &parameter, parsed.anchor()).unwrap();
    generated.add_named_snapshot("2.5").unwrap();
    assert_eq!(generated.as_bytes(), two_rows);
    generated.remove_last_snapshot().unwrap();
    assert_eq!(generated.rows(), 1);
    assert!(generated.remove_last_snapshot().is_err());

    let live_add =
        include_bytes!("../../../../tests/fixtures/table_named_speed_live_add_original.gsp");
    let original_group = object_group(live_add, 2);
    let original_table = TableGroup::parse(&original_group).unwrap();
    assert_eq!(
        original_table.named_label_values().unwrap().1,
        ["3.25", "3.25"]
    );
    let old_parameter = ParameterGroup::named("speed", 2.5).unwrap();
    let mut generated =
        TableGroup::named_snapshot(1, &old_parameter, original_table.anchor()).unwrap();
    generated.add_named_snapshot("3.25").unwrap();
    assert_eq!(generated.as_bytes(), original_group);
}

#[test]
fn literal_calculation_template_is_bounded() {
    let calculation = CalculationGroup::literal_two_plus_three();
    CalculationGroup::parse(calculation.as_bytes()).unwrap();
    assert_eq!(calculation.expression(), "2 + 3");
    assert_eq!(calculation.value(), 5.0);
    let blank = include_bytes!("../../../../tests/fixtures/text_object_blank.gsp");
    let output = append_literal_sum(blank).unwrap();
    assert_eq!(object_group(&output, 1), calculation.as_bytes());
}

#[test]
fn bounded_arithmetic_imports_native_and_generates_groups() {
    for (document, input, expression, value) in [
        (
            include_bytes!("../../../../tests/fixtures/calculation_two_plus_three_native.gsp")
                .as_slice(),
            "2+3",
            "2 + 3",
            5.,
        ),
        (
            include_bytes!("../../../../tests/fixtures/calculation_seven_plus_four_native.gsp")
                .as_slice(),
            "7+4",
            "7 + 4",
            11.,
        ),
        (
            include_bytes!("../../../../tests/fixtures/calculation_seven_minus_four_native.gsp")
                .as_slice(),
            "7-4",
            "7 − 4",
            3.,
        ),
        (
            include_bytes!("../../../../tests/fixtures/calculation_seven_times_four_native.gsp")
                .as_slice(),
            "7*4",
            "7 · 4",
            28.,
        ),
        (
            include_bytes!("../../../../tests/fixtures/calculation_seven_divide_four_native.gsp")
                .as_slice(),
            "7/4",
            "7 ÷ 4",
            1.75,
        ),
        (
            include_bytes!(
                "../../../../tests/fixtures/calculation_twelve_plus_thirtyfour_native.gsp"
            )
            .as_slice(),
            "12+34",
            "12 + 34",
            46.,
        ),
        (
            include_bytes!(
                "../../../../tests/fixtures/calculation_twelve_minus_thirtyfour_native.gsp"
            )
            .as_slice(),
            "12-34",
            "12 − 34",
            -22.,
        ),
        (
            include_bytes!(
                "../../../../tests/fixtures/calculation_twelve_times_thirtyfour_native.gsp"
            )
            .as_slice(),
            "12*34",
            "12 · 34",
            408.,
        ),
        (
            include_bytes!(
                "../../../../tests/fixtures/calculation_twelve_divide_thirtyfour_native.gsp"
            )
            .as_slice(),
            "12/34",
            "12 ÷ 34",
            12. / 34.,
        ),
    ] {
        let original = object_group(document, 1);
        let imported = CalculationGroup::parse(&original).unwrap();
        assert_eq!(imported.as_bytes(), original);
        assert_eq!(imported.expression(), expression);
        assert_eq!(imported.value(), value);
        let generated = CalculationGroup::small_integer_expression(input).unwrap();
        assert_eq!(generated.expression(), expression);
        assert_eq!(generated.value(), value);
        CalculationGroup::parse(generated.as_bytes()).unwrap();
    }
    assert!(CalculationGroup::small_integer_expression("7/0").is_err());
    assert!(CalculationGroup::small_integer_expression("100+3").is_err());
}

#[test]
fn original_pair_tables_decode_through_four_rows() {
    for (source, expected) in [
        (TWO_COLUMN_TABLE, vec![[1., 1.]]),
        (TWO_ROW_PAIR_TABLE, vec![[1., 1.], [1., 1.]]),
        (THREE_ROW_PAIR_TABLE, vec![[1., 1.], [2., 1.], [2., 1.]]),
        (
            FOUR_ROW_PAIR_TABLE,
            vec![[1., 1.], [2., 1.], [2., 1.], [2., 1.]],
        ),
    ] {
        let group = object_group(source, 3);
        let table =
            TableGroup::parse_pair(&group).unwrap_or_else(|error| panic!("pair table: {error}"));
        assert_eq!(table.rows(), expected.len());
        assert_eq!(table.pair_values(), Some(expected));
        assert_eq!(table.as_bytes(), group);
    }
}

#[test]
fn generated_pair_rows_reopen_after_value_edits() {
    for rows in [1, 2, 3, 4, 5, 8, 16] {
        let mut table = TableGroup::pair_snapshot_rows(rows, (10, 71)).unwrap();
        for row in 0..rows {
            table.set_pair_row_value(row, (row % 10) as f64).unwrap();
        }
        let reopened = TableGroup::parse_pair(table.as_bytes()).unwrap();
        assert_eq!(reopened.rows(), rows);
        assert_eq!(reopened.pair_values(), table.pair_values());
    }
    let limit = TableGroup::pair_snapshot_rows(256, (10, 71)).unwrap();
    assert_eq!(
        TableGroup::parse_pair(limit.as_bytes()).unwrap().rows(),
        256
    );
    assert!(TableGroup::pair_snapshot_rows(257, (10, 71)).is_err());
}
#[test]
fn table_source_ids_can_shift_after_an_earlier_object_is_deleted() {
    let ids = [0, 0, 1, 2];
    let one = TableGroup::for_source_value(2, (10, 38), 3.25).unwrap();
    let shifted = one.remap_sources(&ids).unwrap();
    assert_eq!(shifted.source_id(), 1);
    assert_eq!(shifted.default_values(), Some(vec![3.25]));
    assert!(one.remap_sources(&[0, 0, 0]).is_err());

    let pair = TableGroup::pair_snapshot_rows_for_sources(2, (10, 71), [3, 2]).unwrap();
    let shifted = pair.remap_sources(&ids).unwrap();
    assert_eq!(shifted.pair_source_ids(), Some([2, 1]));
    assert_eq!(shifted.pair_values(), pair.pair_values());
}
