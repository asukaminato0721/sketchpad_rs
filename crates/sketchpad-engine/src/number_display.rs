//! Display formatting for numeric parameters, calculations, and value tables.

use crate::document::{Document, Kind};

pub fn display_parameter_indices(text: &str) -> String {
    let mut output = String::new();
    let mut remaining = text;
    while let Some(start) = remaining.find("t[") {
        output.push_str(&remaining[..start]);
        let suffix = &remaining[start + 2..];
        if let Some(end) = suffix.find(']')
            && !suffix[..end].is_empty()
            && suffix[..end].bytes().all(|digit| digit.is_ascii_digit())
        {
            output.push('t');
            for digit in suffix[..end].bytes() {
                output.push(
                    ['₀', '₁', '₂', '₃', '₄', '₅', '₆', '₇', '₈', '₉'][usize::from(digit - b'0')],
                );
            }
            remaining = &suffix[end + 1..];
        } else {
            output.push_str("t[");
            remaining = suffix;
        }
    }
    output.push_str(remaining);
    output
}

pub fn number_lines(kind: &Kind) -> Option<((i16, i16), Vec<String>)> {
    match kind {
        Kind::Parameter(group) => Some((
            group.anchor(),
            vec![if group.display_mode() == 1 {
                group.value_text()
            } else {
                format!(
                    "{} = {}",
                    display_parameter_indices(&if group.display_mode() == 0 {
                        group.literal_definition()
                    } else {
                        group.name().to_owned()
                    }),
                    group.value_text()
                )
            }],
        )),
        Kind::Calculation(group) => Some((
            group.anchor(),
            vec![format!("{} = {}", group.expression(), group.value_text())],
        )),
        Kind::ValueTable(_, group) => {
            if let Some((name, values)) = group.named_label_values() {
                let mut lines = vec![display_parameter_indices(&name)];
                lines.extend(values);
                return Some((group.anchor(), lines));
            }
            let mut lines = vec!["t₁".into()];
            lines.extend(
                group
                    .default_values()?
                    .into_iter()
                    .map(|value| format!("{value:.2}")),
            );
            Some((group.anchor(), lines))
        }
        Kind::ValueTablePair(_, _, group) => {
            let mut lines = vec!["t₂       t₁".into()];
            lines.extend(
                group
                    .pair_values()?
                    .into_iter()
                    .map(|[x, y]| format!("{x:.2}    {y:.2}")),
            );
            Some((group.anchor(), lines))
        }
        Kind::DataTable(_, group) => {
            let rows = group.general_cells()?;
            let lines = table_lines(rows)?;
            Some((group.anchor(), lines))
        }
        _ => None,
    }
}

fn table_lines(rows: Vec<Vec<String>>) -> Option<Vec<String>> {
    let columns = rows.first()?.len();
    let widths = (0..columns)
        .map(|column| {
            rows.iter()
                .filter_map(|row| row.get(column))
                .map(|cell| cell.chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect::<Vec<_>>();
    let lines = rows
        .into_iter()
        .map(|row| {
            row.into_iter()
                .enumerate()
                .map(|(column, cell)| {
                    if column + 1 == columns {
                        cell
                    } else {
                        format!("{cell:>width$}", width = widths[column])
                    }
                })
                .collect::<Vec<_>>()
                .join("  ")
        })
        .collect();
    Some(lines)
}

pub fn number_lines_for_object(doc: &Document, id: usize) -> Option<((i16, i16), Vec<String>)> {
    let object = doc.objects().get(id.checked_sub(1)?)?;
    if let Kind::DataTable(_, group) = &object.kind {
        return Some((group.anchor(), table_lines(doc.data_table_cells(id)?)?));
    }
    if matches!(object.kind, Kind::IterationValues(..)) {
        let rows = doc.iteration_value_table(id)?;
        let columns = rows.first()?.len();
        let widths = (0..columns)
            .map(|column| {
                rows.iter()
                    .filter_map(|row| row.get(column))
                    .map(|cell| display_parameter_indices(cell).chars().count())
                    .max()
                    .unwrap_or(0)
            })
            .collect::<Vec<_>>();
        let lines = rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .enumerate()
                    .map(|(column, cell)| {
                        let cell = display_parameter_indices(&cell);
                        if column + 1 == columns {
                            cell
                        } else {
                            format!("{cell:>width$}", width = widths[column])
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("  ")
            })
            .collect();
        return Some((object.measurement_anchor?, lines));
    }
    if let Kind::Parameter(group) = &object.kind {
        if group.display_mode() == 1 {
            return Some((group.anchor(), vec![group.value_text()]));
        }
        let name = doc.parameter_display_name(id)?;
        let name = display_parameter_indices(&name);
        return Some((
            group.anchor(),
            vec![format!("{name} = {}", group.value_text())],
        ));
    }
    if let Kind::Calculation(group) = &object.kind
        && group.is_native_radian_angle()
        && group.display_mode() == 3
        && let Some(name) = object
            .label
            .as_ref()
            .and_then(|label| label.name_utf8().ok())
            .filter(|name| !name.is_empty())
    {
        return Some((
            group.anchor(),
            vec![format!("{name} = {}", group.value_text())],
        ));
    }
    if let Kind::LengthPairCalculation(_, _, group) = &object.kind {
        let value = doc.length_pair_calculation_value(id).map_or_else(
            || "undefined".into(),
            |value| crate::table_records::format_numeric_value(value, group.precision()),
        );
        let unit = match group.length_power() {
            1 => " cm",
            2 => " cm²",
            _ => "",
        };
        return Some((
            group.anchor(),
            vec![format!(
                "{} = {value}{unit}",
                doc.length_measurement_name(id)?
            )],
        ));
    }
    if let Kind::MeasuredCalculation(source, group) = &object.kind {
        let value = crate::table_records::format_numeric_value(
            doc.measured_calculation_cm(id)?,
            group.precision(),
        );
        let name = doc
            .length_measurement_name(*source)
            .unwrap_or_else(|| "Length".into());
        return Some((
            group.anchor(),
            vec![format!(
                "{name} {} {} = {value} cm",
                if group.divides() { "÷" } else { "·" },
                group.factor()
            )],
        ));
    }
    if let Kind::ParameterCalculation(_, group) = &object.kind {
        if group.caption_suppressed() {
            return None;
        }
        let value = doc
            .parameter_calculation_display_value(id)
            .map_or_else(|| "undefined".into(), |value| group.value_text(value));
        let name = object
            .label
            .as_ref()
            .and_then(|label| label.name_utf8().ok())
            .filter(|name| !name.is_empty());
        let caption = match (group.display_mode(), name) {
            (1 | 3, Some(name)) => format!("{name} = {value}"),
            (1, None) => value,
            _ => {
                let expression = doc.parameter_calculation_expression(id)?;
                let expression = display_parameter_indices(&expression);
                format!("{expression} = {value}")
            }
        };
        return Some((group.anchor(), vec![caption]));
    } else if let Kind::ValueTable(source, group) = &object.kind
        && let Some((name, mut values)) = group.named_label_values()
    {
        if let Some(Kind::Parameter(parameter)) = doc
            .objects()
            .get(source.checked_sub(1)?)
            .map(|object| &object.kind)
            && let Some(last) = values.last_mut()
        {
            *last = crate::table_records::named_table_value_text(
                parameter.value(),
                parameter.precision(),
            )
            .ok()?;
        }
        let mut lines = vec![display_parameter_indices(&name)];
        lines.extend(values);
        return Some((group.anchor(), lines));
    }
    number_lines(&object.kind)
}
