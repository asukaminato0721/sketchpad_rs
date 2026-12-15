use crate::read;
use sketchpad_rs::action_records::{
    AnimationDirection, AnimationSettings, MovementSpeed, ParameterAnimationSettings,
    PresentationMode, ScrollPlacement,
};
use sketchpad_rs::coordinate_measure_records::CoordinateMeasureKind;
use sketchpad_rs::document::colorized::{ColorBinding, ColorRangeBehavior};
use sketchpad_rs::document::{
    Clipboard, Document, IterationDepth, Kind, LineMode, Point, SampledImageDistortion,
    TextStyleCommand,
};
use sketchpad_rs::function_records::PlotPresentation;
use sketchpad_rs::graph::GridForm;
use sketchpad_rs::plot_points_records::PlotPointsMode;
use sketchpad_rs::style_records::{LinePattern, LineWidth, PointStyle, RgbColor};
use sketchpad_rs::value_equation_records::ValueEquationKind;
use std::str::FromStr;
use std::{env, fs, path::Path};

const DEFAULT_ORIGIN: Point = Point { x: 199., y: 125. };
const PX_PER_CM: f64 = 37.79527559055118;

fn parse_val<T: FromStr>(text: &str, message: &str) -> Result<T, String> {
    text.parse().map_err(|_| message.into())
}

fn parse_ids(rest: &str, message: &str) -> Result<Vec<usize>, String> {
    rest.split_whitespace()
        .map(|part| parse_val(part, message))
        .collect()
}

fn parse_csv_ids(text: &str, message: &str) -> Result<Vec<usize>, String> {
    text.split(',')
        .map(|part| parse_val(part, message))
        .collect()
}

fn parse_n_ids<const N: usize>(
    rest: &str,
    expected: &str,
    message: &str,
) -> Result<[usize; N], String> {
    let ids = parse_ids(rest, message)?;
    ids.try_into().map_err(|_| expected.into())
}

fn parse_id_f64_f64(rest: &str, expected: &str) -> Result<(usize, f64, f64), String> {
    let parts: Vec<_> = rest.split_whitespace().collect();
    let [id, a, b] = parts.as_slice() else {
        return Err(expected.into());
    };
    Ok((
        parse_val(id, "invalid object ID")?,
        parse_val(a, "invalid first number")?,
        parse_val(b, "invalid second number")?,
    ))
}

fn parse_on_off(text: &str, expected: &str) -> Result<bool, String> {
    match text {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err(expected.into()),
    }
}

fn parse_page_index(text: &str, err: &str) -> Result<usize, String> {
    let page: usize = parse_val(text, err)?;
    page.checked_sub(1)
        .ok_or_else(|| "page numbers start at 1".into())
}

fn parse_animation_direction(text: &str) -> Result<AnimationDirection, String> {
    match text {
        "forward" => Ok(AnimationDirection::Forward),
        "backward" => Ok(AnimationDirection::Backward),
        "bidirectional" => Ok(AnimationDirection::Bidirectional),
        "random" => Ok(AnimationDirection::Random),
        _ => Err("invalid animation direction".into()),
    }
}

fn parse_travel_once(text: &str) -> Result<bool, String> {
    match text {
        "once" => Ok(true),
        "repeat" => Ok(false),
        _ => Err("expected once or repeat".into()),
    }
}

fn parse_animation_spec(
    document: &Document,
    parts: &[&str],
) -> Result<(usize, AnimationSettings), String> {
    let target: usize = parse_val(parts[0], "invalid animation target")?;
    let mut settings = document
        .animation_button_default_settings(target)
        .ok_or("invalid animation target")?;
    if let Some(direction) = parts.get(1) {
        settings.direction = parse_animation_direction(direction)?;
    }
    if let Some(speed) = parts.get(2) {
        settings.speed = parse_val(speed, "invalid animation speed")?;
    }
    if let Some(travel) = parts.get(3) {
        settings.once = parse_travel_once(travel)?;
    }
    Ok((target, settings))
}

fn parse_text_style_command(flag: &str) -> Result<TextStyleCommand, String> {
    match flag {
        "bold" => Ok(TextStyleCommand::Bold),
        "italic" => Ok(TextStyleCommand::Italic),
        "underline" => Ok(TextStyleCommand::Underline),
        "larger" => Ok(TextStyleCommand::IncreaseSize),
        "smaller" => Ok(TextStyleCommand::DecreaseSize),
        _ => Err("expected bold, italic, underline, larger, or smaller".into()),
    }
}

fn active_or_default_frame(document: &mut Document) -> Result<usize, String> {
    match document.active_coordinate_system() {
        Some(frame) => Ok(frame),
        None => document.add_default_coordinate_system(DEFAULT_ORIGIN),
    }
}

fn kind_at(document: &Document, id: usize) -> Option<&Kind> {
    document
        .objects()
        .get(id.saturating_sub(1))
        .map(|object| &object.kind)
}

fn select_single(document: &mut Document, id: usize) {
    document.selected.clear();
    document.selected.insert(id);
}

fn two_ids(rest: &str) -> Result<(usize, usize), String> {
    let [first, second] = parse_n_ids(rest, "expected two object IDs", "invalid object ID")?;
    Ok((first, second))
}

fn number_anchor(rest: &str) -> Result<(i16, i16), String> {
    let parts = rest.split_whitespace().collect::<Vec<_>>();
    let [x, y] = parts.as_slice() else {
        return Err("expected x y".into());
    };
    Ok((parse_val(x, "invalid x")?, parse_val(y, "invalid y")?))
}

pub(crate) fn replay(path: &str) -> Result<(), String> {
    let source = fs::read_to_string(path).map_err(|error| format!("{path}: {error}"))?;
    let mut document = Document::new();
    let mut clipboard: Option<Clipboard> = None;
    for (index, line) in source
        .lines()
        .enumerate()
        .map(|(index, raw)| (index, raw.trim()))
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'))
    {
        if index >= 10_000 {
            return Err("replay is limited to 10,000 lines".into());
        }
        let (command, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let rest = rest.trim();
        let result = (|| -> Result<(), String> {
            match command {
                "new" if rest.is_empty() => document = Document::new(),
                "parameter" => {
                    let id = document.add_default_parameter(number_anchor(rest)?)?;
                    println!("line {}: parameter -> object {id}", index + 1);
                }
                "named_parameter" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [name, value, x, y] = parts.as_slice() else {
                        return Err("expected named_parameter NAME VALUE X Y".into());
                    };
                    let value: f64 = value.parse().map_err(|_| "invalid parameter value")?;
                    let anchor = number_anchor(&format!("{x} {y}"))?;
                    let id = document.add_named_parameter(name, value, anchor)?;
                    println!("line {}: named_parameter -> object {id}", index + 1);
                }
                "parameter2_value" => {
                    let value: u16 = rest.parse().map_err(|_| "invalid second parameter value")?;
                    document.set_parameter_value(2, f64::from(value))?;
                }
                "parameter_value" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [id, value] = parts.as_slice() else {
                        return Err("expected parameter_value ID VALUE".into());
                    };
                    let id: usize = id.parse().map_err(|_| "invalid parameter ID")?;
                    let value: f64 = value.parse().map_err(|_| "invalid parameter value")?;
                    document.set_parameter_value(id, value)?;
                }
                "calculate_2_plus_3" => {
                    let id = document.add_calculation_expression("2 + 3", number_anchor(rest)?)?;
                    println!("line {}: calculate_2_plus_3 -> object {id}", index + 1);
                }
                "calculate" => {
                    let id = document.add_calculation_expression(rest, (10, 38))?;
                    println!("line {}: calculate -> object {id}", index + 1);
                }
                "calculate_at" => {
                    let parts = rest.splitn(3, ' ').collect::<Vec<_>>();
                    if parts.len() != 3 {
                        return Err("expected X Y EXPRESSION".into());
                    }
                    let x = parts[0].parse().map_err(|_| "invalid X anchor")?;
                    let y = parts[1].parse().map_err(|_| "invalid Y anchor")?;
                    let id = document.add_calculation_expression(parts[2], (x, y))?;
                    println!("line {}: calculate_at -> object {id}", index + 1);
                }
                "attach_numeric_label" => {
                    let (point, value) = two_ids(rest)?;
                    let id = document.add_point_numeric_label(point, value)?;
                    println!("line {}: attach_numeric_label -> object {id}", index + 1);
                }
                "calculate_lengths" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [first, operator, second, y] = parts.as_slice() else {
                        return Err("expected calculate_lengths FIRST +|-|*|/ SECOND Y".into());
                    };
                    let operator = match *operator {
                        "+" => 0,
                        "-" => 1,
                        "*" => 2,
                        "/" => 3,
                        _ => return Err("Use +, -, *, or / for two lengths".into()),
                    };
                    let id = document.add_length_pair_operation(
                        first.parse().map_err(|_| "Invalid first source")?,
                        second.parse().map_err(|_| "Invalid second source")?,
                        operator,
                        (10, y.parse().map_err(|_| "Invalid row")?),
                    )?;
                    println!("line {}: calculate_lengths -> object {id}", index + 1);
                }
                "calculate_length" | "divide_length" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let (source, factor, y) = match parts.as_slice() {
                        [source, factor] => (*source, *factor, 34),
                        [source, factor, y] => (
                            *source,
                            *factor,
                            y.parse::<i16>().map_err(|_| "invalid calculation row")?,
                        ),
                        _ => {
                            return Err(format!("expected {command} MEASUREMENT_ID FACTOR [Y]"));
                        }
                    };
                    let source = source.parse().map_err(|_| "invalid measurement ID")?;
                    let factor = factor
                        .parse()
                        .map_err(|_| "invalid multiplication factor")?;
                    let id = if command == "divide_length" {
                        document.add_measured_length_division(source, factor, (10, y))?
                    } else {
                        document.add_measured_length_calculation(source, factor, (10, y))?
                    };
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "measurement_precision" | "numeric_precision" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [ids, precision] = parts.as_slice() else {
                        return Err(
                            "expected measurement_precision ID,ID,... DECIMAL_PLACES".into()
                        );
                    };
                    let ids = parse_csv_ids(ids, "Invalid measurement ID")?;
                    let precision = parse_val(precision, "Invalid precision")?;
                    if command == "numeric_precision" {
                        document.set_numeric_precision(&ids, precision)?;
                    } else {
                        document.set_measurement_precision(&ids, precision)?;
                    }
                }
                "calculate_multi" => {
                    let (ids, expression) = rest
                        .split_once(' ')
                        .ok_or("expected ID,ID,... EXPRESSION")?;
                    let sources = parse_csv_ids(ids, "Invalid calculation source ID")?;
                    let id = document.add_multi_calculation(
                        &sources,
                        expression,
                        document.next_calculation_anchor(),
                    )?;
                    println!("line {}: calculate_multi -> object {id}", index + 1);
                }
                "calculate_parameter" => {
                    let Some((source, expression)) = rest.split_once(char::is_whitespace) else {
                        return Err("expected calculate_parameter SOURCE EXPRESSION".into());
                    };
                    let source = source
                        .parse()
                        .map_err(|_| "invalid calculation source ID")?;
                    let anchor = document.next_calculation_anchor();
                    let id = document.add_parameter_calculation(source, expression, anchor)?;
                    println!("line {}: calculate_parameter -> object {id}", index + 1);
                }
                "tabulate" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let source: usize = parts
                        .first()
                        .ok_or("expected tabulate SOURCE [X Y]")?
                        .parse()
                        .map_err(|_| "invalid parameter ID")?;
                    let anchor = match parts.as_slice() {
                        [_] => (10, 38),
                        [_, x, y] => number_anchor(&format!("{x} {y}"))?,
                        _ => return Err("expected tabulate SOURCE [X Y]".into()),
                    };
                    let id = document.tabulate_default_parameter(source, anchor)?;
                    println!("line {}: tabulate -> object {id}", index + 1);
                }
                "tabulate_pair" if rest.is_empty() => {
                    let id = document.tabulate_default_pair((10, 71))?;
                    println!("line {}: tabulate_pair -> object {id}", index + 1);
                }
                "table_add" | "table_remove" => {
                    let id: usize = rest.parse().map_err(|_| "invalid table ID")?;
                    document.change_table_rows(id, command == "table_add")?;
                }
                "number_move" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [id, x, y] = parts.as_slice() else {
                        return Err("expected ID x y".into());
                    };
                    document.move_number(
                        id.parse().map_err(|_| "invalid number ID")?,
                        (
                            x.parse().map_err(|_| "invalid x")?,
                            y.parse().map_err(|_| "invalid y")?,
                        ),
                    )?;
                }
                "open" if !rest.is_empty() => document = Document::open(Path::new(rest))?,
                "save" if !rest.is_empty() => {
                    document.save_to(Path::new(rest))?;
                }
                "split_point" => {
                    let id: usize = rest.parse().map_err(|_| "invalid point ID")?;
                    document.split_point(id)?;
                    println!("line {}: split_point {id}", index + 1);
                }
                "merge_points" => {
                    let (source, target) = two_ids(rest)?;
                    document.merge_points(source, target)?;
                    println!("line {}: merge_points {source} {target}", index + 1);
                }
                "custom_map" => {
                    let [seed, output, replacement] = parse_n_ids(
                        rest,
                        "expected custom_map SEED OUTPUT REPLACEMENT",
                        "invalid point ID",
                    )?;
                    let carried = document.custom_transform_carried(seed, output)?;
                    let id = document.add_mapped_element(output, seed, replacement, &carried)?;
                    println!("line {}: custom_map -> object {id}", index + 1);
                }
                "import_png" => {
                    let parts: Vec<_> = rest.split_whitespace().collect();
                    let [path, x, y] = parts.as_slice() else {
                        return Err("expected PNG path x y".into());
                    };
                    let png = read(path)?;
                    let at = Point {
                        x: parse_val(x, "invalid picture x")?,
                        y: parse_val(y, "invalid picture y")?,
                    };
                    let id = document.import_png(&png, at)?;
                    println!("line {}: import_png -> object {id}", index + 1);
                }
                "picture_function" => {
                    let source = parse_val(rest, "invalid picture ID")?;
                    let id = document.add_picture_function(source, DEFAULT_ORIGIN)?;
                    println!("line {}: picture_function -> object {id}", index + 1);
                }
                "move_image" => {
                    let (id, x, y) = parse_id_f64_f64(rest, "expected picture ID x y")?;
                    document.move_image(id, Point { x, y })?;
                }
                "length" | "circumference" | "radius" | "perimeter" | "arc_angle"
                | "arc_length" => {
                    let host: usize = parse_val(rest, "invalid object ID")?;
                    let kind = match command {
                        "length" => Kind::SegmentLength(host),
                        "circumference" => Kind::CircleCircumference(host),
                        "radius" => Kind::CircleRadius(host),
                        "perimeter" => Kind::PolygonPerimeter(host),
                        "arc_angle" => Kind::ArcAngle(host),
                        _ => Kind::ArcLength(host),
                    };
                    let id = document.add(kind);
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "distance" | "distance_to_line" => {
                    let (a, b) = two_ids(rest)?;
                    let kind = if command == "distance" {
                        Kind::PointDistance(a, b)
                    } else {
                        Kind::PointLineDistance(a, b)
                    };
                    let id = document.add(kind);
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "coordinate_system" => {
                    let values = rest.split_whitespace().collect::<Vec<_>>();
                    let origin = match values.as_slice() {
                        [] => DEFAULT_ORIGIN,
                        [x, y] => Point {
                            x: parse_val(x, "invalid origin x")?,
                            y: parse_val(y, "invalid origin y")?,
                        },
                        _ => return Err("expected optional origin x y".into()),
                    };
                    let id = document.add_default_coordinate_system(origin)?;
                    println!("line {}: coordinate_system -> object {id}", index + 1);
                }
                "coordinate_system_at_point" | "coordinate_system_from_circle" => {
                    let source = parse_val(rest, "invalid source ID")?;
                    let id = if command == "coordinate_system_at_point" {
                        document.add_coordinate_system_at_point(source)?
                    } else {
                        document.add_coordinate_system_from_circle(source)?
                    };
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "coordinate_system_from_distances" => {
                    let mut origin = None;
                    let mut distances = Vec::new();
                    for value in rest.split_whitespace() {
                        if let Some(id) = value.strip_prefix("origin=") {
                            if origin.is_some() {
                                return Err("duplicate origin".into());
                            }
                            origin = Some(parse_val(id, "invalid origin ID")?);
                        } else {
                            distances.push(parse_val(value, "invalid distance ID")?);
                        }
                    }
                    let id = document.add_coordinate_system_from_distances(
                        origin,
                        &distances,
                        DEFAULT_ORIGIN,
                    )?;
                    println!(
                        "line {}: coordinate_system_from_distances -> object {id}",
                        index + 1
                    );
                }
                "mark_coordinate_system" => {
                    let selected = parse_val(rest, "invalid graph object ID")?;
                    let frame = document.mark_coordinate_system(selected)?;
                    println!("line {}: marked coordinate system {frame}", index + 1);
                }
                "show_grid" | "snap_points" | "dotted_grid" | "trigonometric_axis" => {
                    let enabled = parse_on_off(rest, &format!("expected {command} on or off"))?;
                    match command {
                        "show_grid" => document.set_grid_visible(enabled),
                        "snap_points" => document.set_snap_points(enabled),
                        "dotted_grid" => document.set_grid_dotted(enabled),
                        _ => document.set_axis_trigonometric(enabled)?,
                    }
                }
                "grid_form" => {
                    let form = match rest {
                        "polar" => GridForm::Polar,
                        "square" => GridForm::Square,
                        "rectangular" => GridForm::Rectangular,
                        _ => return Err("expected grid_form polar|square|rectangular".into()),
                    };
                    document.set_grid_form(form)?;
                }
                "axis_labels" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [id, format] = parts.as_slice() else {
                        return Err("expected axis_labels ID decimal|pi".into());
                    };
                    let id = parse_val(id, "invalid axis object ID")?;
                    let pi = match *format {
                        "decimal" => false,
                        "pi" => true,
                        _ => return Err("expected axis_labels ID decimal|pi".into()),
                    };
                    document.set_axis_uses_pi_labels(id, pi)?;
                }
                "sampled_picture" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [id, samples, distortion] = parts.as_slice() else {
                        return Err("expected sampled_picture ID SAMPLES none|some|most|all".into());
                    };
                    let id = parse_val(id, "invalid sampled-picture object ID")?;
                    let samples = parse_val(samples, "invalid sample count")?;
                    let distortion = match *distortion {
                        "none" => SampledImageDistortion::None,
                        "some" => SampledImageDistortion::Some,
                        "most" => SampledImageDistortion::Most,
                        "all" => SampledImageDistortion::All,
                        _ => {
                            return Err(
                                "expected sampled_picture ID SAMPLES none|some|most|all".into()
                            );
                        }
                    };
                    document.set_sampled_image_properties(id, samples, distortion)?;
                }
                "trace" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [id, value] = parts.as_slice() else {
                        return Err("expected trace ID on|off".into());
                    };
                    let id = parse_val(id, "invalid trace object ID")?;
                    let tracing = parse_on_off(value, "expected trace ID on|off")?;
                    select_single(&mut document, id);
                    if document.set_selected_tracing(tracing)? != 1 {
                        return Err("trace target did not change".into());
                    }
                }
                "plot_points" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let mode = match parts.first().copied().unwrap_or("") {
                        "cartesian" => PlotPointsMode::Cartesian,
                        "polar" => PlotPointsMode::Polar,
                        _ => {
                            return Err("expected plot_points cartesian|polar [X Y]".into());
                        }
                    };
                    let coordinates = match parts.as_slice() {
                        [_] => [1.0, 1.0],
                        [_, first, second] => [
                            first.parse().map_err(|_| "invalid first coordinate")?,
                            second.parse().map_err(|_| "invalid second coordinate")?,
                        ],
                        _ => {
                            return Err("expected plot_points cartesian|polar [X Y]".into());
                        }
                    };
                    let id = document.plot_points_at(mode, coordinates)?;
                    println!("line {}: plot_points -> object {id}", index + 1);
                }
                "plot_table_data" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let (table, mode) = match parts.as_slice() {
                        [table] => (
                            table.parse().map_err(|_| "invalid table ID")?,
                            PlotPointsMode::Cartesian,
                        ),
                        [table, "polar"] => (
                            table.parse().map_err(|_| "invalid table ID")?,
                            PlotPointsMode::Polar,
                        ),
                        _ => return Err("expected plot_table_data TABLE [polar]".into()),
                    };
                    let ids = document.plot_pair_table_data(table, mode)?;
                    println!("line {}: plot_table_data -> objects {ids:?}", index + 1);
                }
                "plot_axis" | "plot_path" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let source: usize = parts
                        .first()
                        .ok_or("expected plot_axis SOURCE [AXIS]")?
                        .parse()
                        .map_err(|_| "invalid plot source ID")?;
                    let axis = parts
                        .get(1)
                        .map(|part| part.parse::<usize>().map_err(|_| "invalid axis ID"))
                        .transpose()?;
                    if parts.len() > 2 {
                        return Err("expected plot_axis SOURCE [AXIS]".into());
                    }
                    let id = document.plot_parameter_on_path(source, axis)?;
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "plot_axis_value" | "plot_path_value" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    if parts.is_empty() || parts.len() > 2 {
                        return Err("expected plot_axis_value VALUE [AXIS]".into());
                    }
                    let value: f64 = parts[0].parse().map_err(|_| "invalid numeric value")?;
                    let axis = parts
                        .get(1)
                        .map(|part| part.parse::<usize>().map_err(|_| "invalid axis ID"))
                        .transpose()?;
                    if axis.is_none() && document.active_coordinate_system().is_none() {
                        document.add_default_coordinate_system(Point { x: 199., y: 125. })?;
                    }
                    let id = document.plot_literal_on_path(value, axis)?;
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "slope" => {
                    let line = parse_val(rest, "invalid line ID")?;
                    let frame = active_or_default_frame(&mut document)?;
                    let id = document.add(Kind::SlopeMeasurement(line, frame));
                    println!("line {}: slope -> object {id}", index + 1);
                }
                "point_value" => {
                    let first = parse_val(rest, "invalid constrained point ID")?;
                    let second = match kind_at(&document, first) {
                        Some(
                            Kind::PointOnSegment(host, _)
                            | Kind::PointOnRay(host, _)
                            | Kind::PointOnLine(host, _)
                            | Kind::PointOnArc(host, _)
                            | Kind::PointOnPolygon(host, _, _)
                            | Kind::PointOnCircle(host, _, _),
                        ) => *host,
                        _ => {
                            return Err(
                                "point_value requires a point on a segment, ray, line, circle, or arc"
                                    .into(),
                            );
                        }
                    };
                    let id = document.add(Kind::ValueEquation {
                        kind: ValueEquationKind::PointValue,
                        first,
                        second,
                    });
                    println!("line {}: point_value -> object {id}", index + 1);
                }
                "equation" => {
                    let first = parse_val(rest, "invalid line or circle ID")?;
                    let kind = match kind_at(&document, first) {
                        Some(kind) if kind.is_line() => ValueEquationKind::LineEquation,
                        Some(kind) if kind.is_circle() => ValueEquationKind::CircleEquation,
                        _ => return Err("equation requires a line or circle".into()),
                    };
                    let second = active_or_default_frame(&mut document)?;
                    let id = document.add(Kind::ValueEquation {
                        kind,
                        first,
                        second,
                    });
                    if document.value_equation_value(id).is_none() {
                        return Err("equation is undefined for this geometry".into());
                    }
                    println!("line {}: equation -> object {id}", index + 1);
                }
                "coordinates" | "abscissa" | "ordinate" | "coordinate_distance" => {
                    let kind = match command {
                        "coordinates" => CoordinateMeasureKind::Coordinates,
                        "abscissa" => CoordinateMeasureKind::Abscissa,
                        "ordinate" => CoordinateMeasureKind::Ordinate,
                        _ => CoordinateMeasureKind::CoordinateDistance,
                    };
                    let ids = parse_ids(rest, "invalid point ID")?;
                    let (first, second) = match ids.as_slice() {
                        [first] if kind != CoordinateMeasureKind::CoordinateDistance => {
                            (*first, None)
                        }
                        [first, second] if kind == CoordinateMeasureKind::CoordinateDistance => {
                            (*first, Some(*second))
                        }
                        _ => {
                            return Err(
                                "expected one point ID or two for coordinate_distance".into()
                            );
                        }
                    };
                    if document.position(first).is_none()
                        || second.is_some_and(|id| document.position(id).is_none())
                    {
                        return Err("coordinate measurement requires point IDs".into());
                    }
                    let frame = active_or_default_frame(&mut document)?;
                    let id = document.add(Kind::CoordinateMeasurement {
                        kind,
                        first,
                        second,
                        frame,
                    });
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "function" | "plot_function" | "plot_function_degrees" => {
                    let expression = sketchpad_rs::function_records::SimpleFunction::parse(rest)?;
                    let id = match command {
                        "function" => document.add_function_definition(expression)?,
                        "plot_function" => {
                            document.plot_new_function(expression, DEFAULT_ORIGIN)?
                        }
                        _ => document.plot_new_function_with_angle_unit(
                            expression,
                            DEFAULT_ORIGIN,
                            false,
                        )?,
                    };
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "plot_existing_function" => {
                    let definition = parse_val(rest, "invalid function ID")?;
                    let id = document.plot_function(definition, DEFAULT_ORIGIN)?;
                    println!("line {}: plot_existing_function -> object {id}", index + 1);
                }
                "differentiate" | "differentiate_radians" | "differentiate_degrees" => {
                    let source = rest.parse::<usize>().map_err(|_| "invalid function ID")?;
                    let id = match command {
                        "differentiate_radians" => {
                            document.add_derivative_function_with_angle_unit(source, true)?
                        }
                        "differentiate_degrees" => {
                            document.add_derivative_function_with_angle_unit(source, false)?
                        }
                        _ => document.add_derivative_function(source)?,
                    };
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "edit_function" | "edit_function_radians" | "edit_function_degrees" => {
                    let (definition, formula) = rest
                        .split_once(char::is_whitespace)
                        .ok_or("expected edit_function ID EXPRESSION")?;
                    let definition = definition
                        .parse::<usize>()
                        .map_err(|_| "invalid function ID")?;
                    let expression =
                        sketchpad_rs::function_records::SimpleFunction::parse(formula)?;
                    match command {
                        "edit_function_radians" => document
                            .set_function_expression_with_angle_unit(
                                definition, expression, true,
                            )?,
                        "edit_function_degrees" => document
                            .set_function_expression_with_angle_unit(
                                definition, expression, false,
                            )?,
                        _ => document.set_function_expression(definition, expression)?,
                    }
                    println!("line {}: {command} -> object {definition}", index + 1);
                }
                "plot_parametric" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [x, y, mode, min, max] = parts.as_slice() else {
                        return Err(
                            "expected plot_parametric X_ID Y_ID rectangular|polar MIN MAX".into(),
                        );
                    };
                    let x = x.parse::<usize>().map_err(|_| "invalid X function ID")?;
                    let y = y.parse::<usize>().map_err(|_| "invalid Y function ID")?;
                    let mode = match *mode {
                        "rectangular" => PlotPointsMode::Cartesian,
                        "polar" => PlotPointsMode::Polar,
                        _ => return Err("expected rectangular or polar mode".into()),
                    };
                    let min = min.parse::<f64>().map_err(|_| "invalid domain start")?;
                    let max = max.parse::<f64>().map_err(|_| "invalid domain end")?;
                    let id = document.plot_parametric_curve(
                        x,
                        y,
                        mode,
                        min,
                        max,
                        Point { x: 199., y: 125. },
                    )?;
                    println!("line {}: plot_parametric -> object {id}", index + 1);
                }
                "set_plot_range" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [id, min, max, samples] = parts.as_slice() else {
                        return Err("expected set_plot_range ID MIN MAX SAMPLES".into());
                    };
                    let id = id.parse::<usize>().map_err(|_| "invalid plot ID")?;
                    let min = min.parse::<f64>().map_err(|_| "invalid domain start")?;
                    let max = max.parse::<f64>().map_err(|_| "invalid domain end")?;
                    let samples = samples.parse::<u32>().map_err(|_| "invalid sample count")?;
                    document.set_plot_range(id, min, max, samples)?;
                    println!("line {}: set_plot_range -> object {id}", index + 1);
                }
                "plot_properties" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [id, min, max, samples, drawing, endpoints] = parts.as_slice() else {
                        return Err("expected plot_properties ID MIN MAX SAMPLES continuous|discrete arrows|no_arrows".into());
                    };
                    let id = id.parse::<usize>().map_err(|_| "invalid plot ID")?;
                    let min = min.parse::<f64>().map_err(|_| "invalid domain start")?;
                    let max = max.parse::<f64>().map_err(|_| "invalid domain end")?;
                    let samples = samples.parse::<u32>().map_err(|_| "invalid sample count")?;
                    let discrete = match *drawing {
                        "continuous" => false,
                        "discrete" => true,
                        _ => return Err("expected continuous or discrete drawing".into()),
                    };
                    let show_arrows_and_endpoints = match *endpoints {
                        "arrows" => true,
                        "no_arrows" => false,
                        _ => return Err("expected arrows or no_arrows".into()),
                    };
                    document.set_plot_properties(
                        id,
                        min,
                        max,
                        samples,
                        PlotPresentation {
                            discrete,
                            show_arrows_and_endpoints,
                        },
                    )?;
                    println!("line {}: plot_properties -> object {id}", index + 1);
                }
                "ratio" => {
                    let [a, b, c] = parse_n_ids(
                        rest,
                        "expected origin, base, and target point IDs",
                        "invalid point ID",
                    )?;
                    if document.ratio_for_points(a, b, c).is_none() {
                        return Err("ratio requires a nonzero base between two points".into());
                    }
                    let id = document.add(Kind::PointRatio(a, b, c));
                    println!("line {}: ratio -> object {id}", index + 1);
                }
                "area" => {
                    let host = parse_val(rest, "invalid object ID")?;
                    let kind = if kind_at(&document, host).is_some_and(Kind::is_polygon) {
                        Kind::PolygonArea(host)
                    } else {
                        Kind::CircleArea(host)
                    };
                    let id = document.add(kind);
                    println!("line {}: area -> object {id}", index + 1);
                }
                "polygon" => {
                    let vertices = parse_ids(rest, "invalid polygon vertex ID")?;
                    if vertices.len() < 3 {
                        return Err("polygon requires at least three point IDs".into());
                    }
                    let id = document.add(Kind::Polygon(vertices));
                    println!("line {}: polygon -> object {id}", index + 1);
                }
                "opacity" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [id, opacity] = parts.as_slice() else {
                        return Err("expected opacity OBJECT_ID 0..65535".into());
                    };
                    document.set_object_polygon_opacity(
                        parse_val(id, "invalid object ID")?,
                        parse_val(opacity, "invalid opacity")?,
                    )?;
                }
                "hide_show_button" | "sound_button" => {
                    let targets = parse_ids(rest, "invalid button target ID")?;
                    let id = if command == "hide_show_button" {
                        document.add_hide_show_button_for_targets(&targets)?
                    } else {
                        document.add_sound_button_for_functions(&targets)?
                    };
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "animation_button" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    if parts.is_empty() || parts.len() > 4 {
                        return Err("expected target [forward|backward|bidirectional|random] [speed] [once|repeat]".into());
                    }
                    let (target, settings) = parse_animation_spec(&document, &parts)?;
                    let id = document.add_animation_button_with_settings(target, settings)?;
                    println!("line {}: animation_button -> object {id}", index + 1);
                }
                "animation_button_from" => {
                    let source: usize = rest.parse().map_err(|_| "invalid animation source")?;
                    let kind = document
                        .objects()
                        .get(source.checked_sub(1).ok_or("invalid animation source")?)
                        .map(|object| &object.kind)
                        .ok_or("invalid animation source")?;
                    let label = kind
                        .animation_button_source_label()
                        .ok_or("expected a supported geometric source")?;
                    let mut targets = kind.dependencies();
                    targets.reverse();
                    let values = targets
                        .into_iter()
                        .map(|id| {
                            document
                                .animation_button_default_settings(id)
                                .map(|settings| (id, settings))
                                .ok_or("invalid animation source point".to_string())
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let id = document.add_animation_button_for_targets_with_settings_and_label(
                        &values,
                        Some(label),
                    )?;
                    println!("line {}: animation_button_from -> object {id}", index + 1);
                }
                "animation_parameter_button" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    if !(7..=8).contains(&parts.len()) {
                        return Err("expected target direction rate continuous|discrete step min max [once|repeat]".into());
                    }
                    let target: usize = parse_val(parts[0], "invalid parameter target")?;
                    let mut settings = document
                        .animation_button_default_settings(target)
                        .ok_or("invalid parameter target")?;
                    if settings.parameter.is_none() {
                        return Err("target is not a parameter".into());
                    }
                    settings.direction = parse_animation_direction(parts[1])?;
                    settings.speed = parse_val(parts[2], "invalid parameter rate")?;
                    settings.parameter = Some(ParameterAnimationSettings {
                        discrete: match parts[3] {
                            "continuous" => false,
                            "discrete" => true,
                            _ => return Err("expected continuous or discrete".into()),
                        },
                        step: parse_val(parts[4], "invalid parameter step")?,
                        min: parse_val(parts[5], "invalid parameter minimum")?,
                        max: parse_val(parts[6], "invalid parameter maximum")?,
                    });
                    if let Some(travel) = parts.get(7) {
                        settings.once = parse_travel_once(travel)?;
                    }
                    let id = document.add_animation_button_with_settings(target, settings)?;
                    println!(
                        "line {}: animation_parameter_button -> object {id}",
                        index + 1
                    );
                }
                "animation_button_multi" => {
                    let mut targets = Vec::new();
                    for spec in rest.split_whitespace() {
                        let parts = spec.split(':').collect::<Vec<_>>();
                        if parts.len() > 4 {
                            return Err("expected target[:direction[:speed[:once|repeat]]]".into());
                        }
                        targets.push(parse_animation_spec(&document, &parts)?);
                    }
                    let id = document.add_animation_button_for_targets_with_settings(&targets)?;
                    println!("line {}: animation_button_multi -> object {id}", index + 1);
                }
                "movement_button" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [source, destination, speed, mode] = parts.as_slice() else {
                        return Err(
                            "expected source destination slow|medium|fast|instant follow|initial"
                                .into(),
                        );
                    };
                    let source = source.parse().map_err(|_| "invalid source point")?;
                    let destination = destination
                        .parse()
                        .map_err(|_| "invalid destination point")?;
                    let speed = match *speed {
                        "slow" => MovementSpeed::Slow,
                        "medium" => MovementSpeed::Medium,
                        "fast" => MovementSpeed::Fast,
                        "instant" => MovementSpeed::Instant,
                        _ => return Err("invalid Movement speed".into()),
                    };
                    let follow = match *mode {
                        "follow" => true,
                        "initial" => false,
                        _ => return Err("expected follow or initial".into()),
                    };
                    let id = document.add_movement_button(source, destination, speed, follow)?;
                    println!("line {}: movement_button -> object {id}", index + 1);
                }
                "scroll_button" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [target, placement] = parts.as_slice() else {
                        return Err("expected point_id upper_left|center".into());
                    };
                    let target = target.parse().map_err(|_| "invalid Scroll target")?;
                    let placement = match *placement {
                        "upper_left" => ScrollPlacement::UpperLeft,
                        "center" => ScrollPlacement::Center,
                        _ => return Err("expected upper_left or center".into()),
                    };
                    let id = document.add_scroll_button(target, placement)?;
                    println!("line {}: scroll_button -> object {id}", index + 1);
                }
                "presentation_button" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    if parts.len() < 2 {
                        return Err("expected simultaneous|sequential action_button_id...".into());
                    }
                    let mode = match parts[0] {
                        "simultaneous" => PresentationMode::Simultaneous,
                        "sequential" => PresentationMode::Sequential,
                        _ => return Err("expected simultaneous or sequential".into()),
                    };
                    let targets = parts[1..]
                        .iter()
                        .map(|part| {
                            part.parse::<usize>()
                                .map_err(|_| "invalid action button ID")
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let id = document.add_presentation_button_for_targets(&targets, mode)?;
                    println!("line {}: presentation_button -> object {id}", index + 1);
                }
                "link_url_button" => {
                    let id = document.add_link_url_button(rest)?;
                    println!("line {}: link_url_button -> object {id}", index + 1);
                }
                "add_page" if rest.is_empty() => {
                    let page = document.add_blank_page()?;
                    println!("line {}: add_page -> page {page}", index + 1);
                }
                "copy_page" => {
                    let page = parse_page_index(rest, "invalid page number")?;
                    let added = document.copy_page(page)?;
                    println!("line {}: copy_page -> page {added}", index + 1);
                }
                "rename_page" => {
                    let (page, name) = rest
                        .split_once(char::is_whitespace)
                        .ok_or("expected page number and name")?;
                    document.set_page_name(
                        parse_page_index(page, "invalid page number")?,
                        name.trim(),
                    )?;
                }
                "remove_page" => {
                    document.remove_page(parse_page_index(rest, "invalid page number")?)?;
                }
                "move_page" => {
                    let parts: Vec<_> = rest.split_whitespace().collect();
                    let [from, to] = parts.as_slice() else {
                        return Err("expected source and destination page numbers".into());
                    };
                    document.move_page(
                        parse_page_index(from, "invalid source page")?,
                        parse_page_index(to, "invalid destination page")?,
                    )?;
                }
                "page" => {
                    let page = parse_page_index(rest, "invalid page number")?;
                    if page >= document.page_count {
                        return Err("page number is outside this document".into());
                    }
                    document.active_page = page;
                }
                "link_page_button" => {
                    let parts: Vec<_> = rest.split_whitespace().collect();
                    if !matches!(parts.len(), 1 | 2) {
                        return Err("expected destination page and optional button ordinal".into());
                    }
                    let page = parse_page_index(parts[0], "invalid destination page")?;
                    let ordinal = parts
                        .get(1)
                        .map(|part| parse_val(part, "invalid destination button ordinal"))
                        .transpose()?;
                    let id = document.add_link_page_button_with_target(page, ordinal)?;
                    println!("line {}: link_page_button -> object {id}", index + 1);
                }
                "activate_button" => {
                    let id = parse_val(rest, "invalid button ID")?;
                    document.activate_hide_show_button(id)?;
                    println!("line {}: activate_button {id}", index + 1);
                }
                "angle" => {
                    let [a, b, c] =
                        parse_n_ids(rest, "expected three point IDs", "invalid point ID")?;
                    let id = document.add(Kind::AngleMeasurement(a, b, c));
                    println!("line {}: angle -> object {id}", index + 1);
                }
                "point" => {
                    let parts: Vec<_> = rest.split_whitespace().collect();
                    let [x, y] = parts.as_slice() else {
                        return Err("expected x y".into());
                    };
                    let id = document.add(Kind::Free(Point {
                        x: parse_val(x, "invalid x coordinate")?,
                        y: parse_val(y, "invalid y coordinate")?,
                    }));
                    println!("line {}: point -> object {id}", index + 1);
                }
                "text" => {
                    let mut parts = rest.splitn(3, char::is_whitespace);
                    let x = parse_val(parts.next().ok_or("expected text x")?, "invalid text x")?;
                    let y = parse_val(parts.next().ok_or("expected text y")?, "invalid text y")?;
                    let content = parts
                        .next()
                        .ok_or("expected text content")?
                        .replace("\\n", "\n");
                    let id = document.add_text(&content, Point { x, y })?;
                    println!("line {}: text -> object {id}", index + 1);
                }
                "edit_text" | "text_edit" => {
                    let (id, content) = rest
                        .split_once(char::is_whitespace)
                        .ok_or("expected text ID and content")?;
                    let id = parse_val(id, "invalid text ID")?;
                    document.edit_text(id, &content.replace("\\n", "\n"))?;
                    if command == "edit_text" {
                        println!("line {}: edit_text -> object {id}", index + 1);
                    }
                }
                "format_text" => {
                    let (id, flag) = rest
                        .split_once(char::is_whitespace)
                        .ok_or("expected format_text ID bold|italic|underline|larger|smaller")?;
                    let id = parse_val(id, "invalid text ID")?;
                    let style_cmd = parse_text_style_command(flag)?;
                    select_single(&mut document, id);
                    document.toggle_selected_text_style(style_cmd)?;
                    println!("line {}: format_text -> object {id}", index + 1);
                }
                "font_text" => {
                    let (id, family) = rest
                        .split_once(char::is_whitespace)
                        .ok_or("expected font_text ID FAMILY")?;
                    let id = parse_val(id, "invalid text ID")?;
                    select_single(&mut document, id);
                    document.set_selected_text_family(family.trim())?;
                    println!("line {}: font_text -> object {id}", index + 1);
                }
                "format_range" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [id, start, end, flag] = parts.as_slice() else {
                        return Err(
                            "expected format_range ID START END bold|italic|underline|larger|smaller".into()
                        );
                    };
                    let id = parse_val(id, "invalid text ID")?;
                    document.format_text_range(
                        id,
                        parse_val(start, "invalid range start")?,
                        parse_val(end, "invalid range end")?,
                        parse_text_style_command(flag)?,
                    )?;
                    println!("line {}: format_range -> object {id}", index + 1);
                }
                "format_range_family" => {
                    let parts = rest.splitn(4, char::is_whitespace).collect::<Vec<_>>();
                    let [id, start, end, family] = parts.as_slice() else {
                        return Err("expected format_range_family ID START END FAMILY".into());
                    };
                    let id = parse_val(id, "invalid text ID")?;
                    document.format_text_range_family(
                        id,
                        parse_val(start, "invalid range start")?,
                        parse_val(end, "invalid range end")?,
                        family.trim(),
                    )?;
                    println!("line {}: format_range_family -> object {id}", index + 1);
                }
                "text_move" => {
                    let (id, x, y) = parse_id_f64_f64(rest, "expected text ID x y")?;
                    document.move_text(id, Point { x, y })?;
                }
                "label" => {
                    let (id, name) = rest
                        .split_once(char::is_whitespace)
                        .ok_or("expected object ID and label")?;
                    document.set_object_label(parse_val(id, "invalid object ID")?, name, true)?;
                }
                "label_show" => {
                    let (id, state) = rest
                        .split_once(char::is_whitespace)
                        .ok_or("expected object ID and on/off")?;
                    let id: usize = parse_val(id, "invalid object ID")?;
                    let visible = parse_on_off(state, "expected on or off")?;
                    let name = document
                        .objects()
                        .get(id.saturating_sub(1))
                        .and_then(|o| o.label.as_ref())
                        .and_then(|label| label.name_utf8().ok())
                        .map(str::to_owned)
                        .unwrap_or_else(|| format!("P{id}"));
                    document.set_object_label(id, &name, visible)?;
                }
                "colorize_spectrum" => {
                    let (source, value) = two_ids(rest)?;
                    let id = document.add_colorized(
                        source,
                        ColorBinding::Spectrum { value },
                        0.,
                        1.,
                        ColorRangeBehavior::Clamp,
                    )?;
                    println!("line {}: colorize_spectrum -> object {id}", index + 1);
                }
                "point_on" => {
                    let (host, x, y) =
                        parse_id_f64_f64(rest, "expected host ID and x y coordinates")?;
                    let kind = document.constrained_point(host, Point { x, y }).ok_or(
                        "host must be a nondegenerate straight path, circle, arc, or polygon",
                    )?;
                    let id = document.add(kind);
                    println!("line {}: point_on -> object {id}", index + 1);
                }
                "iterate" | "iterate_point_live" => {
                    let parts: Vec<_> = rest.split_whitespace().collect();
                    let [seed, image, depth] = parts.as_slice() else {
                        return Err("expected seed ID, first-image ID, and depth".into());
                    };
                    let depth = if command == "iterate_point_live" {
                        IterationDepth::Value(parse_val(depth, "invalid depth")?)
                    } else {
                        IterationDepth::Fixed(parse_val(depth, "invalid iteration depth")?)
                    };
                    let id = document.add_point_iteration(
                        parse_val(seed, "invalid seed ID")?,
                        parse_val(image, "invalid first-image ID")?,
                        depth,
                    )?;
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "iterate_segment"
                | "iterate_segment_live"
                | "iterate_circle"
                | "iterate_circle_live" => {
                    let parts: Vec<_> = rest.split_whitespace().collect();
                    let [seed, image, host, depth] = parts.as_slice() else {
                        return Err("expected seed ID, first-image ID, target ID, and depth".into());
                    };
                    let seed = parse_val(seed, "invalid seed ID")?;
                    let image = parse_val(image, "invalid first-image ID")?;
                    let host = parse_val(host, "invalid target ID")?;
                    let depth = if command.ends_with("_live") {
                        IterationDepth::Value(parse_val(depth, "invalid depth")?)
                    } else {
                        IterationDepth::Fixed(parse_val(depth, "invalid iteration depth")?)
                    };
                    let id = if command.starts_with("iterate_segment") {
                        document.add_segment_iteration(seed, image, host, depth)?
                    } else {
                        document.add_circle_iteration(seed, image, host, depth)?
                    };
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "iterate_mapped" => {
                    let parts: Vec<_> = rest.split_whitespace().collect();
                    if !(4..=5).contains(&parts.len()) {
                        return Err("expected SEED_IDS BRANCH_IDS[;BRANCH_IDS...] CARRIED_IDS DEPTH_OR_value:PARAMETER [VISIBLE_BINDING_IDS]".into());
                    }
                    let seeds = parse_csv_ids(parts[0], "invalid mapped iteration ID")?;
                    let branches = parts[1]
                        .split(';')
                        .map(|part| parse_csv_ids(part, "invalid mapped iteration ID"))
                        .collect::<Result<Vec<_>, _>>()?;
                    let carried = parse_csv_ids(parts[2], "invalid mapped iteration ID")?;
                    let depth = if let Some(id) = parts[3].strip_prefix("value:") {
                        IterationDepth::Value(parse_val(id, "invalid depth parameter")?)
                    } else {
                        IterationDepth::Fixed(parse_val(
                            parts[3],
                            "invalid mapped iteration depth",
                        )?)
                    };
                    let id = if let Some(bindings) = parts.get(4) {
                        document.add_mapped_point_iteration_with_bindings(
                            &seeds,
                            &branches,
                            &carried,
                            &parse_csv_ids(bindings, "invalid mapped iteration ID")?,
                            depth,
                        )?
                    } else {
                        document.add_mapped_point_iteration(&seeds, &branches, &carried, depth)?
                    };
                    println!("line {}: iterate_mapped -> object {id}", index + 1);
                }
                "iterate_polygon_branch" | "iterate_polygon_branch_live" => {
                    let ids = parse_ids(rest, "invalid branch iteration ID or depth")?;
                    if ids.len() < 5 {
                        return Err("expected SEED FIRST_IMAGE SECOND_IMAGE POLYGON DEPTH_OR_PARAMETER [SEGMENT_IDS...]".into());
                    }
                    let depth = if command == "iterate_polygon_branch_live" {
                        IterationDepth::Value(ids[4])
                    } else {
                        IterationDepth::Fixed(u32::try_from(ids[4]).map_err(|_| "invalid depth")?)
                    };
                    let id = document.add_branching_polygon_iteration(
                        ids[0],
                        ids[1],
                        ids[2],
                        ids[3],
                        &ids[5..],
                        depth,
                    )?;
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "rotate_value" => {
                    let [source, center, angle] = parse_n_ids(
                        rest,
                        "expected SOURCE CENTER ANGLE_VALUE",
                        "invalid rotation ID",
                    )?;
                    let id = document.add_calculated_angle_rotation(source, center, angle)?;
                    println!("line {}: rotate_value -> object {id}", index + 1);
                }
                "iterate_numeric" | "iterate_numeric_live" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [seed, parameter, image, calculation, label, depth] = parts.as_slice()
                    else {
                        return Err(
                            "expected iterate_numeric SEED PARAMETER IMAGE CALCULATION LABEL DEPTH"
                                .into(),
                        );
                    };
                    let depth = if command == "iterate_numeric_live" {
                        IterationDepth::Value(parse_val(depth, "Invalid iteration parent ID")?)
                    } else {
                        IterationDepth::Fixed(parse_val(depth, "Invalid iteration depth")?)
                    };
                    let id = document.add_point_parameter_iteration(
                        parse_val(seed, "Invalid iteration parent ID")?,
                        parse_val(parameter, "Invalid iteration parent ID")?,
                        parse_val(image, "Invalid iteration parent ID")?,
                        parse_val(calculation, "Invalid iteration parent ID")?,
                        parse_val(label, "Invalid iteration parent ID")?,
                        depth,
                    )?;
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "iterate_ray" => {
                    let [seed, image, ray, parameter] = parse_n_ids(
                        rest,
                        "expected seed ID, first-image ID, ray ID, and scalar depth value ID",
                        "invalid ray iteration ID",
                    )?;
                    let id = document.add_ray_iteration(seed, image, ray, parameter)?;
                    println!("line {}: iterate_ray -> object {id}", index + 1);
                }
                "translate_vector" | "translate_segment_vector" | "translate_circle_vector" => {
                    let [source, start, end] = parse_n_ids(
                        rest,
                        "expected source ID, vector start ID, and vector end ID",
                        "invalid object ID",
                    )?;
                    let kind = match command {
                        "translate_segment_vector" => {
                            Kind::VectorTranslatedSegment(source, start, end)
                        }
                        "translate_circle_vector" => {
                            Kind::VectorTranslatedCircle(source, start, end)
                        }
                        _ if kind_at(&document, source).is_some_and(Kind::is_polygon) => {
                            Kind::VectorTranslatedPolygon(source, start, end)
                        }
                        _ => Kind::VectorTranslatedPoint(source, start, end),
                    };
                    let id = document.add(kind);
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "translate" | "translate_segment" | "translate_circle" | "translate_polygon" => {
                    let (source, angle, distance) = parse_id_f64_f64(
                        rest,
                        "expected source ID, angle in degrees, distance in centimeters",
                    )?;
                    let kind = match command {
                        "translate_segment" => {
                            Kind::PolarTranslatedSegment(source, angle, PX_PER_CM, distance)
                        }
                        "translate_circle" => {
                            Kind::PolarTranslatedCircle(source, angle, PX_PER_CM, distance)
                        }
                        "translate_polygon" => {
                            Kind::PolarTranslatedPolygon(source, angle, PX_PER_CM, distance)
                        }
                        _ => Kind::PolarTranslatedPoint(source, angle, PX_PER_CM, distance),
                    };
                    let id = document.add(kind);
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "translate_rectangular_fixed"
                | "translate_segment_rectangular"
                | "translate_circle_rectangular"
                | "translate_polygon_rectangular" => {
                    let (source, horizontal, vertical) = parse_id_f64_f64(
                        rest,
                        "expected source ID, horizontal centimeters, and vertical centimeters",
                    )?;
                    let kind = match command {
                        "translate_segment_rectangular" => Kind::FixedRectangularTranslatedSegment(
                            source, PX_PER_CM, horizontal, PX_PER_CM, vertical,
                        ),
                        "translate_circle_rectangular" => Kind::FixedRectangularTranslatedCircle(
                            source, PX_PER_CM, horizontal, PX_PER_CM, vertical,
                        ),
                        "translate_polygon_rectangular" => Kind::FixedRectangularTranslatedPolygon(
                            source, PX_PER_CM, horizontal, PX_PER_CM, vertical,
                        ),
                        _ => Kind::FixedRectangularTranslatedPoint(
                            source, PX_PER_CM, horizontal, PX_PER_CM, vertical,
                        ),
                    };
                    let id = document.add(kind);
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "translate_marked_distance" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [source, distance, angle] = parts.as_slice() else {
                        return Err("expected source ID, distance value ID, and angle".into());
                    };
                    let source = parse_val(source, "invalid source ID")?;
                    let distance = parse_val(distance, "invalid distance ID")?;
                    let angle = parse_val(angle, "invalid angle")?;
                    let kind = match kind_at(&document, source) {
                        Some(Kind::Segment(_, _)) => {
                            Kind::MarkedDistanceTranslatedSegment(source, distance, angle)
                        }
                        Some(Kind::Circle(_, _) | Kind::CircleBySegment(_, _)) => {
                            Kind::MarkedDistanceTranslatedCircle(source, distance, angle)
                        }
                        Some(Kind::Polygon(_)) => {
                            Kind::MarkedDistanceTranslatedPolygon(source, distance, angle)
                        }
                        _ => Kind::MarkedDistanceTranslatedPoint(source, distance, angle),
                    };
                    let id = document.add(kind);
                    println!(
                        "line {}: translate_marked_distance -> object {id}",
                        index + 1
                    );
                }
                "translate_rectangular_marked" => {
                    let [source, horizontal, vertical] = parse_n_ids(
                        rest,
                        "expected source, horizontal distance, and vertical distance IDs",
                        "invalid object ID",
                    )?;
                    let kind = match kind_at(&document, source) {
                        Some(Kind::Segment(_, _)) => {
                            Kind::RectangularMarkedTranslatedSegment(source, horizontal, vertical)
                        }
                        Some(Kind::Circle(_, _) | Kind::CircleBySegment(_, _)) => {
                            Kind::RectangularMarkedTranslatedCircle(source, horizontal, vertical)
                        }
                        Some(Kind::Polygon(_)) => {
                            Kind::RectangularMarkedTranslatedPolygon(source, horizontal, vertical)
                        }
                        _ => Kind::RectangularMarkedTranslatedPoint(source, horizontal, vertical),
                    };
                    let id = document.add(kind);
                    println!(
                        "line {}: translate_rectangular_marked -> object {id}",
                        index + 1
                    );
                }
                "translate_rectangular_mixed" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [source, distance, fixed_cm, axis] = parts.as_slice() else {
                        return Err("expected source ID, marked distance ID, fixed centimeters, and horizontal_fixed|vertical_fixed".into());
                    };
                    let source = parse_val(source, "invalid source ID")?;
                    let distance = parse_val(distance, "invalid distance ID")?;
                    let fixed_cm = parse_val(fixed_cm, "invalid fixed distance")?;
                    let fixed_horizontal = match *axis {
                        "horizontal_fixed" => true,
                        "vertical_fixed" => false,
                        _ => return Err("expected horizontal_fixed or vertical_fixed".into()),
                    };
                    let kind = match kind_at(&document, source) {
                        Some(Kind::Segment(_, _)) => Kind::MixedRectangularTranslatedSegment(
                            source,
                            distance,
                            fixed_cm,
                            fixed_horizontal,
                        ),
                        Some(Kind::Circle(_, _) | Kind::CircleBySegment(_, _)) => {
                            Kind::MixedRectangularTranslatedCircle(
                                source,
                                distance,
                                fixed_cm,
                                fixed_horizontal,
                            )
                        }
                        Some(Kind::Polygon(_)) => Kind::MixedRectangularTranslatedPolygon(
                            source,
                            distance,
                            fixed_cm,
                            fixed_horizontal,
                        ),
                        _ => Kind::MixedRectangularTranslatedPoint(
                            source,
                            distance,
                            fixed_cm,
                            fixed_horizontal,
                        ),
                    };
                    let id = document.add(kind);
                    println!(
                        "line {}: translate_rectangular_mixed -> object {id}",
                        index + 1
                    );
                }
                "dilate" => {
                    let parts: Vec<_> = rest.split_whitespace().collect();
                    let [source, center, factor] = parts.as_slice() else {
                        return Err("expected source ID, center point ID, and ratio".into());
                    };
                    let source = parse_val(source, "invalid source ID")?;
                    let center = parse_val(center, "invalid center ID")?;
                    let factor = parse_val(factor, "invalid ratio")?;
                    let kind = match kind_at(&document, source) {
                        Some(Kind::Segment(_, _)) => Kind::ScaledSegment(source, center, factor),
                        Some(kind)
                            if kind.fixed_transform_straight_mode() == Some(LineMode::Ray) =>
                        {
                            Kind::ScaledRay(source, center, factor)
                        }
                        Some(kind)
                            if kind.fixed_transform_straight_mode() == Some(LineMode::Line) =>
                        {
                            Kind::ScaledLine(source, center, factor)
                        }
                        _ if document.circle_points(source).is_some() => {
                            Kind::ScaledCircle(source, center, factor)
                        }
                        Some(Kind::Polygon(_)) => Kind::ScaledPolygon(source, center, factor),
                        _ => Kind::ScaledPoint(source, center, factor),
                    };
                    let id = document.add(kind);
                    println!("line {}: dilate -> object {id}", index + 1);
                }
                "dilate_value" => {
                    let [source, center, ratio] = parse_n_ids(
                        rest,
                        "expected SOURCE CENTER RATIO_VALUE",
                        "invalid dilation ID",
                    )?;
                    let id = document.add_calculated_ratio_dilation(source, center, ratio)?;
                    println!("line {}: dilate_value -> object {id}", index + 1);
                }
                "dilate_marked_ratio" => {
                    let [source, center, origin, base, target] = parse_n_ids(
                        rest,
                        "expected source, center, ratio origin, base, and target IDs",
                        "invalid point ID",
                    )?;
                    let kind = match kind_at(&document, source) {
                        Some(Kind::Segment(_, _)) => {
                            Kind::RatioScaledSegment(source, center, origin, base, target)
                        }
                        _ if document.circle_points(source).is_some() => {
                            Kind::RatioScaledCircle(source, center, origin, base, target)
                        }
                        Some(Kind::Polygon(_)) => {
                            Kind::RatioScaledPolygon(source, center, origin, base, target)
                        }
                        _ => Kind::RatioScaledPoint(source, center, origin, base, target),
                    };
                    let id = document.add(kind);
                    println!("line {}: dilate_marked_ratio -> object {id}", index + 1);
                }
                "rotate" => {
                    let parts: Vec<_> = rest.split_whitespace().collect();
                    let [source, center, angle] = parts.as_slice() else {
                        return Err("expected source object ID, center point ID, and angle".into());
                    };
                    let source = parse_val(source, "invalid source ID")?;
                    let center = parse_val(center, "invalid center ID")?;
                    let angle = parse_val(angle, "invalid angle")?;
                    let kind = match kind_at(&document, source) {
                        Some(Kind::Segment(_, _)) => Kind::RotatedSegment(source, center, angle),
                        Some(kind)
                            if kind.fixed_transform_straight_mode() == Some(LineMode::Ray) =>
                        {
                            Kind::RotatedRay(source, center, angle)
                        }
                        Some(kind)
                            if kind.fixed_transform_straight_mode() == Some(LineMode::Line) =>
                        {
                            Kind::RotatedLine(source, center, angle)
                        }
                        Some(Kind::Circle(_, _) | Kind::CircleBySegment(_, _)) => {
                            Kind::RotatedCircle(source, center, angle)
                        }
                        Some(Kind::Polygon(_)) => Kind::RotatedPolygon(source, center, angle),
                        _ => Kind::RotatedPoint(source, center, angle),
                    };
                    let id = document.add(kind);
                    println!("line {}: rotate -> object {id}", index + 1);
                }
                "rotate_marked_angle" => {
                    let [source, center, start, vertex, end] = parse_n_ids(
                        rest,
                        "expected source, center, angle start, vertex, and angle end IDs",
                        "invalid point ID",
                    )?;
                    let kind = match kind_at(&document, source) {
                        Some(Kind::Segment(_, _)) => {
                            Kind::AngleRotatedSegment(source, center, start, vertex, end)
                        }
                        Some(Kind::Circle(_, _) | Kind::CircleBySegment(_, _)) => {
                            Kind::AngleRotatedCircle(source, center, start, vertex, end)
                        }
                        Some(Kind::Polygon(_)) => {
                            Kind::AngleRotatedPolygon(source, center, start, vertex, end)
                        }
                        _ => Kind::AngleRotatedPoint(source, center, start, vertex, end),
                    };
                    let id = document.add(kind);
                    println!("line {}: rotate_marked_angle -> object {id}", index + 1);
                }
                "segment"
                | "circle"
                | "circle_segment"
                | "midpoint"
                | "line"
                | "ray"
                | "reflect"
                | "parallel"
                | "intersection"
                | "boundary_intersection"
                | "perpendicular" => {
                    let (a, b) = two_ids(rest)?;
                    let kind = match command {
                        "segment" => Kind::Segment(a, b),
                        "circle" => Kind::Circle(a, b),
                        "circle_segment" => Kind::CircleBySegment(a, b),
                        "midpoint" => Kind::Midpoint(a, b),
                        "line" => Kind::Line(a, b),
                        "ray" => Kind::Ray(a, b),
                        "parallel" => Kind::Parallel(a, b),
                        "intersection" => Kind::Intersection(a, b),
                        "boundary_intersection" => Kind::BoundaryIntersection(a, b),
                        "perpendicular" => Kind::Perpendicular(a, b),
                        "reflect" => match kind_at(&document, a) {
                            Some(Kind::Polygon(_)) => Kind::ReflectedPolygon(a, b),
                            Some(Kind::Segment(_, _)) => Kind::ReflectedSegment(a, b),
                            _ if document.circle_points(a).is_some() => Kind::ReflectedCircle(a, b),
                            _ => Kind::ReflectedPoint(a, b),
                        },
                        _ => unreachable!(),
                    };
                    let id = document.add(kind);
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "locus" => {
                    let (driver, target) = two_ids(rest)?;
                    let id = document.construct_locus(driver, target)?;
                    println!("line {}: locus -> object {id}", index + 1);
                }
                "bisector" | "arc3" | "arc_on_circle" | "arc_center" => {
                    let [start, vertex, end] = parse_n_ids(
                        rest,
                        "expected start, vertex, and end point IDs",
                        "invalid point ID",
                    )?;
                    let kind = match command {
                        "bisector" => Kind::Bisector(start, vertex, end),
                        "arc3" => Kind::ThreePointArc(start, vertex, end),
                        "arc_on_circle" => Kind::ArcOnCircle(start, vertex, end),
                        _ => Kind::CenterArc(start, vertex, end),
                    };
                    let id = document.add(kind);
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "line_circle_intersection" | "circle_circle_intersection" => {
                    let [a, b, variant] = parse_n_ids(
                        rest,
                        "expected two object IDs and root 0 or 1",
                        "invalid object ID or root",
                    )?;
                    if variant > 1 {
                        return Err("intersection root must be 0 or 1".into());
                    }
                    let kind = if command == "line_circle_intersection" {
                        Kind::LineCircleIntersection(a, b, variant)
                    } else {
                        Kind::CircleCircleIntersection(a, b, variant)
                    };
                    let id = document.add(kind);
                    println!("line {}: {command} -> object {id}", index + 1);
                }
                "move" => {
                    let (id, x, y) = parse_id_f64_f64(rest, "expected object ID, x, y")?;
                    if !matches!(
                        kind_at(&document, id),
                        Some(
                            Kind::Free(_)
                                | Kind::GraphVerticalUnit(_, _)
                                | Kind::DistanceVerticalUnit(_, _, _)
                                | Kind::PointOnSegment(_, _)
                                | Kind::PointOnRay(_, _)
                                | Kind::PointOnLine(_, _)
                                | Kind::PointOnCircle(_, _, _)
                                | Kind::PointOnArc(_, _)
                                | Kind::PointOnPolygon(_, _, _)
                        )
                    ) {
                        return Err("move requires a movable point".into());
                    }
                    document.checkpoint();
                    if !document.move_point(id, Point { x, y }) {
                        return Err("invalid point coordinates".into());
                    }
                }
                "hide" => {
                    let id = parse_val(rest, "invalid object ID")?;
                    if kind_at(&document, id).is_none() {
                        return Err("unknown object ID".into());
                    }
                    select_single(&mut document, id);
                    document.set_selected_visibility(false);
                }
                "point_style" | "line_width" | "line_pattern" | "color" => {
                    let parts = rest.split_whitespace().collect::<Vec<_>>();
                    let [id, value] = parts.as_slice() else {
                        return Err("expected object ID and style value".into());
                    };
                    let id = parse_val(id, "invalid object ID")?;
                    if kind_at(&document, id).is_none() {
                        return Err("unknown object ID".into());
                    }
                    select_single(&mut document, id);
                    let changed = match command {
                        "point_style" => document.set_selected_point_style(match *value {
                            "dot" => PointStyle::Dot,
                            "small" => PointStyle::Small,
                            "medium" => PointStyle::Medium,
                            "thick" => PointStyle::Large,
                            _ => {
                                return Err(
                                    "point_style expects dot, small, medium, or thick".into()
                                );
                            }
                        })?,
                        "line_width" => document.set_selected_line_width(match *value {
                            "hairline" => LineWidth::Hairline,
                            "thin" => LineWidth::Thin,
                            "medium" => LineWidth::Medium,
                            "thick" => LineWidth::Thick,
                            _ => {
                                return Err(
                                    "line_width expects hairline, thin, medium, or thick".into()
                                );
                            }
                        })?,
                        "line_pattern" => document.set_selected_line_pattern(match *value {
                            "solid" => LinePattern::Solid,
                            "dashed" => LinePattern::Dashed,
                            "dotted" => LinePattern::Dotted,
                            _ => return Err("line_pattern expects solid, dashed, or dotted".into()),
                        })?,
                        "color" => {
                            let hex = value.strip_prefix('#').unwrap_or(value);
                            if hex.len() != 6 {
                                return Err("color expects six hexadecimal RGB digits".into());
                            }
                            let rgb =
                                u32::from_str_radix(hex, 16).map_err(|_| "invalid RGB color")?;
                            document.set_selected_color(RgbColor {
                                red: (rgb >> 16) as u8,
                                green: (rgb >> 8) as u8,
                                blue: rgb as u8,
                            })?
                        }
                        _ => unreachable!(),
                    };
                    if changed == 0 {
                        return Err("selected object does not support this style".into());
                    }
                }
                "clear" => {
                    document.selected = parse_ids(rest, "invalid object ID")?.into_iter().collect();
                    let removed = document.clear_selected()?;
                    println!("line {}: clear -> {} object(s)", index + 1, removed.len());
                }
                "copy" | "cut" => {
                    document.selected = parse_ids(rest, "invalid object ID")?.into_iter().collect();
                    let copied = document.copy_selected()?;
                    println!(
                        "line {}: {command} -> {} object(s)",
                        index + 1,
                        copied.len()
                    );
                    if command == "cut" {
                        document.clear_selected()?;
                    }
                    clipboard = Some(copied);
                }
                "paste" if rest.is_empty() => {
                    let copied = clipboard.as_ref().ok_or("Clipboard is empty")?;
                    let ids = document.paste(copied)?;
                    println!("line {}: paste -> objects {ids:?}", index + 1);
                }
                "show_all" if rest.is_empty() => document.show_all_hidden(),
                "undo" if rest.is_empty() => document.undo(),
                "redo" if rest.is_empty() => document.redo(),
                "check" if rest.is_empty() => document.verify_roundtrip()?,
                _ => return Err(format!("unknown or malformed command: {command}")),
            }
            Ok(())
        })();
        result.map_err(|error| format!("{path}:{}: {error}", index + 1))?;
        if env::var_os("SKETCHPAD_TRACE").is_some() {
            println!("line {}: {command}: {:?}", index + 1, document.objects());
        }
    }
    document.can_save()?;
    println!("replay complete: {} objects", document.objects().len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_two_ids_and_number_anchors() {
        assert_eq!(two_ids("1 2"), Ok((1, 2)));
        assert!(two_ids("1").is_err());
        assert!(two_ids("a 2").is_err());
        assert_eq!(number_anchor("-10 25"), Ok((-10, 25)));
        assert!(number_anchor("10").is_err());
    }
}
