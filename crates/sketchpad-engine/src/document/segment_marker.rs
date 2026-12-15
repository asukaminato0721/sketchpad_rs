//! Presentation geometry and editing for native segment congruence and direction marks.
use super::kind::is_segment_kind;
use super::{Document, Kind, LineMode, Object, Point};
use sketchpad_format::record_kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentMarkerStyle {
    Ticks(u16),
    ArrowForward,
    ArrowBackward,
}

impl SegmentMarkerStyle {
    pub fn from_kind(kind: &Kind) -> Option<Self> {
        match *kind {
            Kind::SegmentMarker { count, .. } if (1..=3).contains(&count) => {
                Some(Self::Ticks(count))
            }
            Kind::SegmentArrow { forward, .. } => Some(if forward {
                Self::ArrowForward
            } else {
                Self::ArrowBackward
            }),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Ticks(1) => Self::Ticks(2),
            Self::Ticks(2) => Self::Ticks(3),
            Self::Ticks(_) => Self::ArrowForward,
            Self::ArrowForward => Self::ArrowBackward,
            Self::ArrowBackward => Self::Ticks(1),
        }
    }

    fn to_kind(self, host: usize, parameter: f64) -> Result<Kind, String> {
        match self {
            Self::Ticks(count) if (1..=3).contains(&count) => Ok(Kind::SegmentMarker {
                host,
                parameter,
                count,
            }),
            Self::Ticks(_) => Err("Segment tick count must be 1, 2, or 3".into()),
            Self::ArrowForward => Ok(Kind::SegmentArrow {
                host,
                parameter,
                forward: true,
            }),
            Self::ArrowBackward => Ok(Kind::SegmentArrow {
                host,
                parameter,
                forward: false,
            }),
        }
    }
}

pub(super) fn arrow_host_supported(
    objects: &[Object],
    host: usize,
    page: usize,
    before: usize,
) -> bool {
    host < before
        && host
            .checked_sub(1)
            .and_then(|index| objects.get(index))
            .is_some_and(|object| {
                !object.deleted
                    && object.page == page
                    && (is_segment_kind(&object.kind)
                        || matches!(object.kind, Kind::SampledMapped(_))
                            && super::curve_points::supported(objects, host, page, before))
            })
}

impl Document {
    pub fn add_segment_marker(
        &mut self,
        host: usize,
        parameter: f64,
        style: SegmentMarkerStyle,
    ) -> Result<usize, String> {
        if !parameter.is_finite() {
            return Err("Segment marker position must be finite".into());
        }
        let valid_host = host
            .checked_sub(1)
            .and_then(|index| self.objects.get(index))
            .is_some_and(|object| {
                !object.deleted && object.page == self.active_page && is_segment_kind(&object.kind)
            });
        if !valid_host {
            return Err("Segment markers require a live segment on this page".into());
        }
        let kind = style.to_kind(host, parameter.clamp(0.0, 1.0))?;
        self.transaction(|doc| Ok(doc.add(kind)))
    }

    pub fn set_segment_marker_style(
        &mut self,
        id: usize,
        style: SegmentMarkerStyle,
    ) -> Result<(), String> {
        let object = self
            .objects
            .get(id.checked_sub(1).ok_or("Invalid marker ID")?)
            .ok_or("Unknown marker ID")?;
        if object.deleted || object.page != self.active_page {
            return Err("Select a marker on the current page".into());
        }
        let (host, parameter) = match object.kind {
            Kind::SegmentMarker {
                host, parameter, ..
            }
            | Kind::SegmentArrow {
                host, parameter, ..
            } => (host, parameter),
            _ => return Err("Select a segment marker".into()),
        };
        let next_kind = style.to_kind(host, parameter)?;
        self.transaction(|doc| {
            doc.objects.edit(id - 1).kind = next_kind;
            Ok(())
        })
    }

    pub fn cycle_segment_marker(&mut self, id: usize) -> Result<SegmentMarkerStyle, String> {
        let current = self
            .objects
            .get(id.checked_sub(1).ok_or("Invalid marker ID")?)
            .and_then(|object| SegmentMarkerStyle::from_kind(&object.kind))
            .ok_or("Select a segment marker")?;
        let next = current.next();
        self.set_segment_marker_style(id, next)?;
        Ok(next)
    }

    pub fn move_segment_marker(&mut self, id: usize, world: Point) -> bool {
        if !world.x.is_finite() || !world.y.is_finite() {
            return false;
        }
        let Some(object) = id.checked_sub(1).and_then(|index| self.objects.get(index)) else {
            return false;
        };
        if object.deleted || object.page != self.active_page {
            return false;
        }
        let host = match object.kind {
            Kind::SegmentMarker { host, .. } | Kind::SegmentArrow { host, .. } => host,
            _ => return false,
        };
        let Some((start, end, LineMode::Segment)) = self.line_points(host) else {
            return false;
        };
        let dx = end.x - start.x;
        let dy = end.y - start.y;
        let len_sq = dx * dx + dy * dy;
        if !len_sq.is_finite() || len_sq <= 1e-12 {
            return false;
        }
        let parameter =
            (((world.x - start.x) * dx + (world.y - start.y) * dy) / len_sq).clamp(0.05, 0.95);
        match &mut self.objects.edit(id - 1).kind {
            Kind::SegmentMarker {
                parameter: slot, ..
            }
            | Kind::SegmentArrow {
                parameter: slot, ..
            } => {
                *slot = parameter;
                self.dirty = true;
                true
            }
            _ => false,
        }
    }

    pub(super) fn patch_segment_markers(&self, mut bytes: Vec<u8>) -> Result<Vec<u8>, String> {
        let has_markers = self.objects.iter().any(|object| {
            !object.deleted
                && matches!(
                    object.kind,
                    Kind::SegmentMarker { .. } | Kind::SegmentArrow { .. }
                )
        });
        if !has_markers {
            return Ok(bytes);
        }
        let rs = super::records(&bytes)?;
        let mut objects = self.objects.iter().filter(|object| !object.deleted);
        let mut current: Option<(f64, u32, u32)> = None;
        for record in super::embedded_tools::document_records(&rs) {
            if record.kind == record_kind::GOBJ_HEADER {
                current = objects.next().and_then(|object| match object.kind {
                    Kind::SegmentMarker {
                        parameter, count, ..
                    } => Some((parameter, u32::from(count), 1u32)),
                    Kind::SegmentArrow {
                        parameter, forward, ..
                    } => Some((parameter, 0x0001_0001u32, u32::from(forward))),
                    _ => None,
                });
            } else if record.kind == record_kind::SEGMENT_MARKER
                && record.data.len() == 16
                && let Some((parameter, marker_kind, marker_tail)) = current
            {
                bytes[record.data.start..record.data.start + 8]
                    .copy_from_slice(&parameter.to_le_bytes());
                bytes[record.data.start + 8..record.data.start + 12]
                    .copy_from_slice(&marker_kind.to_le_bytes());
                bytes[record.data.start + 12..record.data.start + 16]
                    .copy_from_slice(&marker_tail.to_le_bytes());
            } else if record.kind == record_kind::GOBJ_END {
                current = None;
            }
        }
        Ok(bytes)
    }
    /// Native ticks are fourteen units long and adjacent ticks are spaced six
    /// units along the host. Direction arrows use ten-unit arms. All dimensions
    /// are independent of host length.
    pub fn segment_marker_strokes(&self, id: usize) -> Option<Vec<[Point; 2]>> {
        let object = self.objects.get(id.checked_sub(1)?)?;
        if object.deleted {
            return None;
        }
        let (host, parameter, marker) = match object.kind {
            Kind::SegmentMarker {
                host,
                parameter,
                count,
            } if (1..=3).contains(&count) => (host, parameter, Ok(count)),
            Kind::SegmentArrow {
                host,
                parameter,
                forward,
            } => (host, parameter, Err(forward)),
            _ => return None,
        };
        if !parameter.is_finite() {
            return None;
        }
        let (center, tangent) = match marker {
            Ok(_) => self.segment_marker_frame(host, parameter)?,
            Err(_) => self.direction_arrow_frame(host, parameter)?,
        };
        let normal = Point {
            x: -tangent.y,
            y: tangent.x,
        };
        match marker {
            Ok(count) => Some(
                (0..count)
                    .map(|index| {
                        let offset = (f64::from(index) - f64::from(count - 1) / 2.) * 6.;
                        let at = Point {
                            x: center.x + tangent.x * offset,
                            y: center.y + tangent.y * offset,
                        };
                        [
                            Point {
                                x: at.x - normal.x * 7.,
                                y: at.y - normal.y * 7.,
                            },
                            Point {
                                x: at.x + normal.x * 7.,
                                y: at.y + normal.y * 7.,
                            },
                        ]
                    })
                    .collect(),
            ),
            Err(forward) => {
                let direction = if forward { 1. } else { -1. };
                let back = Point {
                    x: center.x - tangent.x * direction * 10.,
                    y: center.y - tangent.y * direction * 10.,
                };
                Some(vec![
                    [
                        center,
                        Point {
                            x: back.x + normal.x * 10.,
                            y: back.y + normal.y * 10.,
                        },
                    ],
                    [
                        center,
                        Point {
                            x: back.x - normal.x * 10.,
                            y: back.y - normal.y * 10.,
                        },
                    ],
                ])
            }
        }
    }

    fn segment_marker_frame(&self, host: usize, parameter: f64) -> Option<(Point, Point)> {
        let (start, end, LineMode::Segment) = self.line_points(host)? else {
            return None;
        };
        let dx = end.x - start.x;
        let dy = end.y - start.y;
        let length = dx.hypot(dy);
        if !length.is_finite() || length <= 1e-9 {
            return None;
        }
        Some((
            Point {
                x: start.x + dx * parameter,
                y: start.y + dy * parameter,
            },
            Point {
                x: dx / length,
                y: dy / length,
            },
        ))
    }

    fn direction_arrow_frame(&self, host: usize, parameter: f64) -> Option<(Point, Point)> {
        if let Some(frame) = self.segment_marker_frame(host, parameter) {
            return Some(frame);
        }
        if !matches!(
            self.objects.get(host.checked_sub(1)?)?.kind,
            Kind::SampledMapped(_)
        ) {
            return None;
        }
        let mut curve = super::point_curve::PointCurve::new(self, host)?;
        let center = curve.at_literal(parameter)?;
        let step = 1. / curve.intervals.max(64) as f64;
        for radius in 1..=8 {
            let offset = step * f64::from(radius);
            let first = (parameter - offset).max(0.);
            let last = (parameter + offset).min(1.);
            if first == last {
                continue;
            }
            let (Some(start), Some(end)) = (curve.at_literal(first), curve.at_literal(last)) else {
                continue;
            };
            let dx = end.x - start.x;
            let dy = end.y - start.y;
            let length = dx.hypot(dy);
            if length.is_finite() && length > 1e-9 {
                return Some((
                    center,
                    Point {
                        x: dx / length,
                        y: dy / length,
                    },
                ));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_and_angle_markers_author_edit_move_and_roundtrip() {
        let mut doc = Document::new();
        let a = doc.add(Kind::Free(Point { x: 100., y: 100. }));
        let b = doc.add(Kind::Free(Point { x: 240., y: 100. }));
        let c = doc.add(Kind::Free(Point { x: 180., y: 220. }));
        let seg = doc.add(Kind::Segment(a, b));

        let tick = doc
            .add_segment_marker(seg, 0.5, SegmentMarkerStyle::Ticks(1))
            .unwrap();
        assert_eq!(doc.segment_marker_strokes(tick).unwrap().len(), 1);
        assert_eq!(
            doc.cycle_segment_marker(tick).unwrap(),
            SegmentMarkerStyle::Ticks(2)
        );
        assert_eq!(doc.segment_marker_strokes(tick).unwrap().len(), 2);
        assert!(doc.move_segment_marker(tick, Point { x: 205., y: 100. }));
        doc.verify_roundtrip().unwrap();

        let bytes = doc.encode().unwrap();
        let mut reopened = Document::from_bytes(&bytes, None).unwrap();
        assert_eq!(reopened.segment_marker_strokes(tick).unwrap().len(), 2);
        reopened
            .set_segment_marker_style(tick, SegmentMarkerStyle::ArrowForward)
            .unwrap();
        reopened.verify_roundtrip().unwrap();

        let angle = reopened.add_angle_marker(a, b, c, 1).unwrap();
        assert_eq!(reopened.cycle_angle_marker(angle).unwrap(), 2);
        reopened.set_angle_marker_arrow(angle, true).unwrap();
        let saved = reopened.encode().unwrap();
        let final_doc = Document::from_bytes(&saved, None).unwrap();
        assert!(matches!(
            final_doc.objects[angle - 1].kind,
            Kind::AngleMarker(_, _, _, 2)
        ));
        assert!(
            final_doc.objects[angle - 1]
                .angle_marker_style
                .unwrap()
                .arrow
        );
    }

    #[test]
    fn circular_segment_zorder_merge_to_path_and_resolution_roundtrip() {
        let mut doc = Document::new();
        let a = doc.add(Kind::Free(Point { x: 80., y: 120. }));
        let b = doc.add(Kind::Free(Point { x: 160., y: 60. }));
        let c = doc.add(Kind::Free(Point { x: 240., y: 120. }));
        let arc = doc.add(Kind::ThreePointArc(a, b, c));
        let bow = doc.add_circular_segment_boundary(arc).unwrap();
        let tri = doc.add(Kind::Polygon(vec![a, b, c]));
        let bow_order = doc.objects[bow - 1].interior_order.unwrap();
        let tri_order = doc.objects[tri - 1].interior_order.unwrap();
        assert_eq!(bow_order, 0);
        assert_eq!(tri_order, 0);

        doc.selected.clear();
        doc.selected.insert(bow);
        assert_eq!(doc.reorder_selected_regions(true).unwrap(), 1);
        assert!(
            doc.objects[bow - 1].interior_order.unwrap()
                > doc.objects[tri - 1].interior_order.unwrap()
        );
        doc.verify_roundtrip().unwrap();
        assert_eq!(doc.reorder_selected_regions(false).unwrap(), 1);
        assert!(
            doc.objects[bow - 1].interior_order.unwrap()
                < doc.objects[tri - 1].interior_order.unwrap()
        );
        doc.verify_roundtrip().unwrap();

        // Merge an independent point onto a segment while keeping its child segment alive.
        let free = doc.add(Kind::Free(Point { x: 150., y: 110. }));
        let seg = doc.add(Kind::Segment(a, c));
        let _child = doc.add(Kind::Segment(free, b));
        assert!(doc.can_merge_point_to_path(free, seg));
        let merged = doc.merge_point_to_path(free, seg).unwrap();
        assert!(matches!(
            doc.objects[merged - 1].kind,
            Kind::PointOnSegment(host, _) if host == seg
        ));
        assert!(doc.objects.iter().any(|object| {
            !object.deleted && matches!(object.kind, Kind::Segment(x, y) if x == merged && y == b)
        }));
        doc.verify_roundtrip().unwrap();

        // Resolution adjustment on a function plot + iteration depth adjustment.
        let mut plot_doc = Document::new();
        let expr = crate::function_records::SimpleFunction::parse("x^2").unwrap();
        let plot = plot_doc
            .plot_new_function(expr, Point { x: 200., y: 200. })
            .unwrap();
        let before = plot_doc.plot_range(plot).unwrap().2;
        plot_doc.selected.clear();
        plot_doc.selected.insert(plot);
        assert_eq!(plot_doc.adjust_selected_resolution(true).unwrap(), 1);
        assert!(plot_doc.plot_range(plot).unwrap().2 > before);
        assert_eq!(plot_doc.adjust_selected_resolution(false).unwrap(), 1);
        plot_doc.verify_roundtrip().unwrap();
    }
}
