use super::expr::*;
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalculationGroup {
    bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeasuredCalculationGroup {
    bytes: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LengthPairCalculationGroup {
    bytes: Vec<u8>,
}

impl LengthPairCalculationGroup {
    pub fn set_precision(&mut self, precision: u16) -> Result<(), String> {
        let updated = calculation_bytes_with_precision(&self.bytes, precision)?;
        *self = Self::parse(&updated)?;
        Ok(())
    }
    pub fn precision(&self) -> usize {
        calculation_precision(&self.bytes).unwrap()
    }

    pub fn new(
        first: u32,
        second: u32,
        subtract: bool,
        anchor: (i16, i16),
    ) -> Result<Self, String> {
        Self::with_operator(first, second, u8::from(subtract), anchor)
    }
    pub fn with_operator(
        first: u32,
        second: u32,
        operator: u8,
        anchor: (i16, i16),
    ) -> Result<Self, String> {
        if operator > 3 {
            return Err("Use +, -, *, or /".into());
        }
        let mut bytes = include_bytes!("../../../../assets/length_sum_pair_group.bin").to_vec();
        bytes[48..52].copy_from_slice(&first.to_le_bytes());
        bytes[52..56].copy_from_slice(&second.to_le_bytes());
        bytes[76..78].copy_from_slice(&anchor.0.to_le_bytes());
        bytes[78..80].copy_from_slice(&anchor.1.to_le_bytes());
        bytes[158..160].copy_from_slice(&(0x1000u16 + u16::from(operator)).to_le_bytes());
        Self::parse(&bytes)
    }
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        calculation_precision(bytes)?;
        let template = include_bytes!("../../../../assets/length_sum_pair_group.bin");
        let rs = records(bytes, 0)?;
        if bytes.len() != template.len()
            || rs.iter().map(|r| r.kind).collect::<Vec<_>>()
                != [
                    record_kind::GOBJ_HEADER,
                    record_kind::GOBJ_PARENTS,
                    record_kind::CALCULATION_PAYLOAD,
                    record_kind::GOBJ_LABEL_STYLE,
                    record_kind::GOBJ_END,
                ]
            || rs.iter().map(|r| r.end - r.payload).collect::<Vec<_>>() != [28, 12, 98, 2, 0]
            || bytes[48..52] == [0; 4]
            || bytes[52..56] == [0; 4]
            || !matches!(
                u16::from_le_bytes(bytes[158..160].try_into().unwrap()),
                0x1000..=0x1003
            )
        {
            return Err("Unsupported two-length calculation".into());
        }
        for (i, (&a, &b)) in bytes.iter().zip(template).enumerate() {
            let mutable = i == 10
                || (26..28).contains(&i)
                || (48..56).contains(&i)
                || (76..156).contains(&i)
                || (158..160).contains(&i);
            if !mutable && a != b {
                return Err("Unsupported two-length calculation style".into());
            }
        }
        // Length and token counts must agree even when the native cache varies.
        if u32::from_le_bytes(bytes[100..104].try_into().unwrap()) != 66
            || u16::from_le_bytes(bytes[108..110].try_into().unwrap()) != 3
        {
            return Err("Invalid two-length expression size".into());
        }
        Ok(Self {
            bytes: bytes.to_vec(),
        })
    }
    pub fn subtracts(&self) -> bool {
        self.bytes[158] == 1
    }
    pub fn operator(&self) -> u8 {
        self.bytes[158]
    }
    pub fn operator_text(&self) -> &'static str {
        match self.operator() {
            0 => "+",
            1 => "−",
            2 => "·",
            _ => "÷",
        }
    }
    pub fn length_power(&self) -> u8 {
        match self.operator() {
            0 | 1 => 1,
            2 => 2,
            _ => 0,
        }
    }
    pub fn value(&self, a: f64, b: f64) -> Option<f64> {
        let value = match self.operator() {
            0 => a + b,
            1 => a - b,
            2 => a * b,
            3 if b != 0. => a / b,
            _ => return None,
        };
        value.is_finite().then_some(value)
    }
    pub fn sources(&self) -> [u32; 2] {
        [
            u32::from_le_bytes(self.bytes[48..52].try_into().unwrap()),
            u32::from_le_bytes(self.bytes[52..56].try_into().unwrap()),
        ]
    }
    pub fn remap_sources(&self, first: u32, second: u32) -> Result<Self, String> {
        let mut bytes = self.bytes.clone();
        bytes[48..52].copy_from_slice(&first.to_le_bytes());
        bytes[52..56].copy_from_slice(&second.to_le_bytes());
        Self::parse(&bytes)
    }
    pub fn anchor(&self) -> (i16, i16) {
        (
            i16::from_le_bytes(self.bytes[76..78].try_into().unwrap()),
            i16::from_le_bytes(self.bytes[78..80].try_into().unwrap()),
        )
    }
    pub fn set_anchor(&mut self, anchor: (i16, i16)) -> Result<(), String> {
        self.bytes[76..78].copy_from_slice(&anchor.0.to_le_bytes());
        self.bytes[78..80].copy_from_slice(&anchor.1.to_le_bytes());
        Self::parse(&self.bytes)?;
        Ok(())
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

#[derive(Clone, Debug)]
pub struct ParameterCalculationGroup {
    bytes: Vec<u8>,
    program: std::sync::Arc<ParameterProgram>,
    // Native subtype 51 covers generic quantities, including higher unit powers.
    inferred_unit: Option<NumericUnit>,
}

// Presentation changes do not change the parsed program. Formula edits and
// source remapping go through parse() and construct a new immutable program.
#[derive(Debug)]
struct ParameterProgram {
    expression: ParameterExpr,
    sources: Vec<u32>,
    source_kinds: Vec<CalculationSourceKind>,
    tape: std::sync::OnceLock<Option<std::sync::Arc<CalculationTape>>>,
    // Cache one unit signature only; other signatures still use exact inference.
    units: std::sync::OnceLock<(Vec<NumericUnit>, Option<NumericUnit>)>,
}
impl PartialEq for ParameterCalculationGroup {
    fn eq(&self, other: &Self) -> bool {
        self.bytes == other.bytes && self.inferred_unit == other.inferred_unit
    }
}
impl Eq for ParameterCalculationGroup {}

impl ParameterCalculationGroup {
    pub(crate) fn with_label(&self, label: &crate::text_records::LabelAux) -> Result<Self, String> {
        let entries = records(&self.bytes, 0)?;
        if entries.iter().any(|record| {
            record.kind == record_kind::GOBJ_LABEL
                && &self.bytes[record.payload
                    ..record.payload
                        + u32::from_le_bytes(
                            self.bytes[record.start..record.start + 4]
                                .try_into()
                                .unwrap(),
                        ) as usize]
                    == label.payload()
        }) {
            return Ok(self.clone());
        }
        let has_label = entries
            .iter()
            .any(|record| record.kind == record_kind::GOBJ_LABEL);
        let mut bytes = Vec::new();
        for record in entries {
            if record.kind == record_kind::GOBJ_LABEL
                || (!has_label && record.kind == record_kind::GOBJ_LABEL_STYLE)
            {
                put_record(&mut bytes, record_kind::GOBJ_LABEL, label.payload());
                if record.kind == record_kind::GOBJ_LABEL {
                    continue;
                }
            }
            bytes.extend_from_slice(&self.bytes[record.start..record.end]);
        }
        let mut parsed = Self::parse(&bytes)?;
        parsed.inferred_unit = self.inferred_unit;
        Ok(parsed)
    }

    pub fn set_precision(&mut self, precision: u16) -> Result<(), String> {
        let updated = calculation_bytes_with_precision(&self.bytes, precision)?;
        let mut parsed = Self::parse(&updated)?;
        parsed.inferred_unit = self.inferred_unit;
        *self = parsed;
        Ok(())
    }

    pub fn from_expression(
        source: u32,
        source_name: &str,
        expression: &str,
        anchor: (i16, i16),
    ) -> Result<Self, String> {
        Self::from_expression_with_source_unit(
            source,
            source_name,
            expression,
            anchor,
            NumericUnit::Scalar,
        )
    }
    pub fn from_expression_with_source_unit(
        source: u32,
        source_name: &str,
        expression: &str,
        anchor: (i16, i16),
        source_unit: NumericUnit,
    ) -> Result<Self, String> {
        if source == 0 || source_name.is_empty() {
            return Err("Select a parameter".into());
        }
        let words = calculation_words(expression, source_name)?;
        let base = parameter_calculation_template();
        let rs = records(base, 0)?;
        let mut payload = base[rs[2].payload..rs[2].end].to_vec();
        payload.truncate(92);
        payload[36..40].copy_from_slice(&(60 + 2 * words.len() as u32).to_le_bytes());
        payload[44..46].copy_from_slice(&(words.len() as u16).to_le_bytes());
        for word in words {
            payload.extend_from_slice(&word.to_le_bytes());
        }
        let mut bytes = base[..rs[2].start].to_vec();
        put_record(&mut bytes, record_kind::CALCULATION_PAYLOAD, &payload);
        bytes.extend_from_slice(&base[rs[2].end..]);
        bytes[48..52].copy_from_slice(&source.to_le_bytes());
        bytes[72..74].copy_from_slice(&anchor.0.to_le_bytes());
        bytes[74..76].copy_from_slice(&anchor.1.to_le_bytes());
        let group = Self::parse(&bytes)?;
        let unit = group.expression_unit(source_unit)?;
        bytes[16..18].copy_from_slice(&unit.subtype().to_le_bytes());
        let mut parsed = Self::parse(&bytes)?;
        if unit.subtype() == 51 && unit != NumericUnit::Scalar {
            parsed.inferred_unit = Some(unit);
        }
        Ok(parsed)
    }
    pub fn from_sources(
        sources: &[u32],
        expression: &str,
        anchor: (i16, i16),
        units: &[NumericUnit],
    ) -> Result<Self, String> {
        if !(1..=256).contains(&sources.len())
            || sources.contains(&0)
            || sources.len() != units.len()
        {
            return Err("Select 2–256 numeric sources".into());
        }
        let names = (1..=sources.len())
            .map(|n| format!("v{n}"))
            .collect::<Vec<_>>();
        let mut aliases = names
            .iter()
            .enumerate()
            .map(|(i, name)| (name.as_str(), i))
            .collect::<Vec<_>>();
        aliases.extend([("a", 0), ("b", 1)]);
        let function_names = (1..=sources.len())
            .map(|n| format!("f{n}"))
            .collect::<Vec<_>>();
        aliases.extend(
            function_names
                .iter()
                .enumerate()
                .map(|(i, name)| (name.as_str(), i)),
        );
        let words = calculation_words_for_sources(expression, &aliases)?;
        let tree = calculation_tree(&words)?;
        if sources.len() == 1 {
            let mut kinds = vec![None];
            tree.source_kinds(&mut kinds)?;
            if kinds != [Some(CalculationSourceKind::Function)] {
                return Err("Select 2–256 numeric sources or one function".into());
            }
        }
        let unit = tree.units(units)?;
        let base = parameter_calculation_template();
        let rs = records(base, 0)?;
        let mut bytes = base[..rs[1].start].to_vec();
        let mut refs = (sources.len() as u32).to_le_bytes().to_vec();
        for id in sources {
            refs.extend_from_slice(&id.to_le_bytes());
        }
        put_record(&mut bytes, record_kind::GOBJ_PARENTS, &refs);
        let mut payload = base[rs[2].payload..rs[2].end].to_vec();
        payload.truncate(92);
        payload[12..14].copy_from_slice(&anchor.0.to_le_bytes());
        payload[14..16].copy_from_slice(&anchor.1.to_le_bytes());
        payload[36..40].copy_from_slice(&(60 + 2 * words.len() as u32).to_le_bytes());
        payload[44..46].copy_from_slice(&(words.len() as u16).to_le_bytes());
        for word in words {
            payload.extend_from_slice(&word.to_le_bytes());
        }
        put_record(&mut bytes, record_kind::CALCULATION_PAYLOAD, &payload);
        bytes.extend_from_slice(&base[rs[2].end..]);
        bytes[16..18].copy_from_slice(&unit.subtype().to_le_bytes());
        let mut parsed = Self::parse(&bytes)?;
        if unit.subtype() == 51 && unit != NumericUnit::Scalar {
            parsed.inferred_unit = Some(unit);
        }
        Ok(parsed)
    }
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        calculation_precision(bytes)?;
        let rs = records(bytes, 0)?;
        let reference = rs.get(1).ok_or("Missing calculation references")?;
        let payload = &bytes[reference.payload..reference.end];
        if reference.kind != record_kind::GOBJ_PARENTS || payload.len() < 8 {
            return Err("Missing calculation references".into());
        }
        let count = u32::from_le_bytes(payload[..4].try_into().unwrap()) as usize;
        if !(1..=256).contains(&count)
            || payload.len() != 4 + 4 * count
            || payload[4..].chunks_exact(4).any(|id| id == [0; 4])
        {
            return Err("Invalid calculation reference count".into());
        }
        let mut normalized = bytes[..reference.start].to_vec();
        let mut refs = 1_u32.to_le_bytes().to_vec();
        refs.extend_from_slice(&payload[4..8]);
        put_record(&mut normalized, record_kind::GOBJ_PARENTS, &refs);
        normalized.extend_from_slice(&bytes[reference.end..]);
        Self::validate_single_layout(&normalized)?;
        let expression = Self::parse_expression(bytes, count)?;
        let sources = payload[4..]
            .chunks_exact(4)
            .map(|id| u32::from_le_bytes(id.try_into().unwrap()))
            .collect();
        let mut kinds = vec![None; count];
        expression.source_kinds(&mut kinds)?;
        let source_kinds = kinds
            .into_iter()
            .map(|kind| kind.unwrap_or(CalculationSourceKind::Numeric))
            .collect();
        Ok(Self {
            bytes: bytes.to_vec(),
            program: std::sync::Arc::new(ParameterProgram {
                expression,
                sources,
                source_kinds,
                tape: Default::default(),
                units: Default::default(),
            }),
            inferred_unit: None,
        })
    }
    fn validate_single_layout(bytes: &[u8]) -> Result<(), String> {
        let rs = records(bytes, 0)?;
        let kinds = rs.iter().map(|r| r.kind).collect::<Vec<_>>();
        let font_index = match kinds.as_slice() {
            [
                record_kind::GOBJ_HEADER,
                record_kind::GOBJ_PARENTS,
                record_kind::CALCULATION_PAYLOAD,
                record_kind::GOBJ_LABEL_STYLE,
                record_kind::GOBJ_END,
            ] => 3,
            [
                record_kind::GOBJ_HEADER,
                record_kind::GOBJ_PARENTS,
                record_kind::CALCULATION_PAYLOAD,
                record_kind::GOBJ_LABEL_STYLE,
                record_kind::GOBJ_AUX_FLAG,
                record_kind::GOBJ_END,
            ] if rs[4].payload == rs[4].end => 3,
            [
                record_kind::GOBJ_HEADER,
                record_kind::GOBJ_PARENTS,
                record_kind::CALCULATION_PAYLOAD,
                record_kind::GOBJ_LABEL,
                record_kind::GOBJ_LABEL_STYLE,
                record_kind::GOBJ_END,
            ] => {
                crate::text_records::LabelAux::parse(&bytes[rs[3].payload..rs[3].end])?;
                4
            }
            [
                record_kind::GOBJ_HEADER,
                record_kind::GOBJ_PARENTS,
                record_kind::CALCULATION_PAYLOAD,
                record_kind::GOBJ_LABEL,
                record_kind::GOBJ_LABEL_STYLE,
                record_kind::GOBJ_AUX_FLAG,
                record_kind::GOBJ_END,
            ] if rs[5].payload == rs[5].end => {
                crate::text_records::LabelAux::parse(&bytes[rs[3].payload..rs[3].end])?;
                4
            }
            _ => return Err("Unsupported parameter calculation records".into()),
        };
        let payload = &bytes[rs[2].payload..rs[2].end];
        let token_count = payload.len().saturating_sub(92) / 2;
        if !matches!(rs[0].end - rs[0].payload, 16 | 28)
            || rs[1].end - rs[1].payload != 8
            || !(1..=MAX_CALCULATION_TOKENS).contains(&token_count)
            || payload.len() != 92 + 2 * token_count
            || rs[font_index].end - rs[font_index].payload != 2
            || rs.last().unwrap().end != rs.last().unwrap().payload
            || u32::from_le_bytes(bytes[8..12].try_into().unwrap()) & 0xffff != 48
            || !matches!(
                u16::from_le_bytes(bytes[16..18].try_into().unwrap()),
                48..=51
            )
            || u32::from_le_bytes(payload[36..40].try_into().unwrap()) as usize
                != payload.len() - 32
            || u16::from_le_bytes(payload[44..46].try_into().unwrap()) as usize != token_count
        {
            return Err("Unsupported parameter calculation header".into());
        }
        let template = parameter_calculation_template();
        let template_records = records(template, 0)?;
        let expected = &template[template_records[2].payload..template_records[2].end];
        for range in [0..12, 16..22, 24..26, 32..36, 40..44, 46..48] {
            if payload[range.clone()] != expected[range] {
                return Err("Unsupported calculation numeric representation".into());
            }
        }
        if !matches!(
            u16::from_le_bytes(payload[26..28].try_into().unwrap()),
            0 | 1 | 3
        ) {
            return Err("Unsupported calculation display mode".into());
        }
        Ok(())
    }
    pub(super) fn expression_tree(&self) -> &ParameterExpr {
        &self.program.expression
    }
    fn parse_expression(bytes: &[u8], count: usize) -> Result<ParameterExpr, String> {
        let rs = records(bytes, 0)?;
        let words = bytes[rs[2].payload + 92..rs[2].end]
            .chunks_exact(2)
            .map(|word| u16::from_le_bytes(word.try_into().unwrap()))
            .collect::<Vec<_>>();
        if !words
            .iter()
            .any(|w| (0x6000..=0x60ff).contains(w) || (0x7000..=0x70ff).contains(w))
            || words.iter().any(|w| {
                ((0x6000..=0x60ff).contains(w) || (0x7000..=0x70ff).contains(w))
                    && (*w & 0xff) as usize >= count
            })
        {
            return Err("Invalid calculation source token".into());
        }
        let tree = calculation_tree(&words)?;
        tree.source_kinds(&mut vec![None; count])?;
        Ok(tree)
    }
    fn evaluated_unit(&self, units: &[NumericUnit]) -> Option<NumericUnit> {
        let (signature, unit) = self
            .program
            .units
            .get_or_init(|| (units.to_vec(), self.expression_tree().units(units).ok()));
        if signature == units {
            *unit
        } else {
            self.expression_tree().units(units).ok()
        }
    }
    fn calculation_tape(&self) -> Option<&std::sync::Arc<CalculationTape>> {
        self.program
            .tape
            .get_or_init(|| {
                CalculationTape::compile(self.expression_tree()).map(std::sync::Arc::new)
            })
            .as_ref()
    }
    pub(crate) fn batch_program(
        &self,
        units: &[NumericUnit],
    ) -> Option<std::sync::Arc<CalculationTape>> {
        if units.len() != self.program.sources.len() || self.evaluated_unit(units)? != self.unit() {
            return None;
        }
        self.calculation_tape().cloned()
    }
    pub fn source_kinds(&self) -> Result<Vec<CalculationSourceKind>, String> {
        Ok(self.program.source_kinds.clone())
    }
    pub fn value(&self, source: f64) -> Option<f64> {
        self.expression_tree().eval(source)
    }
    pub fn value_with_source_unit(&self, source: f64, unit: NumericUnit) -> Option<f64> {
        let expression = self.expression_tree();
        expression.unit(unit).ok()?;
        expression.eval(source)
    }
    pub fn expression(&self, source_name: &str) -> String {
        self.expression_tree().display(source_name)
    }
    pub fn sources(&self) -> Vec<u32> {
        self.program.sources.clone()
    }
    pub fn source_id(&self) -> u32 {
        self.sources()[0]
    }
    pub fn value_for_sources(&self, values: &[f64], units: &[NumericUnit]) -> Option<f64> {
        self.display_value_for_sources(values, units)
            .filter(|value| value.is_finite())
    }
    /// Function indexes share the native reference list with numeric indexes.
    /// Their value slots are placeholders; the callback evaluates each call at
    /// its argument's current magnitude. Undefined calls suppress the result.
    pub fn value_for_sources_with_functions(
        &self,
        values: &[f64],
        units: &[NumericUnit],
        functions: &dyn Fn(usize, f64, NumericUnit) -> Option<f64>,
    ) -> Option<f64> {
        self.display_value_with_functions_angle_mode(values, units, false, functions)
            .filter(|value| value.is_finite())
    }
    pub(crate) fn value_for_sources_with_functions_angle_mode(
        &self,
        values: &[f64],
        units: &[NumericUnit],
        radians: bool,
        functions: &dyn Fn(usize, f64, NumericUnit) -> Option<f64>,
    ) -> Option<f64> {
        self.display_value_with_functions_angle_mode(values, units, radians, functions)
            .filter(|value| value.is_finite())
    }
    pub(crate) fn display_value_with_functions(
        &self,
        values: &[f64],
        units: &[NumericUnit],
        functions: &dyn Fn(usize, f64, NumericUnit) -> Option<f64>,
    ) -> Option<f64> {
        self.display_value_with_functions_angle_mode(values, units, false, functions)
    }
    pub(crate) fn display_value_with_functions_angle_mode(
        &self,
        values: &[f64],
        units: &[NumericUnit],
        radians: bool,
        functions: &dyn Fn(usize, f64, NumericUnit) -> Option<f64>,
    ) -> Option<f64> {
        if values.len() != self.program.sources.len()
            || units.len() != values.len()
            || values.iter().any(|value| !value.is_finite())
        {
            return None;
        }
        if self.evaluated_unit(units)? != self.unit() {
            return None;
        }
        if let Some(code) = self.calculation_tape() {
            code.evaluate_values(values, radians)
        } else {
            self.expression_tree()
                .eval_raw_context(values, units, radians, functions)
        }
    }
    /// Caption evaluation retains an infinite result from finite inputs.
    /// Geometry and downstream numeric sources still use `value_for_sources`.
    pub(crate) fn display_value_for_sources(
        &self,
        values: &[f64],
        units: &[NumericUnit],
    ) -> Option<f64> {
        self.display_value_with_functions(values, units, &|_, _, _| None)
    }
    pub fn expression_for_sources(&self, names: &[&str]) -> String {
        self.expression_tree().display_names(names)
    }
    /// Change only the expression tokens. Keep the saved references and presentation.
    pub fn set_expression(
        &mut self,
        expression: &str,
        units: &[NumericUnit],
    ) -> Result<(), String> {
        let names = (1..=self.sources().len())
            .flat_map(|n| [format!("v{n}"), format!("f{n}")])
            .collect::<Vec<_>>();
        let mut aliases = names
            .iter()
            .enumerate()
            .map(|(i, name)| (name.as_str(), i / 2))
            .collect::<Vec<_>>();
        aliases.extend([("v", 0), ("a", 0)]);
        if self.sources().len() > 1 {
            aliases.push(("b", 1));
        }
        let words = calculation_words_for_sources(expression, &aliases)?;
        if units.len() != self.sources().len()
            || calculation_tree(&words)?.units(units)? != self.unit()
        {
            return Err("Expression must retain the calculation's numeric unit".into());
        }
        let rs = records(&self.bytes, 0)?;
        let record = &rs[2];
        let mut payload = self.bytes[record.payload..record.payload + 92].to_vec();
        payload[36..40].copy_from_slice(&(60 + 2 * words.len() as u32).to_le_bytes());
        payload[44..46].copy_from_slice(&(words.len() as u16).to_le_bytes());
        for word in words {
            payload.extend_from_slice(&word.to_le_bytes());
        }
        let mut bytes = self.bytes[..record.start].to_vec();
        put_record(&mut bytes, record_kind::CALCULATION_PAYLOAD, &payload);
        bytes.extend_from_slice(&self.bytes[record.end..]);
        let parsed = Self::parse(&bytes)?.with_source_units(units)?;
        if parsed.source_kinds()? != self.source_kinds()? {
            return Err("Expression must retain numeric and function source types".into());
        }
        *self = parsed;
        Ok(())
    }
    pub fn units_for_sources(&self, units: &[NumericUnit]) -> Result<NumericUnit, String> {
        self.expression_tree().units(units)
    }
    pub fn remap_sources(&self, ids: &[u32]) -> Result<Self, String> {
        if ids.len() != self.sources().len() || ids.contains(&0) {
            return Err("Invalid calculation sources".into());
        }
        let mut bytes = self.bytes.clone();
        let rs = records(&bytes, 0)?;
        for (index, id) in ids.iter().enumerate() {
            let at = rs[1].payload + 4 + 4 * index;
            bytes[at..at + 4].copy_from_slice(&id.to_le_bytes());
        }
        let mut parsed = Self::parse(&bytes)?;
        parsed.inferred_unit = self.inferred_unit;
        Ok(parsed)
    }
    /// Bind an abstract native tool calculation to concrete numeric sources.
    /// Native writes the result category after applying the expression's units.
    pub fn specialize_tool_sources(
        &self,
        ids: &[u32],
        units: &[NumericUnit],
    ) -> Result<Self, String> {
        if units.len() != ids.len() {
            return Err("Invalid calculation source units".into());
        }
        let remapped = self.remap_sources(ids)?;
        let unit = remapped.units_for_sources(units)?;
        let mut bytes = remapped.bytes;
        bytes[16..18].copy_from_slice(&unit.subtype().to_le_bytes());
        let mut group = Self::parse(&bytes)?;
        if unit.subtype() == 51 && unit != NumericUnit::Scalar {
            group.inferred_unit = Some(unit);
        }
        Ok(group)
    }

    pub fn with_source_units(mut self, units: &[NumericUnit]) -> Result<Self, String> {
        let inferred = self.units_for_sources(units)?;
        // The saved header can retain a previous formula's quantity category.
        // Live operands and expression tokens determine the current units.
        self.inferred_unit = None;
        self.inferred_unit = (inferred != self.unit()).then_some(inferred);
        Ok(self)
    }

    pub fn with_visibility(&self, visible: bool) -> Result<Self, String> {
        let mut bytes = self.bytes.clone();
        bytes[10] = (bytes[10] & !1) | u8::from(!visible);
        let mut parsed = Self::parse(&bytes)?;
        parsed.inferred_unit = self.inferred_unit;
        Ok(parsed)
    }
    pub fn with_presentation(&self, visible: bool, suppressed: bool) -> Result<Self, String> {
        let mut parsed = self.with_visibility(visible)?;
        parsed.bytes[10] = (parsed.bytes[10] & !2) | (u8::from(suppressed) << 1);
        Ok(parsed)
    }
    pub fn unit(&self) -> NumericUnit {
        if let Some(unit) = self.inferred_unit {
            return unit;
        }
        match u16::from_le_bytes(self.bytes[16..18].try_into().unwrap()) {
            48 => NumericUnit::Length,
            49 => NumericUnit::Degrees,
            50 => NumericUnit::Area,
            _ => NumericUnit::Scalar,
        }
    }
    pub fn expression_unit(&self, source: NumericUnit) -> Result<NumericUnit, String> {
        self.expression_tree().unit(source)
    }
    pub fn display_mode(&self) -> u16 {
        let rs = records(&self.bytes, 0).unwrap();
        u16::from_le_bytes(
            self.bytes[rs[2].payload + 26..rs[2].payload + 28]
                .try_into()
                .unwrap(),
        )
    }
    /// Native flag2 suppresses the caption in the supported display modes.
    /// It is separate from visibility's flag1 bit.
    pub fn caption_suppressed(&self) -> bool {
        self.bytes[10] & 2 != 0
    }
    pub fn precision(&self) -> usize {
        let rs = records(&self.bytes, 0).unwrap();
        let at = rs[2].payload + 28;
        u16::from_le_bytes(self.bytes[at..at + 2].try_into().unwrap()) as usize
    }
    pub fn value_text(&self, value: f64) -> String {
        if value.is_nan() {
            return "undefined".into();
        }
        let number = if value == f64::INFINITY {
            "∞".into()
        } else if value == f64::NEG_INFINITY {
            "−∞".into()
        } else {
            format_numeric_value(value, self.precision())
        };
        format!("{number}{}", self.unit().suffix())
    }
    pub fn anchor(&self) -> (i16, i16) {
        let rs = records(&self.bytes, 0).unwrap();
        let at = rs[2].payload + 12;
        (
            i16::from_le_bytes(self.bytes[at..at + 2].try_into().unwrap()),
            i16::from_le_bytes(self.bytes[at + 2..at + 4].try_into().unwrap()),
        )
    }
    /// Preserve native expression and caches while mapping its local font.
    pub fn with_caption_font(&self, index: u16) -> Result<Self, String> {
        let mut bytes = self.bytes.clone();
        let rs = records(&bytes, 0)?;
        let at = rs
            .iter()
            .find(|record| record.kind == record_kind::GOBJ_LABEL_STYLE)
            .ok_or("Missing numeric caption font")?
            .payload;
        bytes[at..at + 2].copy_from_slice(&index.to_le_bytes());
        let mut group = Self::parse(&bytes)?;
        group.inferred_unit = self.inferred_unit;
        Ok(group)
    }

    pub(crate) fn expression_caption_layout(
        &self,
        base: NumericCaptionLayout,
        sources: &[NumericCaptionLayout],
    ) -> Result<NumericCaptionLayout, String> {
        if sources.len() != self.sources().len() {
            return Err("Invalid numeric caption source layouts".into());
        }
        self.expression_tree().caption_layout(base, sources)
    }

    pub(crate) fn caption_is_flat(&self) -> bool {
        self.expression_tree().caption_is_flat()
    }

    pub fn set_anchor(&mut self, anchor: (i16, i16)) -> Result<(), String> {
        let rs = records(&self.bytes, 0)?;
        let at = rs[2].payload + 12;
        self.bytes[at..at + 2].copy_from_slice(&anchor.0.to_le_bytes());
        self.bytes[at + 2..at + 4].copy_from_slice(&anchor.1.to_le_bytes());
        Self::parse(&self.bytes)?;
        Ok(())
    }
    pub fn remap_source(&self, source: u32) -> Result<Self, String> {
        let mut ids = self.sources();
        ids[0] = source;
        self.remap_sources(&ids)
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

fn measured_factor(bytes: &[u8], digit_count: usize) -> u8 {
    let first = bytes[156];
    if digit_count == 2 {
        first * 10 + bytes[158]
    } else {
        first
    }
}

impl MeasuredCalculationGroup {
    pub fn set_precision(&mut self, precision: u16) -> Result<(), String> {
        let updated = calculation_bytes_with_precision(&self.bytes, precision)?;
        *self = Self::parse(&updated)?;
        Ok(())
    }
    pub fn precision(&self) -> usize {
        calculation_precision(&self.bytes).unwrap()
    }

    pub fn multiply(source: u32, factor: u8, anchor: (i16, i16)) -> Result<Self, String> {
        Self::scaled(source, factor, anchor, false)
    }
    pub fn divide(source: u32, divisor: u8, anchor: (i16, i16)) -> Result<Self, String> {
        Self::scaled(source, divisor, anchor, true)
    }
    fn scaled(source: u32, factor: u8, anchor: (i16, i16), divide: bool) -> Result<Self, String> {
        if source == 0 || factor > 99 {
            return Err("Select a measurement and a factor from 0 to 99".into());
        }
        if divide && factor == 0 {
            return Err("Cannot divide by zero".into());
        }
        let mut bytes = if factor < 10 {
            MEASURED_CALCULATION.to_vec()
        } else {
            MEASURED_CALCULATION_TWO_DIGIT.to_vec()
        };
        bytes[48..52].copy_from_slice(&source.to_le_bytes());
        if divide {
            bytes[154..156].copy_from_slice(&0x1003u16.to_le_bytes());
        }
        if factor < 10 {
            bytes[156..158].copy_from_slice(&u16::from(factor).to_le_bytes());
        } else {
            bytes[156..158].copy_from_slice(&u16::from(factor / 10).to_le_bytes());
            bytes[158..160].copy_from_slice(&u16::from(factor % 10).to_le_bytes());
        }
        bytes[72..74].copy_from_slice(&anchor.0.to_le_bytes());
        bytes[74..76].copy_from_slice(&anchor.1.to_le_bytes());
        Self::parse(&bytes)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        calculation_precision(bytes)?;
        let template = match bytes.len() {
            176 => MEASURED_CALCULATION,
            178 => MEASURED_CALCULATION_TWO_DIGIT,
            _ => return Err("Unsupported measured calculation length".into()),
        };
        let digit_count = (bytes.len() - 174) / 2;
        let records = records(bytes, 0)?;
        if records.iter().map(|record| record.kind).collect::<Vec<_>>()
            != [
                record_kind::GOBJ_HEADER,
                record_kind::GOBJ_PARENTS,
                record_kind::CALCULATION_PAYLOAD,
                record_kind::GOBJ_LABEL_STYLE,
                record_kind::GOBJ_END,
            ]
            || records[0].end - records[0].payload != 28
            || records[1].end - records[1].payload != 8
            || records[2].end - records[2].payload != 96 + 2 * digit_count
            || records[3].end - records[3].payload != 2
            || records[4].end != records[4].payload
            || u32::from_le_bytes(bytes[8..12].try_into().unwrap()) & 0xffff != 48
            || u32::from_le_bytes(bytes[48..52].try_into().unwrap()) == 0
            || u32::from_le_bytes(bytes[96..100].try_into().unwrap())
                != (64 + 2 * digit_count) as u32
            || u16::from_le_bytes(bytes[104..106].try_into().unwrap()) != (2 + digit_count) as u16
            || bytes[152..154] != [0, 0x60]
            || !matches!(
                u16::from_le_bytes(bytes[154..156].try_into().unwrap()),
                0x1002 | 0x1003
            )
            || bytes[156 + 2 * digit_count..158 + 2 * digit_count] != [2, 0]
            || (0..digit_count).any(|digit| {
                u16::from_le_bytes(bytes[156 + digit * 2..158 + digit * 2].try_into().unwrap()) > 9
            })
            || (digit_count == 2 && bytes[156] == 0)
            || (bytes[154] == 3 && measured_factor(bytes, digit_count) == 0)
        {
            return Err("Unsupported measured calculation expression".into());
        }
        for (index, (&actual, &expected)) in bytes.iter().zip(template).enumerate() {
            let variable = index == 10
                || (26..28).contains(&index)
                || (48..52).contains(&index)
                || (72..76).contains(&index)
                || (76..152).contains(&index)
                || (154..156).contains(&index)
                || (156..156 + 2 * digit_count).contains(&index);
            if !variable && actual != expected {
                return Err("Unsupported measured calculation style".into());
            }
        }
        Ok(Self {
            bytes: bytes.to_vec(),
        })
    }

    pub fn source_id(&self) -> u32 {
        u32::from_le_bytes(self.bytes[48..52].try_into().unwrap())
    }
    pub fn factor(&self) -> u8 {
        measured_factor(&self.bytes, (self.bytes.len() - 174) / 2)
    }
    pub fn divides(&self) -> bool {
        self.bytes[154] == 3
    }
    pub fn anchor(&self) -> (i16, i16) {
        (
            i16::from_le_bytes(self.bytes[72..74].try_into().unwrap()),
            i16::from_le_bytes(self.bytes[74..76].try_into().unwrap()),
        )
    }
    pub fn set_anchor(&mut self, anchor: (i16, i16)) -> Result<(), String> {
        self.bytes[72..74].copy_from_slice(&anchor.0.to_le_bytes());
        self.bytes[74..76].copy_from_slice(&anchor.1.to_le_bytes());
        Self::parse(&self.bytes)?;
        Ok(())
    }
    pub fn remap_source(&self, source: u32) -> Result<Self, String> {
        let mut result = self.clone();
        result.bytes[48..52].copy_from_slice(&source.to_le_bytes());
        Self::parse(&result.bytes)
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl CalculationGroup {
    pub fn display_mode(&self) -> u16 {
        let rs = records(&self.bytes, 0).unwrap();
        u16::from_le_bytes(
            self.bytes[rs[1].payload + 26..rs[1].payload + 28]
                .try_into()
                .unwrap(),
        )
    }

    /// The explicitly stored calculation name, without inventing a caption.
    pub fn name(&self) -> Option<&str> {
        let rs = records(&self.bytes, 0).ok()?;
        let label = rs
            .iter()
            .find(|record| record.kind == record_kind::GOBJ_LABEL)?;
        let len = u16::from_le_bytes(
            self.bytes[label.payload + 22..label.payload + 24]
                .try_into()
                .ok()?,
        ) as usize;
        std::str::from_utf8(&self.bytes[label.payload + 24..label.payload + 24 + len])
            .ok()
            .filter(|name| !name.is_empty())
    }

    /// Whether the source-free calculation uses the native angle header.
    pub fn is_native_radian_angle(&self) -> bool {
        self.bytes.get(16..18) == Some(&[49, 0])
    }

    /// Edit an expression while retaining its numeric unit and presentation
    /// records. A change of quantity family is a separate operation.
    pub fn set_expression(&mut self, expression: &str) -> Result<(), String> {
        let words = calculation_words(expression, "")?;
        if calculation_tree(&words)?.unit(NumericUnit::Scalar)? != self.unit() {
            return Err("Expression must retain the calculation's numeric unit".into());
        }
        let rs = records(&self.bytes, 0)?;
        let mut payload = self.bytes[rs[1].payload..rs[1].end].to_vec();
        payload.truncate(92);
        payload[36..40].copy_from_slice(&(60 + 2 * words.len() as u32).to_le_bytes());
        payload[44..46].copy_from_slice(&(words.len() as u16).to_le_bytes());
        for word in words {
            payload.extend_from_slice(&word.to_le_bytes());
        }
        let mut bytes = self.bytes[..rs[1].start].to_vec();
        put_record(&mut bytes, record_kind::CALCULATION_PAYLOAD, &payload);
        bytes.extend_from_slice(&self.bytes[rs[1].end..]);
        let parsed = Self::parse(&bytes)?;
        *self = parsed;
        Ok(())
    }

    pub fn set_precision(&mut self, precision: u16) -> Result<(), String> {
        let updated = calculation_bytes_with_precision(&self.bytes, precision)?;
        *self = Self::parse(&updated)?;
        Ok(())
    }
    pub fn precision(&self) -> usize {
        calculation_precision(&self.bytes).unwrap()
    }

    pub fn literal_two_plus_three() -> Self {
        Self {
            bytes: calculation_template().to_vec(),
        }
    }
    pub fn from_expression(expression: &str) -> Result<Self, String> {
        if let Ok(group) = Self::small_integer_expression(expression) {
            return Ok(group);
        }
        let words = calculation_words(expression, "")?;
        let tree = calculation_tree(&words)?;
        let unit = tree.unit(NumericUnit::Scalar)?;
        let base = Self::literal_two_plus_three();
        let rs = records(&base.bytes, 0)?;
        let mut payload = base.bytes[rs[1].payload..rs[1].end].to_vec();
        payload.truncate(92);
        payload[36..40].copy_from_slice(&(60 + 2 * words.len() as u32).to_le_bytes());
        payload[44..46].copy_from_slice(&(words.len() as u16).to_le_bytes());
        for word in &words {
            payload.extend_from_slice(&word.to_le_bytes());
        }
        let mut bytes = base.bytes[..rs[1].start].to_vec();
        put_record(&mut bytes, record_kind::CALCULATION_PAYLOAD, &payload);
        bytes.extend_from_slice(&base.bytes[rs[1].end..]);
        if words.contains(&0x0100) || matches!(unit, NumericUnit::Length | NumericUnit::Area) {
            bytes[16..18].copy_from_slice(&unit.subtype().to_le_bytes());
        }
        Self::parse(&bytes)
    }
    fn expression_tree(&self) -> Result<ParameterExpr, String> {
        let rs = records(&self.bytes, 0)?;
        let words = self.bytes[rs[1].payload + 92..rs[1].end]
            .chunks_exact(2)
            .map(|word| u16::from_le_bytes(word.try_into().unwrap()))
            .collect::<Vec<_>>();
        if words.iter().any(|word| (0x6000..=0x60ff).contains(word)) {
            return Err("Literal calculation has a source reference".into());
        }
        let tree = calculation_tree(&words)?;
        let unit = tree.unit(NumericUnit::Scalar)?;
        let subtype = u16::from_le_bytes(self.bytes[16..18].try_into().unwrap());
        // Typed native quantities must agree with the expression. Subtype51
        // is also the legacy generic expression container, including angles.
        if subtype != 51 && subtype != unit.subtype() {
            return Err("Calculation quantity subtype disagrees with expression".into());
        }
        Ok(tree)
    }
    pub fn unit(&self) -> NumericUnit {
        self.expression_tree()
            .unwrap()
            .unit(NumericUnit::Scalar)
            .unwrap()
    }
    pub fn evaluated_value(&self) -> Option<f64> {
        self.expression_tree().ok()?.eval(0.)
    }
    pub fn value_text(&self) -> String {
        let value = self.value();
        if value.is_nan() {
            return "undefined".into();
        }
        let number = if value == f64::INFINITY {
            "∞".into()
        } else if value == f64::NEG_INFINITY {
            "−∞".into()
        } else {
            format_numeric_value(value, self.precision())
        };
        format!("{number}{}", self.unit().suffix())
    }
    pub fn small_integer_expression(expression: &str) -> Result<Self, String> {
        let compact = expression
            .chars()
            .filter(|ch| !ch.is_whitespace())
            .collect::<String>();
        let Some(op_at) = compact.find(['+', '-', '−', '*', '×', '·', '/', '÷']) else {
            return Err("Enter a calculation such as 12 + 34".into());
        };
        let operator_char = compact[op_at..].chars().next().unwrap();
        let left_text = &compact[..op_at];
        let right_text = &compact[op_at + operator_char.len_utf8()..];
        let valid_operand = |text: &str| {
            (1..=2).contains(&text.len())
                && text.bytes().all(|byte| byte.is_ascii_digit())
                && (text.len() == 1 || !text.starts_with('0'))
        };
        if !valid_operand(left_text) || !valid_operand(right_text) {
            return Err("Calculation operands must be integers from 0 to 99".into());
        }
        let left: u32 = left_text.parse().unwrap();
        let right: u32 = right_text.parse().unwrap();
        let operator = match operator_char {
            '+' => 0,
            '-' | '−' => 1,
            '*' | '×' | '·' => 2,
            '/' | '÷' => 3,
            _ => return Err("Calculation needs +, -, *, or /".into()),
        };
        if operator == 3 && right == 0 {
            return Err("Cannot divide by zero".into());
        }
        let mut group = Self::literal_two_plus_three();
        let rs = records(&group.bytes, 0)?;
        let mut payload = group.bytes[rs[1].payload..rs[1].end].to_vec();
        payload.truncate(92);
        let mut tokens = Vec::new();
        for digit in left_text.bytes() {
            tokens.push(u16::from(digit - b'0'));
        }
        tokens.push(0x1000 + operator);
        for digit in right_text.bytes() {
            tokens.push(u16::from(digit - b'0'));
        }
        payload[44..46].copy_from_slice(&((tokens.len()) as u16).to_le_bytes());
        for token in tokens {
            payload.extend_from_slice(&token.to_le_bytes());
        }
        let inner_length = (payload.len() - 32) as u32;
        payload[36..40].copy_from_slice(&inner_length.to_le_bytes());
        let mut bytes = group.bytes[..rs[1].start].to_vec();
        put_record(&mut bytes, record_kind::CALCULATION_PAYLOAD, &payload);
        bytes.extend_from_slice(&group.bytes[rs[1].end..]);
        group.bytes = bytes;
        let bbox = records(&group.bytes, 0)?[3].payload;
        let x = i16::from_le_bytes(group.bytes[bbox..bbox + 2].try_into().unwrap());
        let y = i16::from_le_bytes(group.bytes[bbox + 2..bbox + 4].try_into().unwrap());
        let result = match operator {
            0 => left as i32 + right as i32,
            1 => left as i32 - right as i32,
            2 => (left * right) as i32,
            3 => 0,
            _ => unreachable!(),
        };
        let width = if operator == 3 {
            88 + 10 * (left_text.len().max(right_text.len()) - 1)
        } else {
            let base = [114, 111, 95][operator as usize];
            let result_digits = result.unsigned_abs().to_string().len();
            base + 10 * (left_text.len() + right_text.len() - 2 + result_digits - 1)
                + if result < 0 { 10 } else { 0 }
        } as i16;
        group.bytes[bbox + 4..bbox + 6].copy_from_slice(&(x + width).to_le_bytes());
        group.bytes[bbox + 6..bbox + 8]
            .copy_from_slice(&(y + if operator == 3 { 55 } else { 26 }).to_le_bytes());
        Self::parse(&group.bytes)
    }
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        calculation_precision(bytes)?;
        let rs = records(bytes, 0)?;
        let font_index = match rs.iter().map(|r| r.kind).collect::<Vec<_>>().as_slice() {
            [
                record_kind::GOBJ_HEADER,
                record_kind::CALCULATION_PAYLOAD,
                record_kind::GOBJ_LABEL_STYLE,
                record_kind::NUMBER_BOX,
                record_kind::GOBJ_END,
            ] => 2,
            [
                record_kind::GOBJ_HEADER,
                record_kind::CALCULATION_PAYLOAD,
                record_kind::GOBJ_LABEL,
                record_kind::GOBJ_LABEL_STYLE,
                record_kind::NUMBER_BOX,
                record_kind::GOBJ_END,
            ] => {
                crate::text_records::LabelAux::parse(&bytes[rs[2].payload..rs[2].end])?;
                3
            }
            _ => return Err("Unsupported calculation record sequence".into()),
        };
        if rs[0].end - rs[0].payload != 28
            || rs[font_index].end - rs[font_index].payload != 2
            || rs[font_index + 1].end - rs[font_index + 1].payload != 8
            || rs.last().unwrap().end != rs.last().unwrap().payload
            || u32::from_le_bytes(bytes[8..12].try_into().unwrap()) & 0xffff != 0
            || !matches!(
                u16::from_le_bytes(bytes[16..18].try_into().unwrap()),
                48..=51
            )
        {
            return Err("Unsupported calculation record lengths or subtype".into());
        }
        let payload = &bytes[rs[1].payload..rs[1].end];
        if !(94..=604).contains(&payload.len())
            || !payload.len().is_multiple_of(2)
            || u32::from_le_bytes(payload[36..40].try_into().unwrap()) as usize
                != payload.len() - 32
            || u16::from_le_bytes(payload[44..46].try_into().unwrap()) as usize
                != (payload.len() - 92) / 2
        {
            return Err("Unsupported calculation byte length".into());
        }
        let template = calculation_template();
        let base = records(template, 0)?;
        let expected = &template[base[1].payload..base[1].end];
        for range in [0..12, 16..22, 24..26, 32..36, 40..44, 46..48] {
            if payload[range.clone()] != expected[range] {
                return Err("Unsupported calculation numeric representation".into());
            }
        }
        if !matches!(
            u16::from_le_bytes(payload[26..28].try_into().unwrap()),
            0 | 1 | 3
        ) {
            return Err("Unsupported calculation display mode".into());
        }
        let result = Self {
            bytes: bytes.to_vec(),
        };
        result.expression_tree()?;
        let anchor = result.anchor();
        let bbox = rs[font_index + 1].payload;
        let word = |offset| {
            i16::from_le_bytes(bytes[bbox + offset..bbox + offset + 2].try_into().unwrap())
        };
        if (word(0), word(2)) != anchor
            || !(1..=2048).contains(&(i32::from(word(4)) - i32::from(word(0))))
            || !(1..=2048).contains(&(i32::from(word(6)) - i32::from(word(2))))
        {
            return Err("Calculation anchor and box disagree".into());
        }
        Ok(result)
    }
    fn parts_from_payload(payload: &[u8]) -> Result<(u32, u32, u8), String> {
        let tokens = payload[92..]
            .chunks_exact(2)
            .map(|word| u16::from_le_bytes(word.try_into().unwrap()))
            .collect::<Vec<_>>();
        let Some(op_at) = tokens
            .iter()
            .position(|word| (0x1000..=0x1003).contains(word))
        else {
            return Err("Unsupported calculation expression".into());
        };
        let right_end = tokens.len();
        let left = &tokens[..op_at];
        let right = &tokens[op_at + 1..right_end];
        let valid_digits = |digits: &[u16]| {
            (1..=2).contains(&digits.len())
                && digits.iter().all(|digit| *digit <= 9)
                && (digits.len() == 1 || digits[0] != 0)
        };
        if !valid_digits(left) || !valid_digits(right) || right.iter().any(|digit| *digit >= 0x1000)
        {
            return Err("Unsupported calculation expression".into());
        }
        let value = |digits: &[u16]| {
            digits
                .iter()
                .fold(0u32, |value, digit| value * 10 + u32::from(*digit))
        };
        let (left, right, operator) = (value(left), value(right), (tokens[op_at] - 0x1000) as u8);
        if operator == 3 && right == 0 {
            return Err("Cannot divide by zero".into());
        }
        Ok((left, right, operator))
    }
    fn parts(&self) -> (u32, u32, u8) {
        let rs = records(&self.bytes, 0).unwrap();
        Self::parts_from_payload(&self.bytes[rs[1].payload..rs[1].end]).unwrap()
    }
    pub fn expression(&self) -> String {
        let rs = records(&self.bytes, 0).unwrap();
        if Self::parts_from_payload(&self.bytes[rs[1].payload..rs[1].end]).is_err() {
            return self.expression_tree().unwrap().display("");
        }
        let (left, right, op) = self.parts();
        let operator = match op {
            0 => "+",
            1 => "−",
            2 => "·",
            3 => "÷",
            _ => unreachable!(),
        };
        format!("{left} {operator} {right}")
    }
    pub fn value(&self) -> f64 {
        self.expression_tree()
            .ok()
            .and_then(|tree| tree.eval_raw(0.))
            .unwrap_or(f64::NAN)
    }
    pub fn anchor(&self) -> (i16, i16) {
        let rs = records(&self.bytes, 0).unwrap();
        let at = rs[1].payload + 12;
        (
            i16::from_le_bytes(self.bytes[at..at + 2].try_into().unwrap()),
            i16::from_le_bytes(self.bytes[at + 2..at + 4].try_into().unwrap()),
        )
    }
    pub(crate) fn expression_caption_layout(
        &self,
        base: NumericCaptionLayout,
    ) -> Result<NumericCaptionLayout, String> {
        self.expression_tree()?.caption_layout(base, &[])
    }

    /// Persisted native caption bounds, including the original layout cache.
    pub fn bbox(&self) -> ((i16, i16), (i16, i16)) {
        let rs = records(&self.bytes, 0).unwrap();
        let at = rs
            .iter()
            .find(|record| record.kind == record_kind::NUMBER_BOX)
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
        let bbox = rs
            .iter()
            .find(|record| record.kind == record_kind::NUMBER_BOX)
            .unwrap()
            .payload;
        let delta = (
            i32::from(anchor.0) - i32::from(before.0),
            i32::from(anchor.1) - i32::from(before.1),
        );
        let mut updates = Vec::new();
        for (index, difference) in [(0, delta.0), (2, delta.1), (4, delta.0), (6, delta.1)] {
            let old = i16::from_le_bytes(
                self.bytes[bbox + index..bbox + index + 2]
                    .try_into()
                    .unwrap(),
            );
            updates.push((
                index,
                i16::try_from(i32::from(old) + difference)
                    .map_err(|_| "Calculation box coordinate overflow")?,
            ));
        }
        let at = rs[1].payload + 12;
        self.bytes[at..at + 2].copy_from_slice(&anchor.0.to_le_bytes());
        self.bytes[at + 2..at + 4].copy_from_slice(&anchor.1.to_le_bytes());
        for (index, value) in updates {
            self.bytes[bbox + index..bbox + index + 2].copy_from_slice(&value.to_le_bytes());
        }
        Ok(())
    }
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

pub fn append_literal_sum(blank: &[u8]) -> Result<Vec<u8>, String> {
    append_to_blank(blank, CalculationGroup::literal_two_plus_three().as_bytes())
}
