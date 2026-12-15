//! Freehand marker pen ink annotations and eraser (per-page canvas overlay).

use crate::render::Viewport;
use sketchpad_engine::document::Point;
use std::fmt::Write as _;

const MIN_INK_WIDTH: f32 = 1.0;
const MAX_INK_WIDTH: f32 = 12.0;
const MIN_SAMPLE_DIST_SQ: f64 = 1.5 * 1.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InkSmoothing {
    Freehand,
    Smooth,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct InkWidth(f32);

impl InkWidth {
    pub(super) fn new(px: f32) -> Self {
        let clamped = if px.is_finite() {
            px.clamp(MIN_INK_WIDTH, MAX_INK_WIDTH)
        } else {
            2.5
        };
        Self(clamped)
    }

    pub(super) fn px(self) -> f32 {
        self.0
    }
}

impl Default for InkWidth {
    fn default() -> Self {
        Self(2.5)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct InkStroke {
    pub page: usize,
    pub color: [u8; 3],
    pub width: InkWidth,
    pub smoothing: InkSmoothing,
    pub points: Vec<Point>,
}

impl InkStroke {
    pub(super) fn rendered_points(&self) -> Vec<Point> {
        match self.smoothing {
            InkSmoothing::Freehand => self.points.clone(),
            InkSmoothing::Smooth => smooth_polyline(&self.points, 2),
        }
    }

    pub(super) fn hits(&self, target: Point, tolerance: f64) -> bool {
        let tol_sq = tolerance * tolerance;
        match self.points.as_slice() {
            [] => false,
            [only] => dist_sq(*only, target) <= tol_sq,
            pts => pts
                .windows(2)
                .any(|seg| point_segment_dist_sq(target, seg[0], seg[1]) <= tol_sq),
        }
    }
}

pub(super) struct InkLayer {
    strokes: Vec<InkStroke>,
    active: Option<InkStroke>,
    erasing_snapshot_taken: bool,
    undo_stack: Vec<Vec<InkStroke>>,
    redo_stack: Vec<Vec<InkStroke>>,
    pub color: [u8; 3],
    pub width: InkWidth,
    pub smoothing: InkSmoothing,
}

impl Default for InkLayer {
    fn default() -> Self {
        Self {
            strokes: Vec::new(),
            active: None,
            erasing_snapshot_taken: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            color: [210, 35, 35],
            width: InkWidth::default(),
            smoothing: InkSmoothing::Smooth,
        }
    }
}

impl InkLayer {
    pub(super) fn begin_stroke(&mut self, page: usize, start: Point) {
        self.active = Some(InkStroke {
            page,
            color: self.color,
            width: self.width,
            smoothing: self.smoothing,
            points: vec![start],
        });
    }

    pub(super) fn extend_stroke(&mut self, next: Point) {
        if let Some(stroke) = &mut self.active
            && stroke
                .points
                .last()
                .is_none_or(|&prev| dist_sq(prev, next) >= MIN_SAMPLE_DIST_SQ)
        {
            stroke.points.push(next);
        }
    }

    pub(super) fn finish_stroke(&mut self) -> bool {
        let Some(stroke) = self.active.take() else {
            return false;
        };
        if stroke.points.is_empty() {
            return false;
        }
        self.push_undo_snapshot();
        self.strokes.push(stroke);
        true
    }

    pub(super) fn cancel_active(&mut self) {
        self.active = None;
        self.erasing_snapshot_taken = false;
    }

    pub(super) fn begin_erase(&mut self) {
        self.erasing_snapshot_taken = false;
    }

    pub(super) fn erase_at(&mut self, page: usize, target: Point, tolerance: f64) -> usize {
        let hits_any = self
            .strokes
            .iter()
            .any(|stroke| stroke.page == page && stroke.hits(target, tolerance));
        if !hits_any {
            return 0;
        }
        if !self.erasing_snapshot_taken {
            self.push_undo_snapshot();
            self.erasing_snapshot_taken = true;
        }
        let before = self.strokes.len();
        self.strokes
            .retain(|stroke| stroke.page != page || !stroke.hits(target, tolerance));
        before - self.strokes.len()
    }

    pub(super) fn finish_erase(&mut self) {
        self.erasing_snapshot_taken = false;
    }

    pub(super) fn clear_page(&mut self, page: usize) -> usize {
        let count = self.strokes.iter().filter(|s| s.page == page).count();
        if count == 0 {
            return 0;
        }
        self.push_undo_snapshot();
        self.strokes.retain(|s| s.page != page);
        count
    }

    pub(super) fn undo(&mut self) -> bool {
        let Some(previous) = self.undo_stack.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.strokes, previous);
        self.redo_stack.push(current);
        true
    }

    pub(super) fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        let current = std::mem::replace(&mut self.strokes, next);
        self.undo_stack.push(current);
        true
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub(super) fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub(super) fn page_stroke_count(&self, page: usize) -> usize {
        self.strokes.iter().filter(|s| s.page == page).count()
    }

    pub(super) fn is_drawing(&self) -> bool {
        self.active.is_some()
    }

    pub(super) fn paint(&self, painter: &egui::Painter, vp: &Viewport, page: usize) {
        let draw_one = |stroke: &InkStroke| {
            let color = egui::Color32::from_rgb(stroke.color[0], stroke.color[1], stroke.color[2]);
            let width = stroke.width.px();
            let pts = stroke.rendered_points();
            match pts.as_slice() {
                [] => {}
                [only] => {
                    painter.circle_filled(vp.screen(*only), (width * 0.5).max(1.2), color);
                }
                many => {
                    let screen_pts: Vec<egui::Pos2> = many.iter().map(|&p| vp.screen(p)).collect();
                    painter.add(egui::Shape::line(
                        screen_pts,
                        egui::Stroke::new(width, color),
                    ));
                }
            }
        };
        for stroke in self.strokes.iter().filter(|s| s.page == page) {
            draw_one(stroke);
        }
        if let Some(active) = self.active.as_ref().filter(|s| s.page == page) {
            draw_one(active);
        }
    }

    pub(super) fn svg_overlay(&self, vp: &Viewport, page: usize) -> String {
        let mut out = String::new();
        for stroke in self.strokes.iter().filter(|s| s.page == page) {
            let color = format!(
                "#{:02x}{:02x}{:02x}",
                stroke.color[0], stroke.color[1], stroke.color[2]
            );
            let width = stroke.width.px();
            let pts = stroke.rendered_points();
            match pts.as_slice() {
                [] => {}
                [only] => {
                    let p = vp.screen(*only);
                    let _ = writeln!(
                        out,
                        "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"{:.2}\" fill=\"{color}\"/>",
                        p.x,
                        p.y,
                        (width * 0.5).max(1.2)
                    );
                }
                many => {
                    let coords = many
                        .iter()
                        .map(|&p| {
                            let s = vp.screen(p);
                            format!("{:.2},{:.2}", s.x, s.y)
                        })
                        .collect::<Vec<_>>()
                        .join(" ");
                    let _ = writeln!(
                        out,
                        "<polyline fill=\"none\" stroke=\"{color}\" stroke-width=\"{width:.2}\" stroke-linecap=\"round\" stroke-linejoin=\"round\" points=\"{coords}\"/>"
                    );
                }
            }
        }
        out
    }

    fn push_undo_snapshot(&mut self) {
        self.undo_stack.push(self.strokes.clone());
        self.redo_stack.clear();
    }
}

/// Chaikin corner-cutting subdivision that preserves the start and end points.
pub(super) fn smooth_polyline(points: &[Point], iterations: usize) -> Vec<Point> {
    if points.len() < 3 || iterations == 0 {
        return points.to_vec();
    }
    (0..iterations).fold(points.to_vec(), |current, _| {
        let mut next = Vec::with_capacity(current.len() * 2);
        next.push(current[0]);
        for pair in current.windows(2) {
            let a = pair[0];
            let b = pair[1];
            next.push(Point {
                x: 0.75 * a.x + 0.25 * b.x,
                y: 0.75 * a.y + 0.25 * b.y,
            });
            next.push(Point {
                x: 0.25 * a.x + 0.75 * b.x,
                y: 0.25 * a.y + 0.75 * b.y,
            });
        }
        if let Some(&last) = current.last() {
            next.push(last);
        }
        next
    })
}

fn dist_sq(a: Point, b: Point) -> f64 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    dx * dx + dy * dy
}

fn point_segment_dist_sq(p: Point, a: Point, b: Point) -> f64 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-12 {
        return dist_sq(p, a);
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len_sq).clamp(0.0, 1.0);
    let proj = Point {
        x: a.x + t * dx,
        y: a.y + t * dy,
    };
    dist_sq(p, proj)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaikin_smoothing_preserves_endpoints_and_increases_detail() {
        let pts = vec![
            Point { x: 0.0, y: 0.0 },
            Point { x: 10.0, y: 20.0 },
            Point { x: 20.0, y: 0.0 },
        ];
        let smoothed = smooth_polyline(&pts, 2);
        assert!(smoothed.len() > pts.len());
        assert_eq!(smoothed.first(), pts.first());
        assert_eq!(smoothed.last(), pts.last());
    }

    #[test]
    fn ink_layer_draws_erases_clears_and_undoes_per_page() {
        let mut layer = InkLayer::default();
        layer.begin_stroke(0, Point { x: 0.0, y: 0.0 });
        layer.extend_stroke(Point { x: 50.0, y: 0.0 });
        assert!(layer.finish_stroke());

        layer.begin_stroke(1, Point { x: 0.0, y: 0.0 });
        layer.extend_stroke(Point { x: 50.0, y: 0.0 });
        assert!(layer.finish_stroke());

        assert_eq!(layer.page_stroke_count(0), 1);
        assert_eq!(layer.page_stroke_count(1), 1);

        // Erasing near (25, 2) on page 0 removes only page 0's stroke.
        layer.begin_erase();
        let removed = layer.erase_at(0, Point { x: 25.0, y: 2.0 }, 5.0);
        layer.finish_erase();
        assert_eq!(removed, 1);
        assert_eq!(layer.page_stroke_count(0), 0);
        assert_eq!(layer.page_stroke_count(1), 1);

        // Undo restores the erased stroke; redo removes it again.
        assert!(layer.undo());
        assert_eq!(layer.page_stroke_count(0), 1);
        assert!(layer.redo());
        assert_eq!(layer.page_stroke_count(0), 0);

        // Clear page 1 leaves page 0 untouched.
        assert_eq!(layer.clear_page(1), 1);
        assert_eq!(layer.page_stroke_count(1), 0);
    }

    #[test]
    fn ink_width_clamps_non_finite_and_out_of_range() {
        assert_eq!(InkWidth::new(0.0).px(), MIN_INK_WIDTH);
        assert_eq!(InkWidth::new(99.0).px(), MAX_INK_WIDTH);
        assert_eq!(InkWidth::new(f32::NAN).px(), 2.5);
    }

    #[test]
    fn svg_overlay_renders_polylines_for_active_page_only() {
        let mut layer = InkLayer {
            smoothing: InkSmoothing::Freehand,
            ..Default::default()
        };
        layer.begin_stroke(0, Point { x: 10.0, y: 20.0 });
        layer.extend_stroke(Point { x: 30.0, y: 40.0 });
        layer.finish_stroke();
        layer.begin_stroke(1, Point { x: 5.0, y: 5.0 });
        layer.finish_stroke();

        let vp = Viewport {
            rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 200.0)),
            scale: 1.0,
            center: Point { x: 100.0, y: 100.0 },
        };
        let svg0 = layer.svg_overlay(&vp, 0);
        assert!(svg0.contains("<polyline"));
        assert!(!svg0.contains("<circle"));
        let svg1 = layer.svg_overlay(&vp, 1);
        assert!(svg1.contains("<circle"));
        assert!(!svg1.contains("<polyline"));
    }
}
