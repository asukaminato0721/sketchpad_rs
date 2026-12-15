use super::parameter::decimal_words;
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableGroup {
    bytes: Vec<u8>,
}

pub(crate) fn table_value_text(value: f64) -> Result<String, String> {
    if !value.is_finite()
        || value.abs() > 99.99
        || (value * 100. - (value * 100.).round()).abs() > 1e-7
    {
        return Err(
            "This table supports values within ±99.99 with up to two decimal places".into(),
        );
    }
    decimal_words(value)?;
    let rendered = if value < 0.0 {
        format!("–{:.2}", -value)
    } else {
        format!("{value:.2}")
    };
    Ok(format!("T{}x{rendered}>>", rendered.len()))
}

fn take_table_value(text: &str) -> Option<(f64, &str)> {
    let rest = text.strip_prefix('T')?;
    let (width, following) = rest.split_once('x')?;
    let width = width.parse::<usize>().ok()?;
    if !(4..=8).contains(&width) {
        return None;
    }
    let rendered = following.get(..width)?;
    let rest = following.get(width..)?.strip_prefix(">>")?;
    let ascii = rendered
        .strip_prefix('–')
        .map_or_else(|| rendered.to_owned(), |absolute| format!("-{absolute}"));
    let value = ascii.parse::<f64>().ok()?;
    let consumed = &text[..text.len() - rest.len()];
    (table_value_text(value).ok()?.as_str() == consumed).then_some((value, rest))
}

fn canonical_table_values(
    source: u32,
    anchor: (i16, i16),
    values: &[f64],
) -> Result<Vec<u8>, String> {
    if source == 0 || !(1..=256).contains(&values.len()) {
        return Err("Invalid table source or row count".into());
    }
    let base = table_template();
    let rs = records(base, 0)?;
    let mut layout = base[rs[2].payload..rs[2].payload + 51].to_vec();
    layout[12..14].copy_from_slice(&anchor.0.to_le_bytes());
    layout[14..16].copy_from_slice(&anchor.1.to_le_bytes());
    layout[16..18].copy_from_slice(&((values.len() + 2) as u16).to_le_bytes());
    for &value in values {
        layout.extend_from_slice(format!("0<H<{}", table_value_text(value)?).as_bytes());
    }
    while !layout.len().is_multiple_of(4) {
        layout.push(0);
    }
    let layout_len = layout.len() as u32;
    layout[4..8].copy_from_slice(&layout_len.to_le_bytes());
    let mut refs = base[rs[1].payload..rs[1].end].to_vec();
    refs[4..8].copy_from_slice(&source.to_le_bytes());
    let mut group = Vec::new();
    put_record(
        &mut group,
        record_kind::GOBJ_HEADER,
        &base[rs[0].payload..rs[0].end],
    );
    put_record(&mut group, record_kind::GOBJ_PARENTS, &refs);
    put_record(&mut group, record_kind::TABLE_LAYOUT, &layout);
    put_record(
        &mut group,
        record_kind::GOBJ_LABEL_STYLE,
        &base[rs[3].payload..rs[3].end],
    );
    put_record(&mut group, record_kind::GOBJ_END, &[]);
    Ok(group)
}

fn default_table_values(layout: &[u8], rows: usize) -> Option<Vec<f64>> {
    let text = layout.get(51..)?;
    let used = text
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(text.len());
    if text.len() - used > 3 {
        return None;
    }
    let mut rest = std::str::from_utf8(&text[..used]).ok()?;
    // Each row encodes at least `"0<H<"` plus one digit (5 bytes).
    if rows > used / 5 {
        return None;
    }
    let mut values = Vec::with_capacity(rows);
    for _ in 0..rows {
        let (value, following) = take_table_value(rest.strip_prefix("0<H<")?)?;
        rest = following;
        values.push(value);
    }
    rest.is_empty().then_some(values)
}

fn pair_table_values(layout: &[u8], rows: usize) -> Option<Vec<[f64; 2]>> {
    for padding in 0..=3 {
        let Some(text) = layout.get(72..layout.len().checked_sub(padding)?) else {
            continue;
        };
        let Ok(mut rest) = std::str::from_utf8(text) else {
            continue;
        };
        // Each pair row encodes at least `"0<H<"` + digit + `"<H<"` + digit (9 bytes).
        if rows > text.len() / 9 {
            continue;
        }
        let mut values = Vec::with_capacity(rows);
        let mut valid = true;
        for _ in 0..rows {
            let Some((x, following)) = rest.strip_prefix("0<H<").and_then(take_table_value) else {
                valid = false;
                break;
            };
            let Some((y, following)) = following.strip_prefix("<H<").and_then(take_table_value)
            else {
                valid = false;
                break;
            };
            values.push([x, y]);
            rest = following;
        }
        if valid && rest.is_empty() {
            return Some(values);
        }
    }
    None
}

fn canonical_pair_table(
    values: &[[f64; 2]],
    anchor: (i16, i16),
    sources: [u32; 2],
) -> Result<Vec<u8>, String> {
    if !(1..=256).contains(&values.len()) {
        return Err("Pair table requires one to 256 rows".into());
    }
    if sources[0] == 0 || sources[1] == 0 || sources[0] == sources[1] {
        return Err("Invalid pair table sources".into());
    }
    let base = two_column_table_template();
    let rs = records(base, 0)?;
    let mut layout = base[rs[2].payload..rs[2].payload + 72].to_vec();
    layout[12..14].copy_from_slice(&anchor.0.to_le_bytes());
    layout[14..16].copy_from_slice(&anchor.1.to_le_bytes());
    layout[16..18].copy_from_slice(&((values.len() + 2) as u16).to_le_bytes());
    for &[x, y] in values {
        let row = format!("0<H<{}<H<{}", table_value_text(x)?, table_value_text(y)?);
        layout.extend_from_slice(row.as_bytes());
    }
    let used_len = layout.len();
    while !layout.len().is_multiple_of(4) {
        layout.push(0);
    }
    // Keep the opaque alignment bytes observed in the original two- and
    // three-row files, so existing generated files retain their exact bytes.
    match (values.len(), used_len) {
        (2, 122) => layout[122..124].copy_from_slice(&[10, 72]),
        (3, 147) => layout[147] = 230,
        _ => {}
    }
    let length = layout.len() as u32;
    layout[4..8].copy_from_slice(&length.to_le_bytes());
    let mut group = Vec::new();
    put_record(
        &mut group,
        record_kind::GOBJ_HEADER,
        &base[rs[0].payload..rs[0].end],
    );
    let mut refs = base[rs[1].payload..rs[1].end].to_vec();
    refs[4..8].copy_from_slice(&sources[0].to_le_bytes());
    refs[8..12].copy_from_slice(&sources[1].to_le_bytes());
    put_record(&mut group, record_kind::GOBJ_PARENTS, &refs);
    put_record(&mut group, record_kind::TABLE_LAYOUT, &layout);
    put_record(
        &mut group,
        record_kind::GOBJ_LABEL_STYLE,
        &base[rs[3].payload..rs[3].end],
    );
    put_record(&mut group, record_kind::GOBJ_END, &[]);
    Ok(group)
}

fn named_table_parts(layout: &[u8]) -> Option<(String, Vec<String>)> {
    if layout.len() < 28 || !layout.len().is_multiple_of(4) {
        return None;
    }
    let text = &layout[28..];
    let used = text
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(text.len());
    if text.len() - used > 3 || text[used..].iter().any(|byte| *byte != 0) {
        return None;
    }
    let text = std::str::from_utf8(&text[..used]).ok()?;
    let rest = text.strip_prefix("000<SS2<T")?;
    let (name_len, rest) = rest.split_once('x')?;
    let name_len = name_len.parse::<usize>().ok()?;
    if !(1..=32).contains(&name_len) || rest.len() < name_len {
        return None;
    }
    let name = rest.get(..name_len)?;
    let rest = rest.get(name_len..)?;
    if !name.as_bytes()[0].is_ascii_alphabetic()
        || !name
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
    {
        return None;
    }
    let values = table_decimal_rows(rest.strip_prefix(">>")?, true)?;
    Some((name.to_owned(), values))
}

/// Rich-text run lengths count UTF-8 bytes. Historical ASCII-minus named rows
/// remain readable, while new writers use the observed native en dash.
fn table_decimal_rows(mut rest: &str, allow_ascii_minus: bool) -> Option<Vec<String>> {
    let mut values = Vec::new();
    while !rest.is_empty() {
        if values.len() >= 256 {
            return None;
        }
        let (length, after) = rest.strip_prefix("0<H<T")?.split_once('x')?;
        let length = length.parse::<usize>().ok()?;
        if !(1..=8).contains(&length) {
            return None;
        }
        let value = after.get(..length)?;
        rest = after.get(length..)?.strip_prefix(">>")?;
        let decimals = value
            .split_once('.')
            .map_or(0, |(_, fraction)| fraction.len());
        if decimals > 2 {
            return None;
        }
        let decimal = value
            .strip_prefix('–')
            .map_or_else(|| value.to_owned(), |absolute| format!("-{absolute}"));
        if !decimal.is_ascii() {
            return None;
        }
        let numeric = decimal.parse::<f64>().ok()?;
        table_value_text(numeric).ok()?;
        if named_table_value_text(numeric, decimals).ok()? != value
            && !(allow_ascii_minus
                && value.starts_with('-')
                && format_fixed_numeric_value(numeric, decimals) == value)
        {
            return None;
        }
        values.push(value.to_owned());
    }
    (!values.is_empty()).then_some(values)
}

pub fn named_table_value_text(value: f64, precision: usize) -> Result<String, String> {
    table_value_text(value)?;
    if precision > 2 {
        return Err("Named tables support up to two decimal places".into());
    }
    Ok(format_fixed_numeric_value(value, precision).replacen('-', "–", 1))
}

// Native automatically numbered headers encode the base letter and subscript
// as separate text runs rather than the plain-name grammar.
pub(super) fn indexed_table_parts(layout: &[u8]) -> Option<(String, Vec<String>)> {
    if layout.len() < 28 || !layout.len().is_multiple_of(4) {
        return None;
    }
    let text = &layout[28..];
    let used = text
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(text.len());
    if text.len() - used > 3 || text[used..].iter().any(|byte| *byte != 0) {
        return None;
    }
    let text = std::str::from_utf8(&text[..used]).ok()?;
    let rest = text.strip_prefix("000<-<SS2<T1xt>><T")?;
    let (length, rest) = rest.split_once('x')?;
    let length = length.parse::<usize>().ok()?;
    if !(1..=10).contains(&length) || rest.len() < length {
        return None;
    }
    let index = rest.get(..length)?;
    let rest = rest.get(length..)?;
    let number = index.parse::<u32>().ok()?;
    if number == 0 || number.to_string() != index {
        return None;
    }
    let values = table_decimal_rows(rest.strip_prefix(">>")?, false)?;
    Some((format!("t[{number}]"), values))
}

fn canonical_indexed_table(
    source: u32,
    name: &str,
    values: &[String],
    anchor: (i16, i16),
    font: u16,
) -> Result<Vec<u8>, String> {
    let index = name
        .strip_prefix("t[")
        .and_then(|name| name.strip_suffix(']'))
        .ok_or("Invalid indexed table name")?;
    if source == 0 || !(1..=256).contains(&values.len()) {
        return Err("Invalid indexed table source or rows".into());
    }
    static INDEXED_TEMPLATE: OnceLock<&'static [u8]> = OnceLock::new();
    let base = INDEXED_TEMPLATE.get_or_init(|| {
        object_group_slice(
            include_bytes!(
                "../../../../tests/fixtures/numeric_parameter_table_all_unnamed_native_created.gsp"
            ),
            15,
        )
    });
    let rs = records(base, 0)?;
    let mut layout = base[rs[2].payload..rs[2].payload + 28].to_vec();
    layout[12..14].copy_from_slice(&anchor.0.to_le_bytes());
    layout[14..16].copy_from_slice(&anchor.1.to_le_bytes());
    layout[16..18].copy_from_slice(&((values.len() + 2) as u16).to_le_bytes());
    layout.extend_from_slice(format!("000<-<SS2<T1xt>><T{}x{index}>>", index.len()).as_bytes());
    for value in values {
        layout.extend_from_slice(format!("0<H<T{}x{value}>>", value.len()).as_bytes());
    }
    while !layout.len().is_multiple_of(4) {
        layout.push(0);
    }
    if indexed_table_parts(&layout) != Some((name.to_owned(), values.to_vec())) {
        return Err("Invalid indexed table text".into());
    }
    let length = layout.len() as u32;
    layout[4..8].copy_from_slice(&length.to_le_bytes());
    let mut refs = base[rs[1].payload..rs[1].end].to_vec();
    refs[4..8].copy_from_slice(&source.to_le_bytes());
    let mut group = Vec::new();
    put_record(
        &mut group,
        record_kind::GOBJ_HEADER,
        &base[rs[0].payload..rs[0].end],
    );
    put_record(&mut group, record_kind::GOBJ_PARENTS, &refs);
    put_record(&mut group, record_kind::TABLE_LAYOUT, &layout);
    put_record(
        &mut group,
        record_kind::GOBJ_LABEL_STYLE,
        &font.to_le_bytes(),
    );
    put_record(&mut group, record_kind::GOBJ_END, &[]);
    Ok(group)
}

fn canonical_named_table(
    source: u32,
    name: &str,
    values: &[String],
    anchor: (i16, i16),
    font: u16,
) -> Result<Vec<u8>, String> {
    if source == 0 || name.len() > 32 || !(1..=256).contains(&values.len()) {
        return Err("Invalid named table source or value".into());
    }
    let base = table_template();
    let rs = records(base, 0)?;
    let mut layout = base[rs[2].payload..rs[2].payload + 28].to_vec();
    layout[12..14].copy_from_slice(&anchor.0.to_le_bytes());
    layout[14..16].copy_from_slice(&anchor.1.to_le_bytes());
    layout[16..18].copy_from_slice(&((values.len() + 2) as u16).to_le_bytes());
    layout.extend_from_slice(format!("000<SS2<T{}x{name}>>", name.len()).as_bytes());
    for value in values {
        layout.extend_from_slice(format!("0<H<T{}x{value}>>", value.len()).as_bytes());
    }
    while !layout.len().is_multiple_of(4) {
        layout.push(0);
    }
    if named_table_parts(&layout) != Some((name.to_owned(), values.to_vec())) {
        return Err("Invalid named table text".into());
    }
    let layout_len = layout.len() as u32;
    layout[4..8].copy_from_slice(&layout_len.to_le_bytes());
    let mut refs = base[rs[1].payload..rs[1].end].to_vec();
    refs[4..8].copy_from_slice(&source.to_le_bytes());
    let mut group = Vec::new();
    put_record(
        &mut group,
        record_kind::GOBJ_HEADER,
        &base[rs[0].payload..rs[0].end],
    );
    put_record(&mut group, record_kind::GOBJ_PARENTS, &refs);
    put_record(&mut group, record_kind::TABLE_LAYOUT, &layout);
    put_record(
        &mut group,
        record_kind::GOBJ_LABEL_STYLE,
        &font.to_le_bytes(),
    );
    put_record(&mut group, record_kind::GOBJ_END, &[]);
    Ok(group)
}

fn general_table_node_end(bytes: &[u8]) -> Option<usize> {
    if bytes.first() != Some(&b'<') {
        return None;
    }
    let mut depth = 0usize;
    let mut at = 0usize;
    while at < bytes.len() {
        if bytes[at..].starts_with(b"<T''>") {
            at += 5;
            if depth == 0 {
                return Some(at);
            }
            continue;
        }
        match bytes[at] {
            b'<' if bytes.get(at + 1) == Some(&b'T') => {
                let separator = bytes[at + 2..].iter().position(|byte| *byte == b'x')? + at + 2;
                let length =
                    usize::from_str_radix(std::str::from_utf8(&bytes[at + 2..separator]).ok()?, 16)
                        .ok()?;
                at = separator.checked_add(1 + length)?;
                if bytes.get(at) != Some(&b'>') {
                    return None;
                }
                at += 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            b'<' => {
                depth += 1;
                at += 1;
            }
            b'>' => {
                depth = depth.checked_sub(1)?;
                at += 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => at += 1,
        }
    }
    None
}

fn superscript_text(text: &str) -> String {
    text.chars()
        .map(|character| match character {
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
            '+' => '⁺',
            '-' | '−' => '⁻',
            '=' => '⁼',
            '(' => '⁽',
            ')' => '⁾',
            other => other,
        })
        .collect()
}

fn general_table_cell(bytes: &[u8], source_count: usize) -> Option<(String, usize)> {
    let used = general_table_node_end(bytes)?;
    let markup = &bytes[..used];
    let markup_length = u16::try_from(markup.len()).ok()?;
    let inner = (18 + markup.len() + 2) & !1;
    let mut rich = vec![0; (inner + 3) & !3];
    rich[..4].copy_from_slice(&[0xfc, 8, 0, 0]);
    rich[4..8].copy_from_slice(&(inner as u32).to_le_bytes());
    rich[8..12].copy_from_slice(&[4, 0, 0, 0]);
    rich[16..18].copy_from_slice(&markup_length.to_le_bytes());
    rich[18..18 + markup.len()].copy_from_slice(markup);
    let text = crate::document::referenced_text::ReferencedText::from_rich(&rich, source_count)
        .ok()
        .map(|text| {
            text.evaluate(|_, cache| cache.map(str::to_owned))
                .into_iter()
                .map(|row| {
                    row.into_iter()
                        .map(|run| {
                            if run.style.font.superscript_depth > 0 {
                                superscript_text(&run.text)
                            } else {
                                run.text
                            }
                        })
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        // Native caches use a few internal presentation-only nodes for an
        // undefined result. Their exact glyph tree is not a numeric value.
        .unwrap_or_else(|| "undefined".into());
    Some((text, used))
}

fn general_table_cells(layout: &[u8], source_count: usize) -> Option<Vec<Vec<String>>> {
    if !(2..=256).contains(&source_count)
        || layout.len() < 28 + source_count + 2
        || !layout.len().is_multiple_of(4)
        || layout[..4] != [0x0d, 0x09, 0, 0]
        || u32::from_le_bytes(layout[4..8].try_into().ok()?) as usize != layout.len()
        || layout[8..12] != [0x10, 0, 0, 0]
        || usize::from(u16::from_le_bytes(layout[18..20].try_into().ok()?)) != source_count + 1
        || !matches!(layout[20], 0 | 1)
        || layout[21..28] != [0; 7]
    {
        return None;
    }
    let matrix_rows =
        usize::from(u16::from_le_bytes(layout[16..18].try_into().ok()?)).checked_sub(1)?;
    if !(2..=257).contains(&matrix_rows) {
        return None;
    }
    let prefix = source_count + 2;
    if layout[28..28 + prefix].iter().any(|byte| *byte != b'0') {
        return None;
    }
    let mut rest = &layout[28 + prefix..];
    let mut rows = Vec::with_capacity(matrix_rows);
    for row in 0..matrix_rows {
        if row != 0 {
            rest = rest.strip_prefix(b"0")?;
        }
        let mut cells = Vec::with_capacity(source_count);
        for _ in 0..source_count {
            let (cell, used) = general_table_cell(rest, source_count)?;
            cells.push(cell);
            rest = &rest[used..];
        }
        rows.push(cells);
    }
    (rest.len() <= 3).then_some(rows)
}

impl TableGroup {
    pub(crate) fn font_reference(&self) -> u16 {
        let rs = records(&self.bytes, 0).unwrap();
        let font = rs
            .iter()
            .find(|record| record.kind == record_kind::GOBJ_LABEL_STYLE)
            .unwrap();
        u16::from_le_bytes(self.bytes[font.payload..font.end].try_into().unwrap())
    }

    pub(crate) fn with_font_reference(mut self, font: u16) -> Result<Self, String> {
        let rs = records(&self.bytes, 0)?;
        let record = rs
            .iter()
            .find(|record| record.kind == record_kind::GOBJ_LABEL_STYLE)
            .filter(|record| record.end - record.payload == 2)
            .ok_or("Invalid table font reference")?;
        self.bytes[record.payload..record.end].copy_from_slice(&font.to_le_bytes());
        Self::parse(&self.bytes)
    }

    pub fn default_snapshot() -> Self {
        Self {
            bytes: table_template().to_vec(),
        }
    }

    pub(crate) fn indexed_snapshot(
        source: u32,
        parameter: &ParameterGroup,
        anchor: (i16, i16),
        font: u16,
    ) -> Result<Self, String> {
        if parameter.unit() != NumericUnit::Scalar || parameter.display_mode() == 0 {
            return Err("Indexed tables require a named scalar parameter".into());
        }
        let value = named_table_value_text(parameter.value(), parameter.precision())?;
        Self::parse(&canonical_indexed_table(
            source,
            parameter.name(),
            &[value],
            anchor,
            font,
        )?)
    }

    pub fn named_snapshot(
        source: u32,
        parameter: &ParameterGroup,
        anchor: (i16, i16),
    ) -> Result<Self, String> {
        if parameter.unit() != NumericUnit::Scalar {
            return Err("This table supports scalar parameters".into());
        }
        table_value_text(parameter.value())?;
        let value = named_table_value_text(parameter.value(), parameter.precision())?;
        let bytes = canonical_named_table(source, parameter.name(), &[value], anchor, 1)?;
        Self::parse(&bytes)
    }

    pub fn pair_snapshot() -> Self {
        Self {
            bytes: two_column_table_template().to_vec(),
        }
    }

    pub fn pair_snapshot_rows(rows: usize, anchor: (i16, i16)) -> Result<Self, String> {
        Self::pair_snapshot_rows_for_sources(rows, anchor, [2, 1])
    }

    pub fn pair_snapshot_rows_for_sources(
        rows: usize,
        anchor: (i16, i16),
        sources: [u32; 2],
    ) -> Result<Self, String> {
        if !(1..=256).contains(&rows) {
            return Err("Pair table requires one to 256 rows".into());
        }
        Ok(Self {
            bytes: canonical_pair_table(&vec![[1.0, 1.0]; rows], anchor, sources)?,
        })
    }

    pub fn parse_pair(bytes: &[u8]) -> Result<Self, String> {
        let rs = records(bytes, 0)?;
        if rs.iter().map(|r| r.kind).collect::<Vec<_>>()
            != [
                record_kind::GOBJ_HEADER,
                record_kind::GOBJ_PARENTS,
                record_kind::TABLE_LAYOUT,
                record_kind::GOBJ_LABEL_STYLE,
                record_kind::GOBJ_END,
            ]
            || rs[1].end - rs[1].payload != 12
            || rs[2].end - rs[2].payload < 100
        {
            return Err("Unsupported two-column table layout".into());
        }
        let rows = u16::from_le_bytes(
            bytes[rs[2].payload + 16..rs[2].payload + 18]
                .try_into()
                .unwrap(),
        ) as usize;
        let rows = rows.checked_sub(2).ok_or("Invalid pair table row count")?;
        if !(1..=256).contains(&rows) {
            return Err("Unsupported pair table row count".into());
        }
        let sources = [
            u32::from_le_bytes(
                bytes[rs[1].payload + 4..rs[1].payload + 8]
                    .try_into()
                    .unwrap(),
            ),
            u32::from_le_bytes(
                bytes[rs[1].payload + 8..rs[1].payload + 12]
                    .try_into()
                    .unwrap(),
            ),
        ];
        let layout = &bytes[rs[2].payload..rs[2].end];
        let values = pair_table_values(layout, rows).ok_or("Invalid pair table rows")?;
        let anchor = (
            i16::from_le_bytes(layout[12..14].try_into().unwrap()),
            i16::from_le_bytes(layout[14..16].try_into().unwrap()),
        );
        let template = canonical_pair_table(&values, anchor, sources)?;
        let template_records = records(&template, 0)?;
        if bytes.len() != template.len()
            || rs[2].end - rs[2].payload != template_records[2].end - template_records[2].payload
        {
            return Err("Unsupported two-column table length".into());
        }
        let padding = template_records[2].end
            - template_records[2].payload
            - (72
                + values
                    .iter()
                    .map(|[x, y]| {
                        4 + table_value_text(*x).unwrap().len()
                            + 3
                            + table_value_text(*y).unwrap().len()
                    })
                    .sum::<usize>());
        for (i, (actual, expected)) in bytes.iter().zip(&template).enumerate() {
            let mutable = i == 10
                || (rs[2].payload + 12..rs[2].payload + 16).contains(&i)
                || (rs[2].end - padding..rs[2].end).contains(&i);
            if !mutable && actual != expected {
                return Err("Unsupported two-column table variant".into());
            }
        }
        Ok(Self {
            bytes: bytes.to_vec(),
        })
    }

    /// Parse a native multi-source snapshot table while retaining its rich
    /// headers, cached rows, caption metadata, and alignment bytes verbatim.
    pub fn parse_general(bytes: &[u8]) -> Result<Self, String> {
        let rs = records(bytes, 0)?;
        let kinds = rs.iter().map(|record| record.kind).collect::<Vec<_>>();
        if !matches!(
            kinds.as_slice(),
            [
                record_kind::GOBJ_HEADER,
                record_kind::GOBJ_PARENTS,
                record_kind::TABLE_LAYOUT,
                record_kind::GOBJ_LABEL_STYLE,
                record_kind::GOBJ_END
            ] | [
                record_kind::GOBJ_HEADER,
                record_kind::GOBJ_PARENTS,
                record_kind::TABLE_LAYOUT,
                record_kind::GOBJ_LABEL,
                record_kind::GOBJ_LABEL_STYLE,
                record_kind::GOBJ_END
            ]
        ) {
            return Err("Unsupported general table record sequence".into());
        }
        let header = &bytes[rs[0].payload..rs[0].end];
        if header.len() != 28
            || header[..2] != [91, 0]
            || header[2] & !3 != 0
            || header[3..10] != [0, 0, 0, 17, 0, 83, 0]
        {
            return Err("Unsupported general table header".into());
        }
        let references = &bytes[rs[1].payload..rs[1].end];
        let count = references
            .get(..4)
            .map(|field| u32::from_le_bytes(field.try_into().unwrap()) as usize)
            .ok_or("Missing general table source count")?;
        if !(2..=256).contains(&count)
            || references.len() != 4 + count * 4
            || references[4..]
                .chunks_exact(4)
                .any(|field| field == [0, 0, 0, 0])
        {
            return Err("Invalid general table sources".into());
        }
        let layout_record = rs
            .iter()
            .find(|record| record.kind == record_kind::TABLE_LAYOUT)
            .unwrap();
        let layout = &bytes[layout_record.payload..layout_record.end];
        if general_table_cells(layout, count).is_none() {
            return Err("Invalid general table layout".into());
        }
        if let Some(label) = rs
            .iter()
            .find(|record| record.kind == record_kind::GOBJ_LABEL)
        {
            crate::text_records::LabelAux::parse(&bytes[label.payload..label.end])?;
        }
        let font = rs
            .iter()
            .find(|record| record.kind == record_kind::GOBJ_LABEL_STYLE)
            .unwrap();
        if font.end - font.payload != 2 || rs.last().unwrap().end != rs.last().unwrap().payload {
            return Err("Invalid general table presentation".into());
        }
        Ok(Self {
            bytes: bytes.to_vec(),
        })
    }

    pub fn general_source_ids(&self) -> Option<Vec<u32>> {
        let rs = records(&self.bytes, 0).ok()?;
        let references = rs
            .iter()
            .find(|record| record.kind == record_kind::GOBJ_PARENTS)?;
        let payload = &self.bytes[references.payload..references.end];
        let count = u32::from_le_bytes(payload.get(..4)?.try_into().ok()?) as usize;
        (count >= 2 && payload.len() == 4 + count * 4).then(|| {
            payload[4..]
                .chunks_exact(4)
                .map(|field| u32::from_le_bytes(field.try_into().unwrap()))
                .collect()
        })
    }

    pub fn general_cells(&self) -> Option<Vec<Vec<String>>> {
        let sources = self.general_source_ids()?;
        let rs = records(&self.bytes, 0).ok()?;
        let layout = rs
            .iter()
            .find(|record| record.kind == record_kind::TABLE_LAYOUT)?;
        general_table_cells(&self.bytes[layout.payload..layout.end], sources.len())
    }

    pub fn remap_general_sources(&self, ids: &[usize]) -> Result<Self, String> {
        let mut group = self.clone();
        let rs = records(&group.bytes, 0)?;
        let references = rs
            .iter()
            .find(|record| record.kind == record_kind::GOBJ_PARENTS)
            .ok_or("Missing general table sources")?;
        let count = u32::from_le_bytes(
            group.bytes[references.payload..references.payload + 4]
                .try_into()
                .unwrap(),
        ) as usize;
        if count < 2 || references.end - references.payload != 4 + count * 4 {
            return Err("Invalid general table sources".into());
        }
        for index in 0..count {
            let at = references.payload + 4 + index * 4;
            let old = u32::from_le_bytes(group.bytes[at..at + 4].try_into().unwrap()) as usize;
            let new = ids
                .get(old)
                .copied()
                .filter(|id| *id != 0)
                .ok_or("General table source was deleted")?;
            group.bytes[at..at + 4].copy_from_slice(
                &u32::try_from(new)
                    .map_err(|_| "Too many general table sources")?
                    .to_le_bytes(),
            );
        }
        Self::parse_general(&group.bytes)
    }

    pub fn pair_source_ids(&self) -> Option<[u32; 2]> {
        let rs = records(&self.bytes, 0).ok()?;
        (rs[1].end - rs[1].payload == 12).then(|| {
            [
                u32::from_le_bytes(
                    self.bytes[rs[1].payload + 4..rs[1].payload + 8]
                        .try_into()
                        .unwrap(),
                ),
                u32::from_le_bytes(
                    self.bytes[rs[1].payload + 8..rs[1].payload + 12]
                        .try_into()
                        .unwrap(),
                ),
            ]
        })
    }

    pub fn pair_values(&self) -> Option<Vec<[f64; 2]>> {
        self.pair_source_ids()?;
        let rs = records(&self.bytes, 0).ok()?;
        pair_table_values(&self.bytes[rs[2].payload..rs[2].end], self.rows())
    }

    pub fn set_pair_row_value(&mut self, row: usize, value: f64) -> Result<(), String> {
        let mut values = self
            .pair_values()
            .and_then(|values| values.get(row).copied())
            .ok_or("Invalid pair table row")?;
        values[0] = value;
        self.set_pair_row_values(row, values)
    }

    pub fn set_pair_row_values(&mut self, row: usize, values: [f64; 2]) -> Result<(), String> {
        let mut all = self.pair_values().ok_or("Invalid pair table")?;
        *all.get_mut(row).ok_or("Invalid pair table row")? = values;
        let mut changed = canonical_pair_table(
            &all,
            self.anchor(),
            self.pair_source_ids().ok_or("Invalid pair table sources")?,
        )?;
        changed[10] = self.bytes[10];
        let old_records = records(&self.bytes, 0)?;
        let new_records = records(&changed, 0)?;
        let old_layout = &self.bytes[old_records[2].payload..old_records[2].end];
        let text_end = |rows: &[[f64; 2]]| -> Result<usize, String> {
            rows.iter().try_fold(72, |end, [x, y]| {
                Ok(end + 4 + table_value_text(*x)?.len() + 3 + table_value_text(*y)?.len())
            })
        };
        let old_text_end = text_end(&self.pair_values().ok_or("Invalid pair table")?)?;
        let new_text_end = text_end(&all)?;
        let old_padding = &old_layout[old_text_end..];
        let new_padding = new_records[2].end - new_records[2].payload - new_text_end;
        // Alignment bytes retain their native spelling when the row widths
        // are unchanged. Different row widths require fresh alignment.
        if old_padding.len() == new_padding {
            changed[new_records[2].end - new_padding..new_records[2].end]
                .copy_from_slice(old_padding);
        }
        *self = Self::parse_pair(&changed)?;
        Ok(())
    }

    pub fn set_last_pair_value(&mut self, value: f64) -> Result<(), String> {
        self.set_pair_row_value(self.rows() - 1, value)
    }

    pub fn set_last_pair_axis_value(&mut self, axis: usize, value: f64) -> Result<(), String> {
        if axis > 1 {
            return Err("Invalid pair table column".into());
        }
        let row = self.rows() - 1;
        let mut values = self
            .pair_values()
            .and_then(|values| values.get(row).copied())
            .ok_or("Invalid pair table row")?;
        values[axis] = value;
        self.set_pair_row_values(row, values)
    }

    pub fn for_source(source: u32, anchor: (i16, i16)) -> Result<Self, String> {
        Self::for_source_value(source, anchor, 1.0)
    }

    pub fn for_source_value(source: u32, anchor: (i16, i16), value: f64) -> Result<Self, String> {
        Ok(Self {
            bytes: canonical_table_values(source, anchor, &[value])?,
        })
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let rs = records(bytes, 0)?;
        if rs.iter().map(|r| r.kind).collect::<Vec<_>>()
            != [
                record_kind::GOBJ_HEADER,
                record_kind::GOBJ_PARENTS,
                record_kind::TABLE_LAYOUT,
                record_kind::GOBJ_LABEL_STYLE,
                record_kind::GOBJ_END,
            ]
        {
            return Err("Unsupported table record sequence".into());
        }
        if rs[1].data_end - rs[1].payload != 8 || rs[2].data_end - rs[2].payload < 28 {
            return Err("Unsupported table payload length".into());
        }
        let source = u32::from_le_bytes(
            bytes[rs[1].payload + 4..rs[1].payload + 8]
                .try_into()
                .unwrap(),
        );
        let at = rs[2].payload;
        let anchor = (
            i16::from_le_bytes(bytes[at + 12..at + 14].try_into().unwrap()),
            i16::from_le_bytes(bytes[at + 14..at + 16].try_into().unwrap()),
        );
        let row_count = u16::from_le_bytes(bytes[at + 16..at + 18].try_into().unwrap()) as usize;
        let rows = row_count.checked_sub(2).ok_or("Invalid table row count")?;
        if bytes.len() <= 10 {
            return Err("Truncated table header".into());
        }
        let mut normalized = bytes.to_vec();
        normalized[10] &= !1;
        let layout = &bytes[rs[2].payload..rs[2].data_end];
        if u32::from_le_bytes(layout[4..8].try_into().unwrap()) as usize == layout.len()
            && let Some((name, values)) = named_table_parts(layout)
            && rows == values.len()
            && normalized
                == canonical_named_table(
                    source,
                    &name,
                    &values,
                    anchor,
                    u16::from_le_bytes(
                        bytes[rs[3].payload..rs[3].end]
                            .try_into()
                            .map_err(|_| "Invalid table font reference")?,
                    ),
                )?
        {
            return Ok(Self {
                bytes: bytes.to_vec(),
            });
        }
        if u32::from_le_bytes(layout[4..8].try_into().unwrap()) as usize == layout.len()
            && let Some((name, values)) = indexed_table_parts(layout)
            && rows == values.len()
            && normalized
                == canonical_indexed_table(
                    source,
                    &name,
                    &values,
                    anchor,
                    u16::from_le_bytes(
                        bytes[rs[3].payload..rs[3].end]
                            .try_into()
                            .map_err(|_| "Invalid table font reference")?,
                    ),
                )?
        {
            return Ok(Self {
                bytes: bytes.to_vec(),
            });
        }
        // A two-row table saved after Plot Points has an observed `t` in
        // the penultimate padding byte of 0x090d. It is outside the row text.
        if rows == 2 && normalized[rs[2].end - 2] == b't' && normalized[rs[2].end - 1] == 0 {
            normalized[rs[2].end - 2] = 0;
        }
        let values = default_table_values(layout, rows).ok_or("Invalid default table rows")?;
        if normalized != canonical_table_values(source, anchor, &values)? {
            return Err("Unsupported one-column table variant".into());
        }
        Ok(Self {
            bytes: bytes.to_vec(),
        })
    }

    pub fn named_label_values(&self) -> Option<(String, Vec<String>)> {
        let rs = records(&self.bytes, 0).ok()?;
        let layout = &self.bytes[rs[2].payload..rs[2].end];
        // Legacy t[1] tables have fixed two-decimal rows and a specific font
        // reference. Preserve that API only for the complete observed layout;
        // newly generated t[1] captions can have other precisions and fonts.
        if let Some(values) = default_table_values(layout, self.rows()) {
            let mut normalized = self.bytes.clone();
            normalized[10] &= !1;
            if self.rows() == 2 && normalized[rs[2].end - 2..rs[2].end] == [b't', 0] {
                normalized[rs[2].end - 2] = 0;
            }
            if canonical_table_values(self.source_id(), self.anchor(), &values)
                .ok()
                .as_deref()
                == Some(normalized.as_slice())
            {
                return None;
            }
        }
        named_table_parts(layout).or_else(|| indexed_table_parts(layout))
    }

    pub fn named_label_value(&self) -> Option<(String, String)> {
        let (name, values) = self.named_label_values()?;
        Some((name, values.into_iter().next()?))
    }

    pub fn default_values(&self) -> Option<Vec<f64>> {
        if self.named_label_values().is_some() {
            return None;
        }
        let rs = records(&self.bytes, 0).ok()?;
        default_table_values(&self.bytes[rs[2].payload..rs[2].end], self.rows())
    }

    pub fn set_last_default_value(&mut self, value: f64) -> Result<(), String> {
        let mut values = self
            .default_values()
            .ok_or("Not a default parameter table")?;
        *values.last_mut().ok_or("Table has no rows")? = value;
        let old_records = records(&self.bytes, 0)?;
        let marker =
            self.rows() == 2 && self.bytes[old_records[2].end - 2..old_records[2].end] == [b't', 0];
        let mut changed = canonical_table_values(self.source_id(), self.anchor(), &values)?;
        changed[10] = self.bytes[10];
        if marker {
            let new_records = records(&changed, 0)?;
            let end = new_records[2].end;
            if changed[end - 2..end] != [0, 0] {
                return Err("Table edit cannot preserve native padding".into());
            }
            changed[end - 2] = b't';
        }
        *self = Self::parse(&changed)?;
        Ok(())
    }

    pub fn add_named_snapshot(&mut self, value: &str) -> Result<(), String> {
        let (name, mut values) = self.named_label_values().ok_or("Not a named table")?;
        *values.last_mut().ok_or("Table has no rows")? = value.to_owned();
        values.push(value.to_owned());
        self.replace_named_rows(&name, &values)?;
        Ok(())
    }

    fn replace_named_rows(&mut self, name: &str, values: &[String]) -> Result<(), String> {
        let rs = records(&self.bytes, 0)?;
        let indexed = indexed_table_parts(&self.bytes[rs[2].payload..rs[2].end]).is_some();
        let mut bytes = if indexed {
            canonical_indexed_table(
                self.source_id(),
                name,
                values,
                self.anchor(),
                u16::from_le_bytes(
                    self.bytes[rs[3].payload..rs[3].end]
                        .try_into()
                        .map_err(|_| "Invalid table font reference")?,
                ),
            )?
        } else {
            canonical_named_table(
                self.source_id(),
                name,
                values,
                self.anchor(),
                u16::from_le_bytes(
                    self.bytes[rs[3].payload..rs[3].end]
                        .try_into()
                        .map_err(|_| "Invalid table font reference")?,
                ),
            )?
        };
        bytes[10] = self.bytes[10];
        *self = Self::parse(&bytes)?;
        Ok(())
    }

    pub fn rows(&self) -> usize {
        let rs = records(&self.bytes, 0).unwrap();
        u16::from_le_bytes(
            self.bytes[rs[2].payload + 16..rs[2].payload + 18]
                .try_into()
                .unwrap(),
        ) as usize
            - 2
    }

    pub fn add_default_snapshot(&mut self) -> Result<(), String> {
        let mut values = self
            .default_values()
            .ok_or("Not a default parameter table")?;
        values.push(*values.last().ok_or("Table has no rows")?);
        self.bytes = canonical_table_values(self.source_id(), self.anchor(), &values)?;
        Ok(())
    }

    pub fn remove_last_snapshot(&mut self) -> Result<(), String> {
        if let Some((name, mut values)) = self.named_label_values() {
            if values.len() <= 1 {
                return Err("Table has only one row".into());
            }
            values.pop();
            self.replace_named_rows(&name, &values)?;
            return Ok(());
        }
        let mut values = self
            .default_values()
            .ok_or("Not a default parameter table")?;
        if values.len() <= 1 {
            return Err("Table has only one row".into());
        }
        let live = values.pop().unwrap();
        *values.last_mut().unwrap() = live;
        self.bytes = canonical_table_values(self.source_id(), self.anchor(), &values)?;
        Ok(())
    }

    pub fn source_id(&self) -> u32 {
        let rs = records(&self.bytes, 0).unwrap();
        u32::from_le_bytes(
            self.bytes[rs[1].payload + 4..rs[1].payload + 8]
                .try_into()
                .unwrap(),
        )
    }

    pub fn remap_sources(&self, ids: &[usize]) -> Result<Self, String> {
        let mut group = self.clone();
        let rs = records(&group.bytes, 0)?;
        let references = rs.get(1).ok_or("Missing table references")?;
        if references.kind != record_kind::GOBJ_PARENTS {
            return Err("Missing table source references".into());
        }
        let count = match references.end - references.payload {
            8 => 1,
            12 => 2,
            _ => return Err("Unsupported table source count".into()),
        };
        for index in 0..count {
            let at = references.payload + 4 + index * 4;
            let old = u32::from_le_bytes(group.bytes[at..at + 4].try_into().unwrap()) as usize;
            let new = ids
                .get(old)
                .copied()
                .filter(|id| *id != 0)
                .ok_or("Table source was deleted")?;
            group.bytes[at..at + 4].copy_from_slice(
                &u32::try_from(new)
                    .map_err(|_| "Too many table sources")?
                    .to_le_bytes(),
            );
        }
        if count == 1 {
            Self::parse(&group.bytes)?;
        } else {
            Self::parse_pair(&group.bytes)?;
        }
        Ok(group)
    }

    pub fn anchor(&self) -> (i16, i16) {
        let rs = records(&self.bytes, 0).unwrap();
        let at = rs
            .iter()
            .find(|record| record.kind == record_kind::TABLE_LAYOUT)
            .unwrap()
            .payload
            + 12;
        (
            i16::from_le_bytes(self.bytes[at..at + 2].try_into().unwrap()),
            i16::from_le_bytes(self.bytes[at + 2..at + 4].try_into().unwrap()),
        )
    }

    pub fn set_anchor(&mut self, anchor: (i16, i16)) {
        let rs = records(&self.bytes, 0).unwrap();
        let at = rs
            .iter()
            .find(|record| record.kind == record_kind::TABLE_LAYOUT)
            .unwrap()
            .payload
            + 12;
        self.bytes[at..at + 2].copy_from_slice(&anchor.0.to_le_bytes());
        self.bytes[at + 2..at + 4].copy_from_slice(&anchor.1.to_le_bytes());
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// Append a one-row table to the original single default t[1]=1.00 parameter.
/// The source value and name are verified so the table's cached row is accurate.
pub fn append_default_parameter_table(
    document: &[u8],
    anchor: (i16, i16),
) -> Result<Vec<u8>, String> {
    if document.get(..4) != Some(b"GSP4") {
        return Err("Expected GSP4".into());
    }
    let rs = records(document, 4)?;
    let base = records(DEFAULT_PARAMETER, 4)?;
    let preamble = rs
        .iter()
        .find(|r| r.kind == record_kind::PAGE_START)
        .ok_or("Missing page preamble")?;
    if rs
        .iter()
        .filter(|r| r.kind == record_kind::PAGE_START)
        .count()
        != 1
        || rs
            .iter()
            .filter(|r| r.kind == record_kind::GOBJ_HEADER)
            .count()
            != 1
        || document.get(preamble.payload + 24..preamble.payload + 28) != Some(&1_u32.to_le_bytes())
    {
        return Err("Expected one-page one-parameter document".into());
    }
    let start = rs
        .iter()
        .position(|r| r.kind == record_kind::GOBJ_HEADER)
        .unwrap();
    let end = rs[start..]
        .iter()
        .position(|r| r.kind == record_kind::GOBJ_END)
        .map(|n| start + n)
        .ok_or("Unterminated parameter")?;
    let param = &rs[start..=end];
    if param.iter().map(|r| r.kind).collect::<Vec<_>>()
        != [
            record_kind::GOBJ_HEADER,
            record_kind::CALCULATION_PAYLOAD,
            record_kind::GOBJ_LABEL,
            record_kind::GOBJ_LABEL_STYLE,
            record_kind::NUMBER_BOX,
            record_kind::GOBJ_END,
        ]
    {
        return Err("Unsupported parameter layout".into());
    }
    let baseline_start = base
        .iter()
        .position(|r| r.kind == record_kind::GOBJ_HEADER)
        .unwrap();
    let baseline = &base[baseline_start..baseline_start + param.len()];
    let actual = &document[param[1].payload..param[1].end];
    let expected = &DEFAULT_PARAMETER[baseline[1].payload..baseline[1].end];
    if actual.len() != expected.len()
        || actual
            .iter()
            .zip(expected)
            .enumerate()
            .any(|(i, (a, b))| !matches!(i, 22 | 23 | 30 | 31) && a != b)
        || document.get(param[2].payload + 22..param[2].payload + 28) != Some(&b"\x04\0t[1]"[..])
    {
        return Err("Only the original t[1] = 1.00 parameter is supported".into());
    }
    let selection = rs
        .iter()
        .find(|r| r.kind == record_kind::LAST_MOVED_OBJECT && r.start > param[5].start)
        .ok_or("Missing parameter selection record")?;
    if selection.end - selection.payload != 4
        || document[selection.payload..selection.end] != 1_u32.to_le_bytes()
    {
        return Err("Unsupported selection record".into());
    }
    let mut table = TableGroup::default_snapshot();
    table.set_anchor(anchor);
    let mut output = document.to_vec();
    output[preamble.payload + 24..preamble.payload + 28].copy_from_slice(&2_u32.to_le_bytes());
    output[selection.payload..selection.end].copy_from_slice(&2_u32.to_le_bytes());
    output.splice(
        selection.start..selection.start,
        table.as_bytes().iter().copied(),
    );
    records(&output, 4)?;
    Ok(output)
}
