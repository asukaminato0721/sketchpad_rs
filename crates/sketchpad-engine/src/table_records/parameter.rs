use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParameterGroup {
    pub(super) bytes: Vec<u8>,
    // Parsed semantic state. Presentation edits preserve it; value edits rebuild
    // it together with the native records. Evaluation never reparses the bytes.
    value: [u8; 8],
    unit: NumericUnit,
    // Legacy parameter labels can be GBK while their source bytes stay opaque.
    name: String,
    // Sampling a native parameter trace must use the exact floating-point
    // driver without rewriting its saved decimal spelling or presentation.
    evaluation_value: Option<[u8; 8]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParameterAnimationSettings {
    pub discrete: bool,
    pub rate_units: f64,
    pub rate_seconds: f64,
    pub domain: (f64, f64),
    pub keyboard_step: f64,
}

pub(super) fn decimal_words(value: f64) -> Result<Vec<u16>, String> {
    if !value.is_finite() {
        return Err("Parameter value must be finite".into());
    }
    let text = if value == 0. {
        "0".into()
    } else {
        value.to_string()
    };
    let words = text
        .chars()
        .map(|ch| match ch {
            '-' => Ok(4097),
            '.' => Ok(10),
            '0'..='9' => Ok(ch as u16 - '0' as u16),
            _ => Err("Unsupported parameter number spelling"),
        })
        .collect::<Result<Vec<_>, _>>()?;
    if words.len() > 32 {
        return Err("Parameter value exceeds 32 native numeric tokens".into());
    }
    Ok(words)
}

pub(super) fn value_from_words(words: &[u16]) -> Result<f64, String> {
    if words.is_empty() || words.len() > 32 {
        return Err("Unsupported parameter digits".into());
    }
    let (negative, digits) = if words[0] == 4097 {
        (true, &words[1..])
    } else {
        (false, words)
    };
    let decimal = digits.iter().position(|word| *word == 10);
    let (whole, fraction) = match decimal {
        Some(index) => (&digits[..index], &digits[index + 1..]),
        None => (digits, &[][..]),
    };
    if whole.is_empty() && fraction.is_empty()
        || fraction.len() > 30
        || whole.iter().chain(fraction).any(|digit| *digit > 9)
        || whole.len() > 1 && whole[0] == 0
    {
        return Err("Unsupported parameter digits".into());
    }
    let mut text = String::new();
    if negative {
        text.push('-');
    }
    for digit in whole {
        text.push(char::from(b'0' + *digit as u8));
    }
    if decimal.is_some() {
        text.push('.');
        for digit in fraction {
            text.push(char::from(b'0' + *digit as u8));
        }
    }
    text.parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| "Invalid parameter value".into())
}

struct ParameterLiteral {
    value: f64,
    suffix: Option<u16>,
    exponent: Option<i32>,
}

fn parameter_literal(words: &[u16], unit: NumericUnit) -> Result<ParameterLiteral, String> {
    let scientific = words
        .windows(4)
        .position(|part| part == [0x1002, 1, 0, 0x1004]);
    let (mantissa, exponent) = if let Some(at) = scientific {
        let tail = &words[at + 4..];
        let negative = tail.first() == Some(&0x1001);
        let digits = &tail[usize::from(negative)..];
        if digits.is_empty() || digits.iter().any(|digit| *digit > 9) {
            return Err("Invalid parameter exponent".into());
        }
        let exponent = digits
            .iter()
            .try_fold(0_i32, |value, digit| {
                value.checked_mul(10)?.checked_add(i32::from(*digit))
            })
            .ok_or("Parameter exponent is out of range")?;
        (
            &words[..at],
            Some(if negative { -exponent } else { exponent }),
        )
    } else {
        (words, None)
    };
    let (magnitude, suffix) = if unit == NumericUnit::Scalar {
        (mantissa, None)
    } else {
        let (&suffix, magnitude) = mantissa
            .split_last()
            .ok_or("Parameter is missing its value")?;
        if !matches!(
            (unit, suffix),
            (NumericUnit::Length, 0x0201) | (NumericUnit::Degrees, 0x0100..=0x0102)
        ) {
            return Err("Parameter value units disagree with its header".into());
        }
        (magnitude, Some(suffix))
    };
    let value = match magnitude {
        [13] => CALCULATOR_PI,
        [14] => std::f64::consts::E,
        [0x1001, 13] => -CALCULATOR_PI,
        [0x1001, 14] => -std::f64::consts::E,
        _ => value_from_words(magnitude)?,
    };
    let value = if let Some(exponent) = exponent {
        format!("{value}e{exponent}")
            .parse::<f64>()
            .map_err(|_| "Invalid scientific parameter value")?
    } else {
        value
    };
    if !value.is_finite() {
        return Err("Parameter value must be finite".into());
    }
    Ok(ParameterLiteral {
        value,
        suffix,
        exponent,
    })
}

fn shift_decimal_words(words: &[u16], places: i32) -> Result<Vec<u16>, String> {
    let negative = words.first() == Some(&4097);
    let words = &words[usize::from(negative)..];
    let decimal = words
        .iter()
        .position(|word| *word == 10)
        .unwrap_or(words.len());
    let mut digits = words
        .iter()
        .copied()
        .filter(|word| *word != 10)
        .collect::<Vec<_>>();
    let split = decimal as i64 + i64::from(places);
    if !(-31..=32).contains(&split) {
        return Err("Parameter mantissa exceeds 32 native numeric tokens".into());
    }
    let split = if split <= 0 {
        digits.splice(..0, std::iter::repeat_n(0, (1 - split) as usize));
        1
    } else {
        split as usize
    };
    digits.resize(digits.len().max(split), 0);
    let mut whole = digits[..split].to_vec();
    while whole.len() > 1 && whole[0] == 0 {
        whole.remove(0);
    }
    let mut fraction = digits[split..].to_vec();
    while fraction.last() == Some(&0) {
        fraction.pop();
    }
    let mut result = if negative { vec![4097] } else { Vec::new() };
    result.extend(whole);
    if !fraction.is_empty() {
        result.push(10);
        result.extend(fraction);
    }
    Ok(result)
}

impl ParameterGroup {
    pub fn default_value() -> Self {
        Self::parse(default_parameter_template()).unwrap()
    }

    pub fn second_default_value() -> Self {
        Self::parse(second_parameter_template()).unwrap()
    }

    pub fn named(name: &str, value: f64) -> Result<Self, String> {
        let valid = (1..=32).contains(&name.len())
            && name.as_bytes()[0].is_ascii_alphabetic()
            && name
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == b'_');
        if !valid {
            return Err("Name must contain 1–32 ASCII letters, digits, or underscores and begin with a letter".into());
        }
        let mut group = Self::parse(named_parameter_template())?;
        group.set_value(value)?;
        let rs = records(&group.bytes, 0)?;
        let mut label = named_parameter_label_prefix().to_vec();
        label.extend_from_slice(&(name.len() as u16).to_le_bytes());
        label.extend_from_slice(name.as_bytes());
        label.push(0);
        if name.len().is_multiple_of(2) {
            label.push(0);
        }
        let mut updated = group.bytes[..rs[2].start].to_vec();
        put_record(&mut updated, record_kind::GOBJ_LABEL, &label);
        updated.extend_from_slice(&group.bytes[rs[2].end..]);
        let changed = records(&updated, 0)?;
        let bbox = changed[4].payload;
        let left = i16::from_le_bytes(updated[bbox..bbox + 2].try_into().unwrap());
        let letter_width = name
            .bytes()
            .map(|ch| match ch.to_ascii_lowercase() {
                b't' | b'i' | b'l' => 4,
                b's' => 7,
                _ => 8,
            })
            .sum::<i16>();
        let whole_digits = value.abs().to_string().split('.').next().unwrap().len();
        let value_extra = 4 * (whole_digits.saturating_sub(1) as i16 + i16::from(value < 0.));
        let width =
            80 + letter_width + 10 * group.precision().saturating_sub(1) as i16 + value_extra;
        updated[bbox + 4..bbox + 6].copy_from_slice(&(left + width).to_le_bytes());
        Self::parse(&updated)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let rs = records(bytes, 0)?;
        let kinds = rs.iter().map(|r| r.kind).collect::<Vec<_>>();
        if !matches!(
            kinds.as_slice(),
            [
                record_kind::GOBJ_HEADER,
                record_kind::CALCULATION_PAYLOAD,
                record_kind::GOBJ_LABEL,
                record_kind::GOBJ_LABEL_STYLE,
                record_kind::NUMBER_BOX,
                record_kind::GOBJ_END
            ] | [
                record_kind::GOBJ_HEADER,
                record_kind::CALCULATION_PAYLOAD,
                record_kind::GOBJ_LABEL_STYLE,
                record_kind::NUMBER_BOX,
                record_kind::GOBJ_END
            ] | [
                record_kind::GOBJ_HEADER,
                record_kind::CALCULATION_PAYLOAD,
                record_kind::GOBJ_LABEL,
                record_kind::GOBJ_LABEL_STYLE,
                record_kind::NUMBER_BOX,
                record_kind::GOBJ_AUX_FLAG,
                record_kind::GOBJ_END
            ]
        ) || rs
            .iter()
            .any(|r| r.kind == record_kind::GOBJ_AUX_FLAG && r.end != r.payload)
        {
            return Err("Unsupported parameter record sequence".into());
        }
        let font = rs
            .iter()
            .find(|r| r.kind == record_kind::GOBJ_LABEL_STYLE)
            .unwrap();
        let bbox_record = rs
            .iter()
            .find(|r| r.kind == record_kind::NUMBER_BOX)
            .unwrap();
        let label_record = rs.iter().find(|r| r.kind == record_kind::GOBJ_LABEL);
        let payload_len = rs[1].data_end - rs[1].payload;
        if !(94..=156).contains(&payload_len) || !payload_len.is_multiple_of(2) {
            return Err("Unsupported parameter value length".into());
        }
        let word_count = (payload_len - 92) / 2;
        let payload = &bytes[rs[1].payload..rs[1].data_end];
        if u32::from_le_bytes(payload[36..40].try_into().unwrap()) as usize != payload_len - 32
            || u16::from_le_bytes(payload[44..46].try_into().unwrap()) as usize != word_count
        {
            return Err("Invalid parameter value header".into());
        }
        let words = (0..word_count)
            .map(|i| u16::from_le_bytes(payload[92 + i * 2..94 + i * 2].try_into().unwrap()))
            .collect::<Vec<_>>();
        let unit = match bytes.get(16..18) {
            Some([79, 0]) => NumericUnit::Scalar,
            Some([80, 0]) => NumericUnit::Length,
            Some([81, 0]) => NumericUnit::Degrees,
            _ => return Err("Unsupported parameter units".into()),
        };
        let literal = parameter_literal(&words, unit)?;
        let display_mode = u16::from_le_bytes(payload[26..28].try_into().unwrap());
        // Native mode zero displays the literal definition instead of its
        // stored name. Only an ordinary, labeled centimeter literal has been
        // established in this mode; do not infer other combinations.
        let display_mode_supported = matches!(display_mode, 1 | 3)
            || display_mode == 0
                && unit == NumericUnit::Length
                && literal.exponent.is_none()
                && label_record.is_some()
                && kinds.len() == 6;
        let precision = u16::from_le_bytes(payload[28..30].try_into().unwrap());
        let step = f64::from_le_bytes(payload[52..60].try_into().unwrap());
        let domain = (
            f64::from_le_bytes(payload[60..68].try_into().unwrap()),
            f64::from_le_bytes(payload[68..76].try_into().unwrap()),
        );
        if precision > 5
            || !step.is_finite()
            || step <= 0.
            || !domain.0.is_finite()
            || !domain.1.is_finite()
            || domain.0 > domain.1
        {
            return Err("Unsupported parameter precision or animation domain".into());
        }
        // The native numeric prefix identifies the value representation. Colors,
        // label flags, font indices and persisted caches do not identify its math.
        let expected = default_parameter_expected_payload();
        let immutable = [0..12, 16..22, 24..26, 32..36, 40..44, 46..48];
        let header = &bytes[rs[0].payload..rs[0].data_end];
        let legacy_scalar_header = header == [0, 0, 0, 0, 0, 0, 11, 0, 79, 0, 1, 0, 0, 0, 0, 0xe8];
        if immutable
            .iter()
            .any(|range| payload[range.clone()] != expected[range.clone()])
            || !display_mode_supported
            || !(header.len() == 28 || legacy_scalar_header)
            || u32::from_le_bytes(bytes[rs[0].payload..rs[0].payload + 4].try_into().unwrap())
                & 0xffff
                != 0
            || !matches!(
                u16::from_le_bytes(
                    bytes[rs[0].payload + 8..rs[0].payload + 10]
                        .try_into()
                        .unwrap()
                ),
                79..=81
            )
            || font.end - font.payload != 2
            || bbox_record.end - bbox_record.payload != 8
            || rs.last().unwrap().end != rs.last().unwrap().payload
        {
            return Err("Unsupported parameter variant".into());
        }
        let name = if let Some(record) = label_record {
            let label = crate::text_records::LabelAux::parse(&bytes[record.payload..record.end])?;
            let name = match label.name_utf8() {
                Ok(name) => name.to_owned(),
                Err(_) if legacy_scalar_header => encoding_rs::GBK
                    .decode_without_bom_handling_and_without_replacement(label.name_bytes())
                    .ok_or("Parameter name is neither UTF-8 nor GBK")?
                    .into_owned(),
                Err(_) => return Err("Parameter name is not UTF-8".into()),
            };
            if label.name_bytes().len() > 256 || name.chars().any(char::is_control) {
                return Err("Unsupported parameter name".into());
            }
            name
        } else {
            String::new()
        };
        let group = Self {
            bytes: bytes.to_vec(),
            value: (if literal.suffix == Some(0x0100) {
                literal.value / (CALCULATOR_PI / 180.)
            } else {
                literal.value
            })
            .to_le_bytes(),
            unit,
            name,
            evaluation_value: None,
        };
        let at = group.anchor();
        let bbox = group.bbox();
        let width = i32::from(bbox.1.0) - i32::from(bbox.0.0);
        let height = i32::from(bbox.1.1) - i32::from(bbox.0.1);
        if bbox.0 != at || !(1..=2048).contains(&width) || !(1..=2048).contains(&height) {
            return Err("Parameter anchor and box disagree".into());
        }
        Ok(group)
    }

    /// The explicitly stored name; an absent label returns an empty string.
    /// Native generated names require the containing page's naming counter.
    pub fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn with_generated_name(
        &self,
        number: u32,
        font: &crate::text_style_records::FontState,
    ) -> Result<Self, String> {
        if number == 0 || !self.name().is_empty() || self.display_mode() == 0 {
            return Err("Parameter cannot receive a generated name".into());
        }
        if font.family != "Tahoma"
            || font.size_code != 18
            || font.bold
            || font.italic
            || font.underline
            || self.literal().exponent.is_some()
        {
            return Err(
                "Generated parameter captions need a verified font and literal layout".into(),
            );
        }
        // Native controls establish the normal-18 caption metrics, including
        // two-digit subscripts. Restore short caches left by missing names.
        let mut width = 58 + 7 * (number.to_string().len() as i32 - 1);
        for ch in format_fixed_numeric_value(self.value(), self.precision()).chars() {
            width += match ch {
                '0'..='9' => 10,
                '.' => 6,
                '-' => 10,
                _ => return Err("Generated parameter caption needs verified glyph metrics".into()),
            };
        }
        width += match self.unit() {
            NumericUnit::Scalar => 0,
            NumericUnit::Degrees => 9,
            NumericUnit::Length => 42,
            _ => return Err("Unsupported generated parameter units".into()),
        };
        let name = format!("t[{number}]");
        let mut label = named_parameter_label_prefix().to_vec();
        label[..2].copy_from_slice(&((name.len() + 2) as u16).to_le_bytes());
        label.extend_from_slice(&(name.len() as u16).to_le_bytes());
        label.extend_from_slice(name.as_bytes());
        label.push(0);
        if name.len().is_multiple_of(2) {
            label.push(0);
        }
        let rs = records(&self.bytes, 0)?;
        let mut bytes = Vec::new();
        for record in rs
            .into_iter()
            .filter(|record| record.kind != record_kind::GOBJ_LABEL)
        {
            if record.kind == record_kind::GOBJ_LABEL_STYLE {
                put_record(&mut bytes, record_kind::GOBJ_LABEL, &label);
            }
            bytes.extend_from_slice(&self.bytes[record.start..record.end]);
        }
        let updated = records(&bytes, 0)?;
        let bbox = updated
            .iter()
            .find(|record| record.kind == record_kind::NUMBER_BOX)
            .ok_or("Missing parameter caption box")?
            .payload;
        let anchor = self.anchor();
        let right = i16::try_from(i32::from(anchor.0) + width)
            .map_err(|_| "Parameter caption box overflow")?;
        let bottom = anchor
            .1
            .checked_add(32)
            .ok_or("Parameter caption box overflow")?;
        bytes[bbox + 4..bbox + 6].copy_from_slice(&right.to_le_bytes());
        bytes[bbox + 6..bbox + 8].copy_from_slice(&bottom.to_le_bytes());
        let mut result = Self::parse(&bytes)?;
        result.evaluation_value = self.evaluation_value;
        Ok(result)
    }

    pub fn display_mode(&self) -> u16 {
        let rs = records(&self.bytes, 0).unwrap();
        u16::from_le_bytes(
            self.bytes[rs[1].payload + 26..rs[1].payload + 28]
                .try_into()
                .unwrap(),
        )
    }

    /// Whether Native draws the parameter as an inline edit box. The flag is
    /// presentation-only; it does not change the parameter's numeric value.
    pub fn includes_edit_box(&self) -> bool {
        let rs = records(&self.bytes, 0).unwrap();
        let at = rs[1].payload + 48;
        u32::from_le_bytes(self.bytes[at..at + 4].try_into().unwrap()) & 0x0002_0000 != 0
    }

    pub fn set_includes_edit_box(&mut self, includes: bool) -> Result<(), String> {
        if includes == self.includes_edit_box() {
            return Ok(());
        }
        let rs = records(&self.bytes, 0)?;
        let at = rs[1].payload + 48;
        let mut flags = u32::from_le_bytes(self.bytes[at..at + 4].try_into().unwrap());
        if includes {
            flags |= 0x0002_0000;
        } else {
            flags &= !0x0002_0000;
        }
        self.bytes[at..at + 4].copy_from_slice(&flags.to_le_bytes());
        Self::parse(&self.bytes)?;
        Ok(())
    }

    pub fn set_display_mode(&mut self, mode: u16) -> Result<(), String> {
        if !matches!(mode, 0 | 1 | 3) {
            return Err("Unsupported parameter display mode".into());
        }
        if mode == self.display_mode() {
            return Ok(());
        }
        let rs = records(&self.bytes, 0)?;
        let mut bytes = self.bytes.clone();
        bytes[rs[1].payload + 26..rs[1].payload + 28].copy_from_slice(&mode.to_le_bytes());
        Self::parse(&bytes)?;
        self.bytes = bytes;
        Ok(())
    }

    /// A canonical numeric definition before display rounding. Its use as a
    /// native mode-zero caption is established for centimeter literals.
    pub fn literal_definition(&self) -> String {
        format!("{}{}", self.value(), self.unit().suffix())
    }

    pub fn precision(&self) -> usize {
        let rs = records(&self.bytes, 0).unwrap();
        u16::from_le_bytes(
            self.bytes[rs[1].payload + 28..rs[1].payload + 30]
                .try_into()
                .unwrap(),
        ) as usize
    }
    pub fn set_precision(&mut self, precision: usize) -> Result<(), String> {
        if precision > 5 {
            return Err("Parameter precision must be between 0 and 5 decimal places".into());
        }
        let old_precision = self.precision();
        if precision == old_precision {
            return Ok(());
        }
        let rs = records(&self.bytes, 0)?;
        let payload = rs[1].payload;
        let precision_steps = [1_f64, 0.1, 0.01, 0.001, 0.0001, 0.00001];
        let step = f64::from_le_bytes(self.bytes[payload + 52..payload + 60].try_into().unwrap());
        let scale = self.native_unit_scale();
        let right = rs
            .iter()
            .find(|record| record.kind == record_kind::NUMBER_BOX)
            .unwrap()
            .payload
            + 4;
        let old_right = i16::from_le_bytes(self.bytes[right..right + 2].try_into().unwrap());
        let delta = 10 * (precision as i32 - old_precision as i32);
        let new_right = i16::try_from(i32::from(old_right) + delta)
            .map_err(|_| "Parameter box coordinate overflow")?;
        if step == precision_steps[old_precision] * scale {
            self.bytes[payload + 52..payload + 60]
                .copy_from_slice(&(precision_steps[precision] * scale).to_le_bytes());
        }
        self.bytes[payload + 28..payload + 30].copy_from_slice(&(precision as u16).to_le_bytes());
        self.bytes[right..right + 2].copy_from_slice(&new_right.to_le_bytes());
        Self::parse(&self.bytes)?;
        Ok(())
    }
    pub fn unit(&self) -> NumericUnit {
        self.unit
    }
    /// Native units per displayed unit, including button animation ranges and rates.
    pub fn native_unit_scale(&self) -> f64 {
        match self.unit() {
            NumericUnit::Length => 37.79527559055118,
            NumericUnit::Degrees => CALCULATOR_PI / 180.,
            _ => 1.,
        }
    }
    /// The native parameter-curve descriptor identifies its driver value type.
    /// Angle ranges are radians; scalar ranges are plain numbers. Length curves
    /// remain unsupported until their descriptor is established natively.
    pub(crate) fn locus_unit_tag(&self) -> Option<u32> {
        match self.unit() {
            NumericUnit::Scalar => Some(1),
            NumericUnit::Degrees => Some(0x0001_0000),
            _ => None,
        }
    }
    fn literal(&self) -> ParameterLiteral {
        let rs = records(&self.bytes, 0).unwrap();
        let words = self.bytes[rs[1].payload + 92..rs[1].end]
            .chunks_exact(2)
            .map(|word| u16::from_le_bytes(word.try_into().unwrap()))
            .collect::<Vec<_>>();
        parameter_literal(&words, self.unit()).unwrap()
    }
    pub fn value(&self) -> f64 {
        f64::from_le_bytes(self.evaluation_value.unwrap_or(self.value))
    }

    pub fn value_text(&self) -> String {
        format!(
            "{}{}",
            format_numeric_value(self.value(), self.precision()),
            self.unit().suffix()
        )
    }
    pub fn animation_domain(&self) -> (f64, f64) {
        self.animation_settings().domain
    }

    pub fn animation_settings(&self) -> ParameterAnimationSettings {
        let rs = records(&self.bytes, 0).unwrap();
        let payload = &self.bytes[rs[1].payload..rs[1].end];
        let scale = self.native_unit_scale();
        ParameterAnimationSettings {
            discrete: u32::from_le_bytes(payload[48..52].try_into().unwrap()) & 4 != 0,
            keyboard_step: f64::from_le_bytes(payload[52..60].try_into().unwrap()) / scale,
            domain: (
                f64::from_le_bytes(payload[60..68].try_into().unwrap()) / scale,
                f64::from_le_bytes(payload[68..76].try_into().unwrap()) / scale,
            ),
            rate_units: f64::from_le_bytes(payload[76..84].try_into().unwrap()) / scale,
            rate_seconds: f64::from_le_bytes(payload[84..92].try_into().unwrap()),
        }
    }

    pub fn set_animation_settings(
        &mut self,
        settings: ParameterAnimationSettings,
    ) -> Result<(), String> {
        let values = [
            settings.rate_units,
            settings.rate_seconds,
            settings.domain.0,
            settings.domain.1,
            settings.keyboard_step,
        ];
        if values.iter().any(|value| !value.is_finite())
            || settings.rate_units <= 0.
            || settings.rate_seconds <= 0.
            || settings.domain.0 >= settings.domain.1
            || settings.keyboard_step <= 0.
        {
            return Err("Parameter animation values must be finite and positive, with minimum below maximum".into());
        }
        let scale = self.native_unit_scale();
        let scaled = [
            settings.keyboard_step * scale,
            settings.domain.0 * scale,
            settings.domain.1 * scale,
            settings.rate_units * scale,
            settings.rate_seconds,
        ];
        if scaled.iter().any(|value| !value.is_finite()) {
            return Err("Parameter animation value is too large".into());
        }
        let rs = records(&self.bytes, 0)?;
        let at = rs[1].payload;
        let mut flags = u32::from_le_bytes(self.bytes[at + 48..at + 52].try_into().unwrap());
        if settings.discrete {
            flags |= 4;
        } else {
            flags &= !4;
        }
        self.bytes[at + 48..at + 52].copy_from_slice(&flags.to_le_bytes());
        for (offset, value) in [52, 60, 68, 76, 84].into_iter().zip(scaled) {
            self.bytes[at + offset..at + offset + 8].copy_from_slice(&value.to_le_bytes());
        }
        Self::parse(&self.bytes)?;
        Ok(())
    }

    pub fn set_value(&mut self, value: f64) -> Result<(), String> {
        self.set_value_impl(value, true)
    }
    pub(crate) fn set_animated_value(&mut self, value: f64) -> Result<(), String> {
        // Native hidden parameters can have a caption box only a few pixels wide.
        // Keep that cached box during animation instead of resizing it for each value.
        self.set_value_impl(value, false)
    }
    fn set_value_impl(&mut self, value: f64, resize_caption: bool) -> Result<(), String> {
        if self.evaluation_value.is_none() && value == self.value() {
            return Ok(());
        }
        let literal = self.literal();
        let mut words = decimal_words(value)?;
        let fractional_digits = words
            .iter()
            .position(|word| *word == 10)
            .map_or(0, |at| words.len() - at - 1);
        let precision = self.precision().max(fractional_digits.min(5));
        if literal.suffix == Some(0x0100) {
            // Public values are degrees; the native literal may use radians.
            words = decimal_words(value * self.native_unit_scale())?;
        }
        if let Some(exponent) = literal.exponent {
            // Shift decimal digits rather than dividing floats: 0.000025 must
            // retain the exact mantissa 2.5, not 2.4999999999999996.
            words = shift_decimal_words(&words, -exponent)?;
        }
        let old_value = self.value();
        let extra = |value: f64| {
            let text = value.abs().to_string();
            let digits = text.split('.').next().unwrap().len();
            (digits.saturating_sub(1)) as i32 + i32::from(value < 0.)
        };
        let width_delta = 4 * (extra(value) - extra(old_value))
            + 10 * (precision as i32 - self.precision() as i32);
        let rs = records(&self.bytes, 0)?;
        let mut payload = self.bytes[rs[1].payload..rs[1].end].to_vec();
        payload.truncate(92);
        payload[28..30].copy_from_slice(&(precision as u16).to_le_bytes());
        let precision_steps = [1_f64, 0.1, 0.01, 0.001, 0.0001, 0.00001];
        let step = f64::from_le_bytes(payload[52..60].try_into().unwrap());
        if step == precision_steps[self.precision()] * self.native_unit_scale() {
            payload[52..60].copy_from_slice(
                &(precision_steps[precision] * self.native_unit_scale()).to_le_bytes(),
            );
        }
        match self.unit() {
            NumericUnit::Length => words.push(0x0201),
            NumericUnit::Degrees => words.push(literal.suffix.unwrap()),
            _ => {}
        }
        if let Some(exponent) = literal.exponent {
            words.extend_from_slice(&[0x1002, 1, 0, 0x1004]);
            words.extend(decimal_words(f64::from(exponent))?);
        }
        for word in &words {
            payload.extend_from_slice(&word.to_le_bytes());
        }
        let inner_length = (payload.len() - 32) as u32;
        payload[36..40].copy_from_slice(&inner_length.to_le_bytes());
        payload[44..46].copy_from_slice(&(words.len() as u16).to_le_bytes());
        let mut updated = self.bytes[..rs[1].start].to_vec();
        put_record(&mut updated, record_kind::CALCULATION_PAYLOAD, &payload);
        updated.extend_from_slice(&self.bytes[rs[1].end..]);
        let changed = records(&updated, 0)?;
        let right = changed
            .iter()
            .find(|r| r.kind == record_kind::NUMBER_BOX)
            .unwrap()
            .payload
            + 4;
        let old_right = i16::from_le_bytes(updated[right..right + 2].try_into().unwrap());
        let new_right =
            i16::try_from(i32::from(old_right) + if resize_caption { width_delta } else { 0 })
                .map_err(|_| "Parameter box coordinate overflow")?;
        updated[right..right + 2].copy_from_slice(&new_right.to_le_bytes());
        *self = Self::parse(&updated)?;
        Ok(())
    }
    pub(crate) fn set_evaluation_value(&mut self, value: f64) -> bool {
        if !value.is_finite() {
            return false;
        }
        self.evaluation_value = Some(value.to_le_bytes());
        true
    }
    pub fn anchor(&self) -> (i16, i16) {
        let rs = records(&self.bytes, 0).unwrap();
        let at = rs[1].payload + 12;
        (
            i16::from_le_bytes(self.bytes[at..at + 2].try_into().unwrap()),
            i16::from_le_bytes(self.bytes[at + 2..at + 4].try_into().unwrap()),
        )
    }

    pub fn bbox(&self) -> ((i16, i16), (i16, i16)) {
        let rs = records(&self.bytes, 0).unwrap();
        let at = rs
            .iter()
            .find(|r| r.kind == record_kind::NUMBER_BOX)
            .unwrap()
            .payload;
        let word = |offset| {
            i16::from_le_bytes(self.bytes[at + offset..at + offset + 2].try_into().unwrap())
        };
        ((word(0), word(2)), (word(4), word(6)))
    }

    pub fn set_anchor(&mut self, anchor: (i16, i16)) -> Result<(), String> {
        let rs = records(&self.bytes, 0)?;
        let before = self.anchor();
        let delta = (
            i32::from(anchor.0) - i32::from(before.0),
            i32::from(anchor.1) - i32::from(before.1),
        );
        let bbox = rs
            .iter()
            .find(|r| r.kind == record_kind::NUMBER_BOX)
            .unwrap()
            .payload;
        let mut updates = Vec::new();
        for (index, difference) in [(0, delta.0), (2, delta.1), (4, delta.0), (6, delta.1)] {
            let old = i16::from_le_bytes(
                self.bytes[bbox + index..bbox + index + 2]
                    .try_into()
                    .unwrap(),
            );
            let new = i16::try_from(i32::from(old) + difference)
                .map_err(|_| "Parameter box coordinate overflow")?;
            updates.push((index, new));
        }
        let at = rs[1].payload + 12;
        self.bytes[at..at + 2].copy_from_slice(&anchor.0.to_le_bytes());
        self.bytes[at + 2..at + 4].copy_from_slice(&anchor.1.to_le_bytes());
        for (index, new) in updates {
            self.bytes[bbox + index..bbox + index + 2].copy_from_slice(&new.to_le_bytes());
        }
        Ok(())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

pub fn append_default_parameter(blank: &[u8], anchor: (i16, i16)) -> Result<Vec<u8>, String> {
    append_to_blank(
        blank,
        ParameterGroup::default_value()
            .with_anchor(anchor)?
            .as_bytes(),
    )
}

impl ParameterGroup {
    fn with_anchor(mut self, anchor: (i16, i16)) -> Result<Self, String> {
        self.set_anchor(anchor)?;
        Ok(self)
    }
}
