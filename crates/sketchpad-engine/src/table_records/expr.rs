use super::*;

// Native calculation subtype belongs to the engine's record codec.
pub(super) trait NumericUnitWire {
    fn subtype(self) -> u16;
}
impl NumericUnitWire for NumericUnit {
    fn subtype(self) -> u16 {
        match self {
            Self::Length => 48,
            Self::Degrees => 49,
            Self::Area => 50,
            _ => 51,
        }
    }
}

// Native token counts are u16, independently observed above 256 (339 tokens).
// Bound expression work separately from the 256-addressable source operands.
pub(super) const MAX_CALCULATION_TOKENS: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CalculationSourceKind {
    Numeric,
    Function,
}

// Native calculator degree conversion, verified with tan(90).
// Sketchpad stores and evaluates this decimal literal, which intentionally
// differs from Rust's full-precision PI constant.
#[allow(clippy::approx_constant)]
pub(crate) const CALCULATOR_PI: f64 = 3.1415926535898;

pub(crate) const CALCULATION_FUNCTIONS: &[(&str, u16)] = &[
    ("sin", 0x2000),
    ("cos", 0x2001),
    ("tan", 0x2002),
    ("asin", 0x2003),
    ("acos", 0x2004),
    ("atan", 0x2005),
    ("abs", 0x2006),
    ("sqrt", 0x2007),
    ("ln", 0x2008),
    ("log", 0x2009),
    ("sgn", 0x200a),
    ("round", 0x200b),
    ("trunc", 0x200c),
];

pub(super) fn calculation_function_name(token: u16) -> Option<&'static str> {
    CALCULATION_FUNCTIONS
        .iter()
        .find_map(|(name, code)| (*code == token).then_some(*name))
}

#[derive(Clone, Debug)]
pub(super) enum ParameterExpr {
    Source(usize),
    FunctionSource(usize, Box<ParameterExpr>),
    Literal(f64, String),
    Binary(u16, Box<ParameterExpr>, Box<ParameterExpr>),
    Call(u16, Box<ParameterExpr>),
    Neg(Box<ParameterExpr>),
    Group(Box<ParameterExpr>),
}

impl ParameterExpr {
    pub(super) fn source_kinds(
        &self,
        kinds: &mut [Option<CalculationSourceKind>],
    ) -> Result<(), String> {
        use CalculationSourceKind::{Function, Numeric};
        match self {
            Self::Source(index) | Self::FunctionSource(index, _) => {
                let kind = if matches!(self, Self::Source(_)) {
                    Numeric
                } else {
                    Function
                };
                let slot = kinds
                    .get_mut(*index)
                    .ok_or("Invalid calculation source token")?;
                if slot.is_some_and(|previous| previous != kind) {
                    return Err("Calculation source is used as both numeric and function".into());
                }
                *slot = Some(kind);
                if let Self::FunctionSource(_, argument) = self {
                    argument.source_kinds(kinds)?;
                }
            }
            Self::Binary(_, left, right) => {
                left.source_kinds(kinds)?;
                right.source_kinds(kinds)?;
            }
            Self::Neg(argument) | Self::Group(argument) | Self::Call(_, argument) => {
                argument.source_kinds(kinds)?
            }
            Self::Literal(_, _) => {}
        }
        Ok(())
    }
    pub(super) fn eval(&self, source: f64) -> Option<f64> {
        let value = self.eval_raw(source)?;
        value.is_finite().then_some(value)
    }
    pub(super) fn eval_raw(&self, source: f64) -> Option<f64> {
        self.eval_raw_values(&[source])
    }
    fn eval_raw_values(&self, sources: &[f64]) -> Option<f64> {
        self.eval_raw_context(sources, &[], false, &|_, _, _| None)
    }
    pub(super) fn eval_raw_context(
        &self,
        sources: &[f64],
        units: &[NumericUnit],
        radians: bool,
        functions: &dyn Fn(usize, f64, NumericUnit) -> Option<f64>,
    ) -> Option<f64> {
        let value = match self {
            Self::Source(index) => *sources.get(*index)?,
            Self::FunctionSource(index, argument) => functions(
                *index,
                argument.eval_raw_context(sources, units, radians, functions)?,
                argument.units(units).ok()?,
            )?,
            Self::Neg(argument) => {
                -argument.eval_raw_context(sources, units, radians, functions)?
            }
            Self::Group(argument) => {
                argument.eval_raw_context(sources, units, radians, functions)?
            }
            Self::Literal(value, _) => *value,
            Self::Call(function, argument) => {
                let value = argument.eval_raw_context(sources, units, radians, functions)?;
                calculation_tape::call(*function, value, radians)?
            }
            Self::Binary(operator, left, right) => {
                let left = left.eval_raw_context(sources, units, radians, functions)?;
                let right = right.eval_raw_context(sources, units, radians, functions)?;
                calculation_tape::binary(*operator, left, right)?
            }
        };
        Some(value)
    }

    pub(super) fn unit(&self, source: NumericUnit) -> Result<NumericUnit, String> {
        self.units(&[source])
    }
    pub(super) fn units(&self, sources: &[NumericUnit]) -> Result<NumericUnit, String> {
        use NumericUnit::{Degrees, Length, Scalar};
        match self {
            Self::FunctionSource(index, argument) => {
                sources
                    .get(*index)
                    .ok_or("Missing calculation function source")?;
                argument.units(sources)?;
                Ok(Scalar)
            }
            Self::Source(index) => sources
                .get(*index)
                .copied()
                .ok_or_else(|| "Missing calculation source units".into()),
            Self::Neg(argument) | Self::Group(argument) => argument.units(sources),
            Self::Literal(_, text) => Ok(if text.ends_with('°') {
                Degrees
            } else if text.ends_with(" cm") || text.ends_with(" px") {
                Length
            } else {
                Scalar
            }),
            Self::Call(function, argument) => {
                let unit = argument.units(sources)?;
                match *function {
                    // Native trigonometric calls use the argument's magnitude,
                    // discarding its units; forward calls interpret it as degrees.
                    0x2000..=0x2002 => Ok(Scalar),
                    0x2003..=0x2005 => Ok(Degrees),
                    0x2006 => Ok(unit),
                    0x2007 => {
                        let (length, degrees) = unit.dimensions();
                        Ok(if length % 2 == 0 && degrees % 2 == 0 {
                            NumericUnit::from_dimensions(length / 2, degrees / 2)
                        } else {
                            Scalar
                        })
                    }
                    0x2008..=0x200a => Ok(Scalar),
                    0x200b..=0x200c => Ok(unit),
                    _ => Err("Function uses incompatible or unsupported units".into()),
                }
            }
            Self::Binary(op, a, b) => {
                let (left, right) = (a.units(sources)?, b.units(sources)?);
                match *op {
                    0x1000 | 0x1001 if left == right => Ok(left),
                    // Native adds unlike quantities by magnitude and drops
                    // their units, including scalar variables and compound units.
                    0x1000 => Ok(Scalar),
                    // The same magnitude rule applies to subtraction, including
                    // bare decimals. Matching quantities retain their units.
                    0x1001 => Ok(Scalar),
                    0x1002 | 0x1003 => {
                        let (al, ad) = left.dimensions();
                        let (bl, bd) = right.dimensions();
                        let dimensions = if *op == 0x1002 {
                            al.checked_add(bl).zip(ad.checked_add(bd))
                        } else {
                            al.checked_sub(bl).zip(ad.checked_sub(bd))
                        };
                        dimensions
                            .map(|(l, d)| NumericUnit::from_dimensions(l, d))
                            .ok_or_else(|| "Calculation unit exponent overflow".into())
                    }
                    0x1004 => {
                        // An exponent supplies its numeric magnitude, even if
                        // its source/literal carries physical or angle units.
                        if left == Scalar || right != Scalar {
                            return Ok(Scalar);
                        }
                        // Native retains dimensions only for a literal exponent.
                        // Source values, computations, and parenthesized literals
                        // discard units even when their numeric value is an integer.
                        let power = match &**b {
                            Self::Literal(value, _) => *value,
                            _ => return Ok(Scalar),
                        };
                        if !power.is_finite() {
                            return Err("Calculation unit exponent is undefined".into());
                        }
                        if power.fract() != 0. {
                            return Ok(Scalar);
                        }
                        if power < i32::MIN as f64 || power > i32::MAX as f64 {
                            return Err("Calculation unit exponent overflow".into());
                        }
                        let (length, degrees) = left.dimensions();
                        length
                            .checked_mul(power as i32)
                            .zip(degrees.checked_mul(power as i32))
                            .map(|(l, d)| NumericUnit::from_dimensions(l, d))
                            .ok_or_else(|| "Calculation unit exponent overflow".into())
                    }
                    _ => Err("Calculation uses incompatible or unsupported units".into()),
                }
            }
        }
    }

    pub(super) fn caption_layout(
        &self,
        base: NumericCaptionLayout,
        sources: &[NumericCaptionLayout],
    ) -> Result<NumericCaptionLayout, String> {
        match self {
            Self::Source(index) => sources
                .get(*index)
                .copied()
                .ok_or_else(|| "Missing numeric caption source layout".into()),
            Self::Literal(_, text) if !text.contains('/') && !text.contains('÷') => Ok(base),
            Self::Neg(argument) | Self::Group(argument) => argument.caption_layout(base, sources),
            Self::Binary(op, left, right) if matches!(*op, 0x1000..=0x1003) => {
                let left = left.caption_layout(base, sources)?;
                let right = right.caption_layout(base, sources)?;
                if *op == 0x1003 {
                    Ok(NumericCaptionLayout {
                        above: left
                            .height()?
                            .checked_add(1)
                            .ok_or("Numeric caption layout overflow")?,
                        below: right
                            .height()?
                            .checked_add(2)
                            .ok_or("Numeric caption layout overflow")?,
                    })
                } else {
                    Ok(NumericCaptionLayout {
                        above: left.above.max(right.above),
                        below: left.below.max(right.below),
                    })
                }
            }
            _ => Err("Numeric caption expression layout needs a native control".into()),
        }
    }

    pub(super) fn caption_is_flat(&self) -> bool {
        match self {
            Self::Source(_) | Self::Literal(_, _) => true,
            Self::Neg(argument) | Self::Group(argument) => argument.caption_is_flat(),
            Self::Binary(op, left, right) => {
                matches!(*op, 0x1000..=0x1002) && left.caption_is_flat() && right.caption_is_flat()
            }
            Self::Call(_, _) | Self::FunctionSource(_, _) => false,
        }
    }

    pub(super) fn display(&self, source_name: &str) -> String {
        self.display_names(&[source_name])
    }
    pub(super) fn display_names(&self, source_names: &[&str]) -> String {
        match self {
            Self::FunctionSource(index, argument) => format!(
                "{}({})",
                source_names.get(*index).copied().unwrap_or("?"),
                argument.display_names(source_names)
            ),
            Self::Source(index) => source_names.get(*index).copied().unwrap_or("?").into(),
            Self::Neg(argument) => format!("−{}", argument.display_names(source_names)),
            Self::Group(argument) => argument.display_names(source_names),
            Self::Literal(_, text) => text.clone(),
            Self::Call(function, argument) => format!(
                "{}({})",
                calculation_function_name(*function).unwrap(),
                argument.display_names(source_names)
            ),
            Self::Binary(operator, left, right) => format!(
                "({} {} {})",
                left.display_names(source_names),
                match operator {
                    0x1000 => "+",
                    0x1001 => "−",
                    0x1002 => "·",
                    0x1003 => "÷",
                    0x1004 => "^",
                    _ => "?",
                },
                right.display_names(source_names)
            ),
        }
    }
}

struct ParameterExprParser<'a> {
    words: &'a [u16],
    at: usize,
}

impl<'a> ParameterExprParser<'a> {
    fn expression(&mut self) -> Result<ParameterExpr, String> {
        self.binary(0)
    }
    fn binary(&mut self, min_precedence: u8) -> Result<ParameterExpr, String> {
        let mut left = self.atom()?;
        while let Some(&operator @ (0x1000..=0x1004)) = self.words.get(self.at) {
            let precedence = match operator {
                0x1000 | 0x1001 => 1,
                0x1002 | 0x1003 => 2,
                _ => 3,
            };
            if precedence < min_precedence {
                break;
            }
            self.at += 1;
            let next = if operator == 0x1004 {
                precedence
            } else {
                precedence + 1
            };
            let right = self.binary(next)?;
            left = ParameterExpr::Binary(operator, Box::new(left), Box::new(right));
        }
        Ok(left)
    }
    fn atom(&mut self) -> Result<ParameterExpr, String> {
        let word = *self
            .words
            .get(self.at)
            .ok_or("Missing calculation operand")?;
        if matches!(word, 0x1000 | 0x1001) {
            self.at += 1;
            let argument = self.binary(3)?;
            return Ok(if word == 0x1001 {
                ParameterExpr::Neg(Box::new(argument))
            } else {
                argument
            });
        }
        if calculation_function_name(word).is_some() || (0x7000..=0x70ff).contains(&word) {
            self.at += 1;
            // A function has an implicit opener. A following token 11 is a
            // normal grouped subexpression; its trailing operators still belong
            // to the argument until the function's one unmatched closing token.
            let argument = self.expression()?;
            if self.words.get(self.at) != Some(&12) {
                return Err("Unclosed function argument".into());
            }
            self.at += 1;
            // Our writer wraps an entire argument in one explicit group. Avoid
            // adding a redundant pair when displaying that established layout.
            let argument = match argument {
                ParameterExpr::Group(inner) => *inner,
                other => other,
            };
            return Ok(if word >= 0x7000 {
                ParameterExpr::FunctionSource((word - 0x7000) as usize, Box::new(argument))
            } else {
                ParameterExpr::Call(word, Box::new(argument))
            });
        }
        if word == 13 || word == 14 {
            self.at += 1;
            if word == 13 && self.words.get(self.at) == Some(&0x0100) {
                self.at += 1;
                // Native captions show pi radians as 180 degrees, while the
                // original pi/unit words remain untouched in the group.
                return Ok(ParameterExpr::Literal(180., "180°".into()));
            }
            return Ok(ParameterExpr::Literal(
                if word == 13 {
                    CALCULATOR_PI
                } else {
                    std::f64::consts::E
                },
                if word == 13 { "π" } else { "e" }.into(),
            ));
        }
        if word == 11 {
            self.at += 1;
            let result = self.expression()?;
            if self.words.get(self.at) != Some(&12) {
                return Err("Unclosed calculation parenthesis".into());
            }
            self.at += 1;
            return Ok(ParameterExpr::Group(Box::new(result)));
        }
        if (0x6000..=0x60ff).contains(&word) {
            self.at += 1;
            return Ok(ParameterExpr::Source((word - 0x6000) as usize));
        }
        if word <= 10 {
            let mut digits = 0;
            let mut text = String::new();
            let mut terminal_decimal = false;
            while let Some(&digit @ 0..=9) = self.words.get(self.at) {
                digits += 1;
                text.push(char::from(b'0' + digit as u8));
                self.at += 1;
            }
            if digits > 1 && word == 0 {
                return Err("Leading zero in calculation".into());
            }
            if self.words.get(self.at) == Some(&10) {
                self.at += 1;
                text.push('.');
                let fraction_start = self.at;
                while let Some(&digit @ 0..=9) = self.words.get(self.at) {
                    text.push(char::from(b'0' + digit as u8));
                    self.at += 1;
                }
                if self.at == fraction_start {
                    if digits == 0 {
                        return Err("Decimal point needs fractional digits".into());
                    }
                    // Actual source calculations retain a terminal separator
                    // in their words but native captions omit it (240. -> 240).
                    terminal_decimal = true;
                    text.pop();
                }
            }
            let mut value = text
                .parse::<f64>()
                .map_err(|_| "Invalid calculation literal")?;
            if self.words.get(self.at) == Some(&0x0100) {
                if terminal_decimal {
                    return Err("Unsupported radian calculation literal".into());
                }
                // These are the authentic decimal-radian literals observed in
                // the corpus. Independent native controls establish the full
                // degree value and these six-significant-digit captions; the
                // literal caption does not follow the result's precision.
                let caption = match text.as_str() {
                    "1" => "57.2958°",
                    "2" => "114.592°",
                    "3" => "171.887°",
                    _ => return Err("Unsupported radian calculation literal".into()),
                };
                value = value * 180. / CALCULATOR_PI;
                text = caption.into();
                self.at += 1;
            } else if self.words.get(self.at) == Some(&0x0101) {
                if terminal_decimal {
                    return Err("Trailing degree calculation literals are not yet supported".into());
                }
                self.at += 1;
                text.push('°');
            } else if self.words.get(self.at) == Some(&0x0201) {
                // Native centimeter literals retain their numeric magnitude;
                // the suffix supplies Length independently of the result type.
                self.at += 1;
                text.push_str(" cm");
            } else if self.words.get(self.at) == Some(&0x0200) {
                // Native length quantities use centimeters internally; the
                // pixel suffix converts the literal magnitude into that unit.
                self.at += 1;
                value /= 37.79527559055118;
                text.push_str(" px");
            }
            return Ok(ParameterExpr::Literal(value, text));
        }
        Err("Unsupported parameter calculation token".into())
    }
}

/// Check that an edit changes only a calculation's token stream and its lengths.
pub(crate) fn calculation_expression_only_edit(
    before: &[u8],
    after: &[u8],
) -> Result<bool, String> {
    let old = records(before, 0)?;
    let new = records(after, 0)?;
    if old.len() != new.len() {
        return Ok(false);
    }
    for (old, new) in old.iter().zip(&new) {
        if old.kind != new.kind {
            return Ok(false);
        }
        let a = &before[old.payload..old.end];
        let b = &after[new.payload..new.end];
        if old.kind == record_kind::CALCULATION_PAYLOAD {
            if a.len() < 92
                || b.len() < 92
                || [0..36, 40..44, 46..92]
                    .iter()
                    .any(|range| a[range.clone()] != b[range.clone()])
            {
                return Ok(false);
            }
        } else if a != b {
            return Ok(false);
        }
    }
    Ok(true)
}

pub(super) fn calculation_words(expression: &str, source_name: &str) -> Result<Vec<u16>, String> {
    let names = [(source_name, 0)];
    calculation_words_for_sources(
        expression,
        if source_name.is_empty() { &[] } else { &names },
    )
}
pub(super) fn calculation_words_for_sources(
    expression: &str,
    source_names: &[(&str, usize)],
) -> Result<Vec<u16>, String> {
    let mut words = Vec::new();
    let mut input = expression;
    let mut parentheses = Vec::new();
    while !input.is_empty() {
        let ch = input.chars().next().unwrap();
        if ch.is_whitespace() {
            input = &input[ch.len_utf8()..];
        } else if let Some((name, code)) = CALCULATION_FUNCTIONS.iter().find(|(name, _)| {
            input
                .strip_prefix(*name)
                .is_some_and(|rest| rest.trim_start().starts_with('('))
        }) {
            words.extend([*code, 11]);
            input = input[name.len()..].trim_start();
            input = &input[1..];
            parentheses.push(true);
        } else if ch == '(' {
            words.push(11);
            parentheses.push(false);
            input = &input[1..];
        } else if ch == ')' {
            words.push(12);
            if parentheses.pop().ok_or("Unexpected closing parenthesis")? {
                words.push(12);
            }
            input = &input[1..];
        } else if let Some((source_name, index)) = source_names.iter().find(|(name, _)| {
            input.strip_prefix(*name).is_some_and(|tail| {
                !tail
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            })
        }) {
            let rest = &input[source_name.len()..];
            if source_name.starts_with('f') && rest.trim_start().starts_with('(') {
                words.push(0x7000 + *index as u16);
                input = &rest.trim_start()[1..];
                parentheses.push(false);
            } else {
                words.push(0x6000 + *index as u16);
                input = rest;
            }
        } else if input.strip_prefix("rad").is_some_and(|rest| {
            !rest
                .chars()
                .next()
                .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        }) {
            words.push(0x0100);
            input = &input[3..];
        } else if input.strip_prefix("cm").is_some_and(|rest| {
            !rest
                .chars()
                .next()
                .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        }) {
            words.push(0x0201);
            input = &input[2..];
        } else if input.strip_prefix("px").is_some_and(|rest| {
            !rest
                .chars()
                .next()
                .is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        }) {
            words.push(0x0200);
            input = &input[2..];
        } else if ch == 'π' || input.starts_with("pi") {
            words.push(13);
            input = &input[if ch == 'π' { ch.len_utf8() } else { 2 }..];
        } else if ch == 'e' {
            words.push(14);
            input = &input[1..];
        } else if ch.is_ascii_digit() {
            words.push((ch as u8 - b'0') as u16);
            input = &input[1..];
        } else {
            words.push(match ch {
                '+' => 0x1000,
                '-' | '−' => 0x1001,
                '*' | '×' | '·' => 0x1002,
                '/' | '÷' => 0x1003,
                '^' => 0x1004,
                '(' => 11,
                ')' => 12,
                '.' => 10,
                '°' => 0x0101,
                _ => return Err("Unsupported calculation character".into()),
            });
            input = &input[ch.len_utf8()..];
        }
    }
    if !(1..=MAX_CALCULATION_TOKENS).contains(&words.len()) {
        return Err(format!(
            "Calculation must use 1–{MAX_CALCULATION_TOKENS} tokens"
        ));
    }
    Ok(words)
}

pub(super) fn calculation_tree(words: &[u16]) -> Result<ParameterExpr, String> {
    let mut parser = ParameterExprParser { words, at: 0 };
    let expression = parser.expression()?;
    if parser.at != words.len() {
        return Err("Unexpected calculation token".into());
    }
    Ok(expression)
}
