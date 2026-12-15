#[path = "gpu_render.rs"]
mod gpu_render;
#[path = "math_text.rs"]
pub(crate) mod math_text;
#[path = "svg_export.rs"]
mod svg_export;
#[path = "editor/system_fonts.rs"]
pub(crate) mod system_fonts;
#[path = "table_layout.rs"]
pub(crate) mod table_layout;

pub use gpu_render::{GeometryRenderer, RenderPreferences, RenderTarget};
use svg_export::xml_text;
pub use svg_export::{
    append_svg_overlay, html_page_from_svg, svg_page, svg_page_on_paper,
    svg_page_with_button_offset,
};

use crate::document::{Document, Kind, LineMode, Point};
use crate::graph::GridForm;
use crate::style_records::{
    LinePattern, LineWidth, PointStyle, RgbColor, SegmentLineStyle, VisualStyle,
};
use crate::text_records::display_label_name;
use egui::{Pos2, Rect};
use std::fmt::Write as _;

fn rgba(color: RgbColor, alpha: f32) -> [f32; 4] {
    [
        color.red as f32 / 255.,
        color.green as f32 / 255.,
        color.blue as f32 / 255.,
        alpha,
    ]
}
fn point_radius(style: PointStyle) -> f32 {
    match style {
        PointStyle::Dot => 1.4,
        PointStyle::Small => 2.7,
        PointStyle::Medium => 4.,
        PointStyle::Large => 6.,
    }
}
fn line_width(style: LineWidth) -> f32 {
    match style {
        LineWidth::Hairline => 1.,
        LineWidth::Thin => 1.5,
        LineWidth::Medium => 2.,
        LineWidth::Thick => 4.,
    }
}

// Keep each connected curve together so dash phase survives sample boundaries.
fn curve_screen_paths(vp: &Viewport, segments: &[(Point, Point, LineMode)]) -> Vec<Vec<Pos2>> {
    let mut paths = Vec::new();
    let mut current: Vec<Pos2> = Vec::new();
    for &(start, end, mode) in segments {
        if let Some((a, b)) = clipped_line(vp.screen(start), vp.screen(end), mode, vp.rect) {
            if current.last().copied() == Some(a) && mode == LineMode::Segment {
                current.push(b);
            } else {
                if !current.is_empty() {
                    paths.push(std::mem::take(&mut current));
                }
                current.extend([a, b]);
            }
            if mode != LineMode::Segment {
                paths.push(std::mem::take(&mut current));
            }
        } else if !current.is_empty() {
            paths.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        paths.push(current);
    }
    paths
}

fn plot_arrow_segments(
    doc: &Document,
    vp: &Viewport,
    id: usize,
    segments: &[(Point, Point, LineMode)],
) -> Vec<(Pos2, Pos2)> {
    let Some(object) = doc.objects().get(id.saturating_sub(1)) else {
        return Vec::new();
    };
    let Some(presentation) = object.plot_presentation else {
        return Vec::new();
    };
    if presentation.discrete || !presentation.show_arrows_and_endpoints {
        return Vec::new();
    }
    if !matches!(
        object.kind,
        Kind::FunctionPlot(..) | Kind::ParametricPlot(..)
    ) {
        return Vec::new();
    }
    let Some(&(first, after_first, _)) = segments.first() else {
        return Vec::new();
    };
    let Some(&(before_last, last, _)) = segments.last() else {
        return Vec::new();
    };
    let arrow = |tip: Point, inside: Point| {
        let tip = vp.screen(tip);
        let toward_inside = vp.screen(inside) - tip;
        let length = toward_inside.length();
        if length < 0.01 {
            return None;
        }
        let direction = toward_inside / length;
        let base = tip + direction * 7.;
        let perpendicular = egui::vec2(-direction.y, direction.x) * 3.5;
        Some([(tip, base + perpendicular), (tip, base - perpendicular)])
    };
    [arrow(first, after_first), arrow(last, before_last)]
        .into_iter()
        .flatten()
        .flatten()
        .collect()
}

pub struct Viewport {
    pub rect: Rect,
    pub scale: f32,
    pub center: Point,
}
impl Viewport {
    pub fn screen(&self, p: Point) -> Pos2 {
        self.rect.center()
            + egui::vec2(
                (p.x - self.center.x) as f32 * self.scale,
                (p.y - self.center.y) as f32 * self.scale,
            )
    }
    pub fn world(&self, p: Pos2) -> Point {
        let d = p - self.rect.center();
        Point {
            x: self.center.x + d.x as f64 / self.scale as f64,
            y: self.center.y + d.y as f64 / self.scale as f64,
        }
    }
}
pub fn action_button_rect(vp: &Viewport, anchor: (i16, i16), label: &str) -> Rect {
    let min = vp.rect.min + egui::vec2(anchor.0 as f32, anchor.1 as f32);
    // Native sketches often place short captions 40 pixels apart. A fixed
    // minimum width covers the next button. Keep CJK captions full width.
    let text_width: f32 = label
        .chars()
        .map(|c| if c.is_ascii() { 7. } else { 14. })
        .sum();
    Rect::from_min_size(min, egui::vec2((text_width + 10.).max(24.), 20.))
}
pub use crate::number_display::{display_parameter_indices, number_lines, number_lines_for_object};

fn number_rect(vp: &Viewport, anchor: (i16, i16), lines: &[String]) -> Rect {
    let width = lines
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(0) as f32
        * 10.
        + 16.;
    Rect::from_min_size(
        vp.rect.min + egui::vec2(anchor.0 as f32, anchor.1 as f32),
        egui::vec2(width.max(66.), lines.len() as f32 * 21. + 8.),
    )
}

pub fn number_screen_rect(vp: &Viewport, kind: &Kind) -> Option<Rect> {
    let (anchor, lines) = number_lines(kind)?;
    Some(number_rect(vp, anchor, &lines))
}

fn numeric_label_rect(vp: &Viewport, point: Point, text: &str) -> Rect {
    Rect::from_center_size(
        vp.screen(point),
        egui::vec2(text.chars().count() as f32 * 10. + 8., 22.),
    )
}

pub fn point_parameter_iteration_label_hit(
    vp: &Viewport,
    doc: &Document,
    id: usize,
    at: Pos2,
) -> bool {
    doc.point_parameter_iteration_labels(id)
        .is_some_and(|labels| {
            labels
                .into_iter()
                .any(|(point, text)| numeric_label_rect(vp, point, &text).contains(at))
        })
}

pub fn number_screen_rect_for_object(vp: &Viewport, doc: &Document, id: usize) -> Option<Rect> {
    number_screen_rect_with_fonts(vp, doc, id, None)
}

pub(crate) fn number_screen_rect_with_fonts(
    vp: &Viewport,
    doc: &Document,
    id: usize,
    ctx: Option<&egui::Context>,
) -> Option<Rect> {
    if table_layout::is_table(doc, id) {
        let fallback;
        let ctx = match ctx {
            Some(ctx) => ctx,
            None => {
                fallback = math_text::font_context(doc);
                &fallback
            }
        };
        return Some(table_layout::layout(vp, doc, id, ctx)?.rect);
    }
    if let Some((point, text)) = doc.point_numeric_label(id) {
        return Some(numeric_label_rect(vp, point, &text));
    }
    let (anchor, lines) = number_lines_for_object(doc, id)?;
    Some(number_rect(vp, anchor, &lines))
}

pub fn mapped_numeric_label_hit(vp: &Viewport, doc: &Document, id: usize, at: Pos2) -> bool {
    let labels = doc.visible_mapped_numeric_label_images();
    mapped_numeric_labels_hit(vp, doc, id, labels.get(&id).map(Vec::as_slice), at)
}

pub fn mapped_numeric_labels_hit(
    vp: &Viewport,
    doc: &Document,
    id: usize,
    labels: Option<&[(Point, String)]>,
    at: Pos2,
) -> bool {
    let size = doc
        .numeric_label_font_state(id)
        .map_or(16., |style| f32::from(style.size_code));
    labels.is_some_and(|labels| {
        labels.iter().any(|(point, text)| {
            Rect::from_center_size(
                vp.screen(*point),
                egui::vec2(text.chars().count() as f32 * size * 0.65, size * 1.1),
            )
            .contains(at)
        })
    })
}
pub fn repeated_polygon_opacity(opacity: u16, paths: f64) -> f32 {
    (1. - (1. - f64::from(opacity) / 65535.).powf(paths)) as f32
}

pub fn circle_iteration_hit(vp: &Viewport, doc: &Document, id: usize, at: Pos2) -> bool {
    doc.circle_iteration_images(id).is_some_and(|circles| {
        circles.into_iter().any(|(center, radius)| {
            (at.distance(vp.screen(center)) - (radius as f32 * vp.scale).abs()).abs() < 7.
        })
    })
}

// Reorder filled region slots; preserve all other drawing and picking order.
fn ordered_region_fills(doc: &Document) -> Vec<&crate::document::Object> {
    let mut polygons: Vec<_> = doc
        .objects()
        .iter()
        .filter(|o| doc.is_displayed(o.id) && o.kind.is_filled_region())
        .collect();
    polygons.sort_by_key(|o| o.interior_order.unwrap_or(0));
    polygons
}

pub fn ordered_picture_ids(doc: &Document) -> Vec<usize> {
    let mut pictures = doc
        .objects()
        .iter()
        .filter(|object| {
            doc.is_displayed(object.id)
                && (matches!(object.kind, Kind::SampledImage(_))
                    || doc.cropped_image(object.id).is_some()
                    || doc.image_instances(object.id).is_some())
        })
        .map(|object| object.id)
        .collect::<Vec<_>>();
    pictures.sort_by(|first, second| {
        match (doc.picture_order(*first), doc.picture_order(*second)) {
            (Some(first_order), Some(second_order)) => first_order
                .cmp(&second_order)
                .then_with(|| first.cmp(second)),
            _ => first.cmp(second),
        }
    });
    pictures
}

pub fn point_iteration_hit(vp: &Viewport, doc: &Document, id: usize, at: Pos2) -> bool {
    doc.mapped_point_binding_images(id).is_some_and(|images| {
        images
            .into_iter()
            .any(|point| vp.screen(point).distance(at) < 11.)
    })
}

pub fn branch_iteration_hit(vp: &Viewport, doc: &Document, id: usize, at: Pos2) -> bool {
    if let Some(disks) = doc.colorized_disk_iteration_images(id) {
        return disks.into_iter().any(|(center, radius, _)| {
            vp.screen(center).distance(at) <= (radius as f32 * vp.scale).abs()
        });
    }
    if let Some(polygons) = doc.polygon_iteration_images(id) {
        return polygons.into_iter().any(|(points, _)| {
            let points = points.into_iter().map(|p| vp.screen(p)).collect::<Vec<_>>();
            point_in_polygon(&points, at)
        });
    }
    if doc
        .mapped_collection_surfaces(id, 125)
        .is_some_and(|surfaces| {
            surfaces.into_iter().any(|surface| {
                let points = surface
                    .points
                    .into_iter()
                    .map(|point| vp.screen(point))
                    .collect::<Vec<_>>();
                point_in_polygon(&points, at)
            })
        })
    {
        return true;
    }
    let near = |a: Pos2, b: Pos2| {
        let delta = b - a;
        let t = if delta.length_sq() > 0. {
            ((at - a).dot(delta) / delta.length_sq()).clamp(0., 1.)
        } else {
            0.
        };
        at.distance(a + delta * t) < 7.
    };
    if doc
        .mapped_collection_strokes(id, 384)
        .is_some_and(|strokes| {
            strokes.into_iter().any(|stroke| {
                clipped_line(
                    vp.screen(stroke.start),
                    vp.screen(stroke.end),
                    stroke.mode,
                    vp.rect,
                )
                .is_some_and(|(a, b)| near(a, b))
            })
        })
    {
        return true;
    }
    if doc
        .branch_segment_iteration_images(id)
        .is_some_and(|images| {
            images
                .into_iter()
                .any(|(a, b)| near(vp.screen(a), vp.screen(b)))
        })
    {
        return true;
    }
    for (images, mode) in [
        (doc.ray_iteration_images(id), LineMode::Ray),
        (doc.line_iteration_images(id), LineMode::Line),
    ] {
        if images.is_some_and(|images| {
            images.into_iter().any(|(a, b)| {
                clipped_line(vp.screen(a), vp.screen(b), mode, vp.rect)
                    .is_some_and(|(a, b)| near(a, b))
            })
        }) {
            return true;
        }
    }
    doc.arc_iteration_images(id, 96).is_some_and(|images| {
        images.into_iter().any(|points| {
            points
                .windows(2)
                .any(|pair| near(vp.screen(pair[0]), vp.screen(pair[1])))
        })
    })
}

pub fn picture_screen_quad(vp: &Viewport, png: &[u8], transform: [f64; 6]) -> Option<[Pos2; 4]> {
    if png.len() < 24 {
        return None;
    }
    let width = u32::from_be_bytes(png[16..20].try_into().ok()?) as f64;
    let height = u32::from_be_bytes(png[20..24].try_into().ok()?) as f64;
    let world = |u: f64, v: f64| Point {
        x: transform[0] * u + transform[1] * v + transform[2],
        y: transform[3] * u + transform[4] * v + transform[5],
    };
    Some([
        vp.screen(world(0., 0.)),
        vp.screen(world(width, 0.)),
        vp.screen(world(width, height)),
        vp.screen(world(0., height)),
    ])
}
pub fn picture_hit(vp: &Viewport, png: &[u8], transform: [f64; 6], at: Pos2) -> bool {
    if png.len() < 24 {
        return false;
    }
    let world = vp.world(at);
    let x = world.x - transform[2];
    let y = world.y - transform[5];
    let det = transform[0] * transform[4] - transform[1] * transform[3];
    if det.abs() < 1e-12 {
        return false;
    }
    let u = (transform[4] * x - transform[1] * y) / det;
    let v = (-transform[3] * x + transform[0] * y) / det;
    let width = u32::from_be_bytes(png[16..20].try_into().unwrap()) as f64;
    let height = u32::from_be_bytes(png[20..24].try_into().unwrap()) as f64;
    u >= 0. && u <= width && v >= 0. && v <= height
}

pub fn point_in_polygon(points: &[Pos2], at: Pos2) -> bool {
    points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .take(points.len())
        .fold(false, |inside, (a, b)| {
            inside
                ^ ((a.y > at.y) != (b.y > at.y)
                    && at.x < (b.x - a.x) * (at.y - a.y) / (b.y - a.y) + a.x)
        })
}

/// Clip a live crop polygon to the source bitmap and return screen/UV vertices.
pub fn cropped_picture_vertices(
    vp: &Viewport,
    png: &[u8],
    transform: [f64; 6],
    polygon: &[Point],
) -> Option<Vec<(Pos2, Pos2)>> {
    let (width, height) = crate::image_records::ImageFile::png_size(png).ok()?;
    let width = f64::from(width);
    let height = f64::from(height);
    let det = transform[0] * transform[4] - transform[1] * transform[3];
    if det.abs() < 1e-12 {
        return None;
    }
    let mut pixels = polygon
        .iter()
        .map(|point| {
            let x = point.x - transform[2];
            let y = point.y - transform[5];
            (
                (transform[4] * x - transform[1] * y) / det,
                (-transform[3] * x + transform[0] * y) / det,
            )
        })
        .collect::<Vec<_>>();
    for (axis, bound, keep_greater) in [
        (0, 0., true),
        (0, width, false),
        (1, 0., true),
        (1, height, false),
    ] {
        if pixels.is_empty() {
            return None;
        }
        let inside = |point: (f64, f64)| {
            let value = if axis == 0 { point.0 } else { point.1 };
            if keep_greater {
                value >= bound
            } else {
                value <= bound
            }
        };
        let intersect = |a: (f64, f64), b: (f64, f64)| {
            let (av, bv) = if axis == 0 { (a.0, b.0) } else { (a.1, b.1) };
            let t = (bound - av) / (bv - av);
            (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
        };
        let mut clipped = Vec::new();
        let mut previous = *pixels.last()?;
        for current in pixels.iter().copied() {
            match (inside(previous), inside(current)) {
                (true, true) => clipped.push(current),
                (true, false) => clipped.push(intersect(previous, current)),
                (false, true) => {
                    clipped.push(intersect(previous, current));
                    clipped.push(current);
                }
                (false, false) => {}
            }
            previous = current;
        }
        pixels = clipped;
    }
    let vertices = pixels
        .into_iter()
        .map(|(u, v)| {
            let world = Point {
                x: transform[0] * u + transform[1] * v + transform[2],
                y: transform[3] * u + transform[4] * v + transform[5],
            };
            (
                vp.screen(world),
                egui::pos2((u / width) as f32, (v / height) as f32),
            )
        })
        .collect::<Vec<_>>();
    (vertices.len() >= 3).then_some(vertices)
}

fn clipped_line(a: Pos2, b: Pos2, mode: LineMode, rect: Rect) -> Option<(Pos2, Pos2)> {
    let d = b - a;
    if d.length_sq() < 1e-8 {
        return None;
    }
    let (mut lo, mut hi) = match mode {
        LineMode::Segment => (0., 1.),
        LineMode::Ray => (0., f32::INFINITY),
        LineMode::Line => (f32::NEG_INFINITY, f32::INFINITY),
    };
    for (origin, delta, min, max) in [
        (a.x, d.x, rect.min.x, rect.max.x),
        (a.y, d.y, rect.min.y, rect.max.y),
    ] {
        if delta.abs() < 1e-8 {
            if origin < min || origin > max {
                return None;
            }
        } else {
            let t0 = (min - origin) / delta;
            let t1 = (max - origin) / delta;
            lo = lo.max(t0.min(t1));
            hi = hi.min(t0.max(t1));
        }
    }
    (lo <= hi && lo.is_finite() && hi.is_finite()).then_some((a + d * lo, a + d * hi))
}

fn frame_viewport_bounds(
    frame: &crate::graph::CoordinateFrame,
    vp: &Viewport,
) -> Option<(f64, f64, f64, f64)> {
    let corners = [
        vp.rect.left_top(),
        vp.rect.right_top(),
        vp.rect.left_bottom(),
        vp.rect.right_bottom(),
    ];
    let mut xmin = f64::INFINITY;
    let mut xmax = f64::NEG_INFINITY;
    let mut ymin = f64::INFINITY;
    let mut ymax = f64::NEG_INFINITY;
    for corner in corners {
        let world = vp.world(corner);
        let p = frame.coordinates(crate::graph::GraphPoint {
            x: world.x,
            y: world.y,
        })?;
        xmin = xmin.min(p.x);
        xmax = xmax.max(p.x);
        ymin = ymin.min(p.y);
        ymax = ymax.max(p.y);
    }
    (xmin.is_finite() && xmax.is_finite() && ymin.is_finite() && ymax.is_finite())
        .then_some((xmin, xmax, ymin, ymax))
}

fn grid_axis_steps(lo: f64, hi: f64) -> impl Iterator<Item = i64> {
    let start = lo as i64;
    let end = hi as i64;
    let interval = ((hi - lo) / 200.).ceil().max(1.) as i64;
    std::iter::successors(Some(start).filter(|&v| v <= end), move |&v| {
        v.checked_add(interval).filter(|&next| next <= end)
    })
}

fn grid_lines_for_frame(doc: &Document, vp: &Viewport, frame_id: usize) -> Vec<(Pos2, Pos2)> {
    let Some(frame) = doc.graph_frame(frame_id) else {
        return Vec::new();
    };
    let Some((xmin, xmax, ymin, ymax)) = frame_viewport_bounds(&frame, vp) else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    let bounds = [
        (xmin.floor() - 1., xmax.ceil() + 1.),
        (ymin.floor() - 1., ymax.ceil() + 1.),
    ];
    for (axis, &(lo, hi)) in bounds.iter().enumerate() {
        for value in grid_axis_steps(lo, hi) {
            let pair = if axis == 0 {
                (
                    frame.world(value as f64, ymin - 1.),
                    frame.world(value as f64, ymax + 1.),
                )
            } else {
                (
                    frame.world(xmin - 1., value as f64),
                    frame.world(xmax + 1., value as f64),
                )
            };
            if let (Some(a), Some(b)) = pair
                && let Some(line) = clipped_line(
                    vp.screen(Point { x: a.x, y: a.y }),
                    vp.screen(Point { x: b.x, y: b.y }),
                    LineMode::Line,
                    vp.rect,
                )
            {
                lines.push(line);
            }
        }
    }
    lines
}

fn polar_unit_96() -> &'static [(f64, f64); 97] {
    static TABLE: std::sync::OnceLock<[(f64, f64); 97]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        std::array::from_fn(|sample| {
            let angle = std::f64::consts::TAU * sample as f64 / 96.;
            let (sin, cos) = angle.sin_cos();
            (cos, sin)
        })
    })
}

fn polar_grid_for_frame(
    doc: &Document,
    vp: &Viewport,
    frame_id: usize,
) -> (Vec<Vec<Pos2>>, Vec<Pos2>) {
    let Some(frame) = doc.graph_frame(frame_id) else {
        return (Vec::new(), Vec::new());
    };
    let mut radius: f64 = 0.0;
    for corner in [
        vp.rect.left_top(),
        vp.rect.right_top(),
        vp.rect.left_bottom(),
        vp.rect.right_bottom(),
    ] {
        let at = vp.world(corner);
        if let Some(point) = frame.coordinates(crate::graph::GraphPoint { x: at.x, y: at.y }) {
            radius = radius.max(point.x.hypot(point.y));
        }
    }
    if !radius.is_finite() {
        return (Vec::new(), Vec::new());
    }
    let radius = radius.ceil().min(200.) as usize;
    let unit = polar_unit_96();
    let mut paths = Vec::with_capacity(radius + 24);
    let mut dots = Vec::new();
    for r in 1..=radius {
        let rf = r as f64;
        let mut circle = Vec::with_capacity(97);
        for &(cos, sin) in unit {
            if let Some(at) = frame.world(rf * cos, rf * sin) {
                circle.push(vp.screen(Point { x: at.x, y: at.y }));
            }
        }
        if circle.len() == 97 {
            paths.push(circle);
        }
        for spoke in 0..24 {
            let (cos, sin) = unit[spoke * 4];
            if let Some(at) = frame.world(rf * cos, rf * sin) {
                let screen = vp.screen(Point { x: at.x, y: at.y });
                if vp.rect.contains(screen) {
                    dots.push(screen);
                }
            }
        }
    }
    let origin = vp.screen(Point {
        x: frame.origin.x,
        y: frame.origin.y,
    });
    let max_r = radius as f64;
    for spoke in 0..24 {
        let (cos, sin) = unit[spoke * 4];
        if let Some(at) = frame.world(max_r * cos, max_r * sin) {
            paths.push(vec![origin, vp.screen(Point { x: at.x, y: at.y })]);
        }
    }
    (paths, dots)
}

fn square_grid_points_for_frame(doc: &Document, vp: &Viewport, frame_id: usize) -> Vec<Pos2> {
    let Some(frame) = doc.graph_frame(frame_id) else {
        return Vec::new();
    };
    let Some((xmin, xmax, ymin, ymax)) = frame_viewport_bounds(&frame, vp) else {
        return Vec::new();
    };
    let (x_lo, x_hi) = (xmin.floor() - 1., xmax.ceil() + 1.);
    let (y_lo, y_hi) = (ymin.floor() - 1., ymax.ceil() + 1.);
    let mut points = Vec::new();
    for gx in grid_axis_steps(x_lo, x_hi) {
        for gy in grid_axis_steps(y_lo, y_hi) {
            if let Some(world) = frame.world(gx as f64, gy as f64) {
                let screen = vp.screen(Point {
                    x: world.x,
                    y: world.y,
                });
                if vp.rect.contains(screen) {
                    points.push(screen);
                }
            }
        }
    }
    points
}

#[derive(Default)]
struct GridGeometry {
    lines: Vec<(Pos2, Pos2)>,
    polar_paths: Vec<Vec<Pos2>>,
    dots: Vec<Pos2>,
    selected_lines: Vec<(Pos2, Pos2)>,
    selected_polar_paths: Vec<Vec<Pos2>>,
    selected_dots: Vec<Pos2>,
}

fn grid_geometry(doc: &Document, vp: &Viewport) -> GridGeometry {
    let mut geometry = GridGeometry::default();
    for object in doc.objects().iter().filter(|object| {
        matches!(object.kind, Kind::CoordinateSystem(_, _)) && doc.is_displayed(object.id)
    }) {
        let (form, dotted) = doc
            .frame_styles
            .get(&object.id)
            .copied()
            .unwrap_or((doc.grid_form[object.page], doc.grid_dotted[object.page]));
        let selected = doc.selected.contains(&object.id);
        if form == GridForm::Polar {
            let (paths, dots) = polar_grid_for_frame(doc, vp, object.id);
            if dotted {
                if selected {
                    geometry.selected_dots.extend(dots);
                } else {
                    geometry.dots.extend(dots);
                }
            } else {
                if selected {
                    geometry.selected_polar_paths.extend(paths);
                } else {
                    geometry.polar_paths.extend(paths);
                }
            }
        } else if dotted {
            let dots = square_grid_points_for_frame(doc, vp, object.id);
            if selected {
                geometry.selected_dots.extend(dots);
            } else {
                geometry.dots.extend(dots);
            }
        } else {
            let lines = grid_lines_for_frame(doc, vp, object.id);
            if selected {
                geometry.selected_lines.extend(lines);
            } else {
                geometry.lines.extend(lines);
            }
        }
    }
    geometry
}

type AxisTick = (Pos2, Pos2, bool);
type AxisLabel = (Pos2, String, bool);

fn defined_axis_annotations(doc: &Document, vp: &Viewport) -> (Vec<AxisTick>, Vec<AxisLabel>) {
    let mut ticks = Vec::new();
    let mut labels = Vec::new();
    for object in doc.objects().iter().filter(|object| {
        matches!(object.kind, Kind::CoordinateSystem(_, _)) && doc.is_displayed(object.id)
    }) {
        let Kind::CoordinateSystem(x_axis, y_axis) = object.kind else {
            continue;
        };
        let x_kind = x_axis
            .checked_sub(1)
            .and_then(|id| doc.objects().get(id))
            .map(|axis| &axis.kind);
        let circle_defined = matches!(x_kind, Some(Kind::CircleAxis(_, 1 | 0x1_0001)));
        let distance_defined = matches!(x_kind, Some(Kind::DistanceAxis(_, _, 1 | 0x1_0001)));
        if !circle_defined && !distance_defined {
            continue;
        }
        let Some(frame) = doc.graph_frame(object.id) else {
            continue;
        };
        let center = vp.screen(Point {
            x: frame.origin.x,
            y: frame.origin.y,
        });
        let x_unit = vp
            .screen(Point {
                x: frame.x_unit.x,
                y: frame.x_unit.y,
            })
            .distance(center);
        let y_unit = vp
            .screen(Point {
                x: frame.y_unit.x,
                y: frame.y_unit.y,
            })
            .distance(center);
        if !x_unit.is_finite() || x_unit < 1. || !y_unit.is_finite() || y_unit < 1. {
            continue;
        }
        let divisions = |unit: f32| {
            if unit >= 50. {
                10
            } else if unit >= 20. {
                5
            } else {
                1
            }
        };
        let x_divisions = divisions(x_unit);
        let y_divisions = divisions(y_unit);
        let x_spacing = x_unit / x_divisions as f32;
        let y_spacing = y_unit / y_divisions as f32;
        if !x_spacing.is_finite() || x_spacing < 1. || !y_spacing.is_finite() || y_spacing < 1. {
            continue;
        }
        let selected_x = doc.selected.contains(&x_axis);
        let selected_y = doc.selected.contains(&y_axis);
        let first_x = (((vp.rect.min.x - center.x) / x_spacing).ceil() as i32).max(-1000);
        let last_x = (((vp.rect.max.x - center.x) / x_spacing).floor() as i32).min(1000);
        let first_y = (((center.y - vp.rect.max.y) / y_spacing).ceil() as i32).max(-1000);
        let last_y = (((center.y - vp.rect.min.y) / y_spacing).floor() as i32).min(1000);
        if doc.is_displayed(x_axis) && vp.rect.min.y <= center.y && center.y <= vp.rect.max.y {
            for i in first_x..=last_x {
                if i == 0 {
                    continue;
                }
                let at = egui::pos2(center.x + i as f32 * x_spacing, center.y);
                ticks.push((
                    at + egui::vec2(0., -4.),
                    at + egui::vec2(0., 4.),
                    selected_x,
                ));
                let x_label_multiple = if circle_defined {
                    2 * x_divisions
                } else if x_unit >= 160. {
                    x_divisions / 2
                } else if x_unit >= 80. {
                    x_divisions
                } else {
                    2 * x_divisions
                };
                if !doc.axis_uses_pi_labels(x_axis).unwrap_or(false)
                    && x_label_multiple > 0
                    && i % x_label_multiple == 0
                    && x_unit >= 30.
                {
                    let label_at = at + egui::vec2(0., 8.);
                    if vp.rect.contains(label_at) {
                        let value = i as f32 / x_divisions as f32;
                        labels.push((
                            label_at,
                            if i % x_divisions == 0 {
                                format!("{}", i / x_divisions)
                            } else {
                                format!("{value:.1}")
                            },
                            false,
                        ));
                    }
                }
            }
        }
        if doc.is_displayed(y_axis) && vp.rect.min.x <= center.x && center.x <= vp.rect.max.x {
            for i in first_y..=last_y {
                if i == 0 {
                    continue;
                }
                let at = egui::pos2(center.x, center.y - i as f32 * y_spacing);
                ticks.push((
                    at + egui::vec2(-4., 0.),
                    at + egui::vec2(4., 0.),
                    selected_y,
                ));
                if !doc.axis_uses_pi_labels(y_axis).unwrap_or(false)
                    && y_divisions % 2 == 0
                    && i % (y_divisions / 2) == 0
                    && y_unit >= 80.
                {
                    let label_at = at + egui::vec2(-8., 0.);
                    if vp.rect.contains(label_at) {
                        let value = i as f32 / y_divisions as f32;
                        labels.push((
                            label_at,
                            if i % y_divisions == 0 {
                                format!("{}", i / y_divisions)
                            } else {
                                format!("{value:.1}")
                            },
                            true,
                        ));
                    }
                }
            }
        }
    }
    (ticks, labels)
}

pub fn defined_axis_labels(doc: &Document, vp: &Viewport) -> Vec<(Pos2, String, bool)> {
    defined_axis_annotations(doc, vp).1
}

pub fn trigonometric_axis_labels(doc: &Document, vp: &Viewport) -> Vec<(Pos2, String, bool)> {
    let mut labels = Vec::new();
    for object in doc.objects().iter().filter(|object| {
        matches!(object.kind, Kind::CoordinateSystem(_, _)) && doc.is_displayed(object.id)
    }) {
        let Kind::CoordinateSystem(x_axis, y_axis) = object.kind else {
            continue;
        };
        let Some(frame) = doc.graph_frame(object.id) else {
            continue;
        };
        let origin = vp.screen(Point {
            x: frame.origin.x,
            y: frame.origin.y,
        });
        for (axis, vertical) in [(x_axis, false), (y_axis, true)] {
            if !doc.is_displayed(axis) || doc.axis_uses_pi_labels(axis) != Some(true) {
                continue;
            }
            let Some(next) = frame.world(
                if vertical { 0. } else { std::f64::consts::PI },
                if vertical { std::f64::consts::PI } else { 0. },
            ) else {
                continue;
            };
            let spacing = vp
                .screen(Point {
                    x: next.x,
                    y: next.y,
                })
                .distance(origin);
            if !spacing.is_finite() || spacing <= 0. {
                continue;
            }
            let interval = (45. / spacing).ceil().max(1.) as i32;
            for multiple in -64_i32..=64 {
                if multiple == 0 || multiple % interval != 0 {
                    continue;
                }
                let Some(at) = frame.world(
                    if vertical {
                        0.
                    } else {
                        multiple as f64 * std::f64::consts::PI
                    },
                    if vertical {
                        multiple as f64 * std::f64::consts::PI
                    } else {
                        0.
                    },
                ) else {
                    continue;
                };
                let at = vp.screen(Point { x: at.x, y: at.y })
                    + if vertical {
                        egui::vec2(-8., 0.)
                    } else {
                        egui::vec2(0., 8.)
                    };
                if !vp.rect.contains(at) {
                    continue;
                }
                let magnitude = multiple.abs();
                let label = format!(
                    "{}{}π",
                    if multiple < 0 { "−" } else { "" },
                    if magnitude == 1 {
                        String::new()
                    } else {
                        magnitude.to_string()
                    }
                );
                labels.push((at, label, vertical));
            }
        }
    }
    labels
}

pub fn polygon_triangles(points: &[Pos2]) -> Vec<[usize; 3]> {
    let n = points.len();
    if n < 3 {
        return Vec::new();
    }
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let signed_area: f32 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .take(n)
        .map(|(a, b)| a.x * b.y - b.x * a.y)
        .sum();
    let winding = signed_area.signum();
    if winding != 0.0
        && (0..n).all(|i| {
            cross(points[(i + n - 1) % n], points[i], points[(i + 1) % n]) * winding >= -1e-5
        })
    {
        return (1..n - 1).map(|i| [0, i, i + 1]).collect();
    }
    let mut remaining: Vec<usize> = (0..n).collect();
    let mut triangles = Vec::with_capacity(n - 2);
    let mut progress = true;
    while remaining.len() >= 3 && progress {
        let len = remaining.len();
        let ear = (0..len).find_map(|i| {
            let prev = (i + len - 1) % len;
            let next = (i + 1) % len;
            let a = points[remaining[prev]];
            let b = points[remaining[i]];
            let c = points[remaining[next]];
            if cross(a, b, c) * winding <= 1e-4 {
                return None;
            }
            let has_inner = remaining.iter().enumerate().any(|(j, &vertex)| {
                if j == i || j == next || j == prev {
                    return false;
                }
                let p = points[vertex];
                cross(a, b, p) * winding >= -1e-4
                    && cross(b, c, p) * winding >= -1e-4
                    && cross(c, a, p) * winding >= -1e-4
            });
            (!has_inner).then_some((i, [remaining[prev], remaining[i], remaining[next]]))
        });
        if let Some((index, triangle)) = ear {
            triangles.push(triangle);
            remaining.remove(index);
        } else {
            progress = false;
        }
    }
    triangles
}

#[derive(Clone)]
pub enum TraceMark {
    Point(Point, RgbColor),
    Straight(Point, Point, LineMode, RgbColor),
    Circle(Point, f64, RgbColor),
    Arc(Vec<Point>, RgbColor),
    Polygon(Vec<Point>, RgbColor),
    Strokes(Vec<crate::document::LocusStroke>),
}

#[derive(Clone)]
pub struct TraceSample {
    pub mark: TraceMark,
    pub created_at: std::time::Instant,
}

impl TraceSample {
    pub fn new(mark: TraceMark) -> Self {
        Self {
            mark,
            created_at: std::time::Instant::now(),
        }
    }
}
