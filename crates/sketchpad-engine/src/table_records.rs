//! Bounded GSP4 support for numeric parameters and verified snapshot tables.
//! Unknown layouts and values are refused before writing.

use sketchpad_format::put_record;
use sketchpad_format::record_kind;
use std::sync::OnceLock;

mod calculation;
mod calculation_tape;
mod expr;
mod parameter;
mod table;
#[cfg(test)]
mod tests;

pub use calculation::{
    CalculationGroup, LengthPairCalculationGroup, MeasuredCalculationGroup,
    ParameterCalculationGroup, append_literal_sum,
};
pub(crate) use calculation_tape::CalculationTape;
pub use expr::CalculationSourceKind;
use expr::ParameterExpr;
pub(crate) use expr::{CALCULATION_FUNCTIONS, CALCULATOR_PI, calculation_expression_only_edit};
pub use parameter::{ParameterAnimationSettings, ParameterGroup, append_default_parameter};
pub use sketchpad_ir::NumericUnit;
pub(crate) use table::table_value_text;
pub use table::{TableGroup, append_default_parameter_table, named_table_value_text};

const TEMPLATE_DOCUMENT: &[u8] =
    include_bytes!("../../../assets/native_templates/table_parameter_tabulated.gsp");
const DEFAULT_PARAMETER: &[u8] =
    include_bytes!("../../../assets/native_templates/table_parameter_default.gsp");
const TWO_PARAMETERS: &[u8] =
    include_bytes!("../../../assets/native_templates/table_two_parameters_original.gsp");
const NAMED_PARAMETER: &[u8] =
    include_bytes!("../../../assets/native_templates/table_parameter_speed_original.gsp");
const TWO_COLUMN_TABLE: &[u8] =
    include_bytes!("../../../assets/native_templates/table_two_columns_original.gsp");
#[cfg(test)]
const TWO_ROW_PAIR_TABLE: &[u8] =
    include_bytes!("../../../tests/fixtures/table_two_columns_two_rows_original.gsp");
#[cfg(test)]
const THREE_ROW_PAIR_TABLE: &[u8] =
    include_bytes!("../../../tests/fixtures/table_pair_three_rows_distinct_original.gsp");
#[cfg(test)]
const FOUR_ROW_PAIR_TABLE: &[u8] =
    include_bytes!("../../../tests/fixtures/table_pair_four_rows_original.gsp");
const CALCULATION: &[u8] = include_bytes!("../../../tests/fixtures/table_calculate_2_plus_3.gsp");
const MEASURED_CALCULATION: &[u8] =
    include_bytes!("../../../assets/measurement_times_two_group.bin");
const MEASURED_CALCULATION_TWO_DIGIT: &[u8] =
    include_bytes!("../../../assets/measurement_times_twelve_group.bin");
const PARAMETER_CALCULATION_NATIVE: &[u8] =
    include_bytes!("../../../tests/fixtures/parameter_calculation_chain_native.gsp");

// Round the stored binary value directly. Multiplying by a floating decimal
// scale can turn a value below a half into an exact half (for example 3/40).
fn rounded_fixed_magnitude(value: f64, precision: usize) -> Option<u128> {
    if !value.is_finite() || precision > 18 {
        return None;
    }
    let bits = value.abs().to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1u64 << 52) - 1);
    let (mantissa, exponent) = if exponent == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1u64 << 52), exponent - 1023 - 52)
    };
    let numerator = u128::from(mantissa).checked_mul(5u128.pow(precision as u32))?;
    let shift = exponent + precision as i32;
    if shift >= 0 {
        return numerator.checked_mul(1u128.checked_shl(shift as u32)?);
    }
    let denominator_shift = (-shift) as u32;
    if denominator_shift > 128 {
        return Some(0);
    }
    if denominator_shift == 128 {
        return Some(u128::from(numerator >= (1u128 << 127)));
    }
    let quotient = numerator >> denominator_shift;
    let remainder = numerator & ((1u128 << denominator_shift) - 1);
    Some(quotient + u128::from(remainder >= (1u128 << (denominator_shift - 1))))
}

fn format_fixed_numeric_value(value: f64, precision: usize) -> String {
    if let Some(magnitude) = rounded_fixed_magnitude(value, precision) {
        let sign = if value.is_sign_negative() { "-" } else { "" };
        if precision == 0 {
            return format!("{sign}{magnitude}");
        }
        let factor = 10u128.pow(precision as u32);
        return format!(
            "{sign}{}.{:0precision$}",
            magnitude / factor,
            magnitude % factor
        );
    }
    format!("{value:.precision$}")
}

/// Native numeric captions round halfway values away from zero and use scientific
/// notation only when the unrounded magnitude is greater than one million.
pub fn format_numeric_value(value: f64, precision: usize) -> String {
    if !value.is_finite() || value.abs() <= 1e6 {
        return format_fixed_numeric_value(value, precision);
    }
    let mut exponent = value.abs().log10().floor() as i32;
    let mut mantissa = value / 10_f64.powi(exponent);
    let factor = 10_f64.powi(precision as i32);
    let carries = rounded_fixed_magnitude(mantissa, precision).map_or_else(
        || (mantissa.abs() * factor).round() / factor >= 10.,
        |rounded| rounded >= 10u128.pow(precision as u32) * 10,
    );
    if carries {
        exponent += 1;
        mantissa /= 10.;
    }
    let exponent = exponent
        .to_string()
        .chars()
        .map(|digit| match digit {
            '0' => '⁰',
            '1' => '¹',
            '2' => '²',
            '3' => '³',
            '4' => '⁴',
            '5' => '⁵',
            '6' => '⁶',
            '7' => '⁷',
            '8' => '⁸',
            '9' => '⁹',
            '-' => '⁻',
            _ => unreachable!(),
        })
        .collect::<String>();
    format!(
        "{} · 10{exponent}",
        format_fixed_numeric_value(mantissa, precision)
    )
}

fn calculation_precision(bytes: &[u8]) -> Result<usize, String> {
    let record = records(bytes, 0)?
        .into_iter()
        .find(|record| record.kind == record_kind::CALCULATION_PAYLOAD)
        .ok_or("Missing calculation precision")?;
    let field = bytes
        .get(record.payload + 28..record.payload + 30)
        .ok_or("Missing calculation precision")?;
    let precision = u16::from_le_bytes(field.try_into().unwrap());
    if precision > 5 {
        return Err("Calculation precision must be from 0 to 5".into());
    }
    Ok(usize::from(precision))
}

fn calculation_bytes_with_precision(bytes: &[u8], precision: u16) -> Result<Vec<u8>, String> {
    if precision > 5 {
        return Err("Calculation precision must be from 0 to 5".into());
    }
    let record = records(bytes, 0)?
        .into_iter()
        .find(|record| record.kind == record_kind::CALCULATION_PAYLOAD)
        .ok_or("Missing calculation precision")?;
    let mut updated = bytes.to_vec();
    let field = updated
        .get_mut(record.payload + 28..record.payload + 30)
        .ok_or("Missing calculation precision")?;
    field.copy_from_slice(&precision.to_le_bytes());
    Ok(updated)
}

#[derive(Clone, Copy)]
struct Record {
    kind: u32,
    start: usize,
    payload: usize,
    data_end: usize,
    end: usize,
}

fn records(bytes: &[u8], start: usize) -> Result<Vec<Record>, String> {
    sketchpad_format::records_from(bytes, start).map(|records| {
        records
            .into_iter()
            .map(|record| Record {
                kind: record.kind,
                start: record.start,
                data_end: record.data.end,
                end: record.end,
                payload: record.data.start,
            })
            .collect()
    })
}

fn object_group_slice(document: &[u8], ordinal: usize) -> &[u8] {
    let rs = records(document, 4).unwrap();
    let start = rs
        .iter()
        .filter(|r| r.kind == record_kind::GOBJ_HEADER)
        .nth(ordinal - 1)
        .unwrap()
        .start;
    let end = rs
        .iter()
        .filter(|r| r.kind == record_kind::GOBJ_END)
        .nth(ordinal - 1)
        .unwrap()
        .end;
    &document[start..end]
}

fn default_parameter_template() -> &'static [u8] {
    static SLICE: OnceLock<&'static [u8]> = OnceLock::new();
    SLICE.get_or_init(|| object_group_slice(DEFAULT_PARAMETER, 1))
}

fn second_parameter_template() -> &'static [u8] {
    static SLICE: OnceLock<&'static [u8]> = OnceLock::new();
    SLICE.get_or_init(|| object_group_slice(TWO_PARAMETERS, 2))
}

fn named_parameter_template() -> &'static [u8] {
    static SLICE: OnceLock<&'static [u8]> = OnceLock::new();
    SLICE.get_or_init(|| object_group_slice(NAMED_PARAMETER, 1))
}

fn named_parameter_label_prefix() -> &'static [u8] {
    static PREFIX: OnceLock<&'static [u8]> = OnceLock::new();
    PREFIX.get_or_init(|| {
        let named = named_parameter_template();
        let named_records = records(named, 0).unwrap();
        &named[named_records[2].payload..named_records[2].payload + 22]
    })
}

fn calculation_template() -> &'static [u8] {
    static SLICE: OnceLock<&'static [u8]> = OnceLock::new();
    SLICE.get_or_init(|| object_group_slice(CALCULATION, 2))
}

fn parameter_calculation_template() -> &'static [u8] {
    static SLICE: OnceLock<&'static [u8]> = OnceLock::new();
    SLICE.get_or_init(|| object_group_slice(PARAMETER_CALCULATION_NATIVE, 2))
}

fn two_column_table_template() -> &'static [u8] {
    static SLICE: OnceLock<&'static [u8]> = OnceLock::new();
    SLICE.get_or_init(|| object_group_slice(TWO_COLUMN_TABLE, 3))
}

fn default_parameter_expected_payload() -> &'static [u8] {
    static EXPECTED: OnceLock<&'static [u8]> = OnceLock::new();
    EXPECTED.get_or_init(|| {
        let template = default_parameter_template();
        let base = records(template, 0).unwrap();
        &template[base[1].payload..base[1].data_end]
    })
}

fn table_template() -> &'static [u8] {
    static SLICE: OnceLock<&'static [u8]> = OnceLock::new();
    SLICE.get_or_init(|| object_group_slice(TEMPLATE_DOCUMENT, 2))
}

#[cfg(test)]
fn object_group(document: &[u8], ordinal: usize) -> Vec<u8> {
    object_group_slice(document, ordinal).to_vec()
}

fn append_to_blank(blank: &[u8], group: &[u8]) -> Result<Vec<u8>, String> {
    if blank.get(..4) != Some(b"GSP4") {
        return Err("Expected GSP4".into());
    }
    let rs = records(blank, 4)?;
    let preamble = rs
        .iter()
        .find(|r| r.kind == record_kind::PAGE_START)
        .ok_or("Missing page preamble")?;
    if rs
        .iter()
        .filter(|r| r.kind == record_kind::PAGE_START)
        .count()
        != 1
        || rs.iter().any(|r| r.kind == record_kind::GOBJ_HEADER)
        || blank.get(preamble.payload + 24..preamble.payload + 28) != Some(&0_u32.to_le_bytes())
    {
        return Err("Expected blank one-page document".into());
    }
    let trailer = rs
        .iter()
        .find(|r| r.kind == record_kind::PAGE_END)
        .ok_or("Missing page trailer")?;
    let mut output = blank.to_vec();
    output[preamble.payload + 24..preamble.payload + 28].copy_from_slice(&1_u32.to_le_bytes());
    let mut insertion = group.to_vec();
    put_record(
        &mut insertion,
        record_kind::LAST_MOVED_OBJECT,
        &1_u32.to_le_bytes(),
    );
    output.splice(trailer.start..trailer.start, insertion);
    records(&output, 4)?;
    Ok(output)
}

/// Read a supported group's local numeric caption font index.
pub(crate) fn numeric_caption_font_index(bytes: &[u8]) -> Result<usize, String> {
    let rs = records(bytes, 0)?;
    let record = rs
        .iter()
        .find(|record| record.kind == record_kind::GOBJ_LABEL_STYLE)
        .ok_or("Missing numeric caption font")?;
    if record.end - record.payload != 2 {
        return Err("Unsupported numeric caption font record".into());
    }
    Ok(u16::from_le_bytes(bytes[record.payload..record.end].try_into().unwrap()) as usize)
}

/// Native places the following caption one pixel after a cached bbox bottom.
pub(crate) fn cached_numeric_caption_step(bbox: ((i16, i16), (i16, i16))) -> Result<i32, String> {
    let height = i32::from(bbox.1.1) - i32::from(bbox.0.1);
    if !(1..=2048).contains(&height) {
        return Err("Unsupported numeric caption bounds".into());
    }
    Ok(height + 1)
}

/// A mathematical caption's extents on either side of its equation axis.
/// Fractions compose these extents; counting division tokens loses alignment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NumericCaptionLayout {
    pub above: i32,
    pub below: i32,
}

impl NumericCaptionLayout {
    pub fn flat(height: i32) -> Result<Self, String> {
        if height <= 0 {
            return Err("Invalid numeric caption height".into());
        }
        Ok(Self {
            above: height / 2,
            below: height - height / 2,
        })
    }
    pub fn height(self) -> Result<i32, String> {
        self.above
            .checked_add(self.below)
            .ok_or_else(|| "Numeric caption layout overflow".into())
    }
}

/// Proven Native caption shapes use the same row metrics in ordinary captions
/// and expanded math sources. Unit decorations belong to the displayed value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NumericCaptionShape {
    Flat,
    SquareUnit,
}
impl NumericCaptionShape {
    pub(crate) fn layout(
        self,
        mut base: NumericCaptionLayout,
    ) -> Result<NumericCaptionLayout, String> {
        if self == Self::SquareUnit {
            base.above = base
                .above
                .checked_add(2)
                .ok_or("Numeric caption layout overflow")?;
        }
        Ok(base)
    }
    pub(crate) fn source_layout(
        self,
        base: NumericCaptionLayout,
    ) -> Result<NumericCaptionLayout, String> {
        Ok(base)
    }
}
