//! Presentation geometry for native three-point angle marks.
use super::{Document, Kind, Point};
use sketchpad_format::record_kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AngleMarkerStyle {
    pub arrow: bool,
    pub opacity: u16,
}

impl AngleMarkerStyle {
    pub(super) fn for_kind(kind: &Kind) -> Option<Self> {
        matches!(
            kind,
            Kind::AngleMarker(..)
                | Kind::SignedAngleValue(..)
                | Kind::PolarAngleValue(..)
                | Kind::VertexAngleValue(..)
        )
        .then_some(Self {
            arrow: !matches!(kind, Kind::AngleMarker(..)),
            opacity: 0x3fff,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AngleMarkerGeometry {
    pub strokes: Vec<Vec<Point>>,
    pub sector: Vec<Point>,
    pub arrows: Vec<[Point; 3]>,
    pub label_anchor: Point,
}

impl Document {
    pub fn add_angle_marker(
        &mut self,
        first: usize,
        vertex: usize,
        last: usize,
        count: u16,
    ) -> Result<usize, String> {
        if !(1..=3).contains(&count) {
            return Err("Angle marker arc count must be 1, 2, or 3".into());
        }
        if first == vertex || vertex == last || first == last {
            return Err("Select three distinct points for an angle marker".into());
        }
        let valid_point = |id: usize| {
            id.checked_sub(1)
                .and_then(|index| self.objects.get(index))
                .is_some_and(|object| {
                    !object.deleted
                        && object.page == self.active_page
                        && self.position(id).is_some()
                })
        };
        if !valid_point(first) || !valid_point(vertex) || !valid_point(last) {
            return Err("Angle marker requires three defined points on this page".into());
        }
        self.transaction(|doc| Ok(doc.add(Kind::AngleMarker(first, vertex, last, count))))
    }

    pub fn set_angle_marker_count(&mut self, id: usize, count: u16) -> Result<(), String> {
        if !(1..=3).contains(&count) {
            return Err("Angle marker arc count must be 1, 2, or 3".into());
        }
        let object = self
            .objects
            .get(id.checked_sub(1).ok_or("Invalid angle marker ID")?)
            .ok_or("Unknown angle marker ID")?;
        if object.deleted || object.page != self.active_page {
            return Err("Select an angle marker on the current page".into());
        }
        let Kind::AngleMarker(a, b, c, _) = object.kind else {
            return Err("Select an angle marker".into());
        };
        self.transaction(|doc| {
            doc.objects.edit(id - 1).kind = Kind::AngleMarker(a, b, c, count);
            Ok(())
        })
    }

    pub fn cycle_angle_marker(&mut self, id: usize) -> Result<u16, String> {
        let current = match self
            .objects
            .get(id.checked_sub(1).ok_or("Invalid angle marker ID")?)
            .map(|object| &object.kind)
        {
            Some(Kind::AngleMarker(_, _, _, count)) => *count,
            _ => return Err("Select an angle marker".into()),
        };
        let next = if current >= 3 { 1 } else { current + 1 };
        self.set_angle_marker_count(id, next)?;
        Ok(next)
    }

    pub fn set_angle_marker_arrow(&mut self, id: usize, arrow: bool) -> Result<(), String> {
        let object = self
            .objects
            .get(id.checked_sub(1).ok_or("Invalid angle marker ID")?)
            .ok_or("Unknown angle marker ID")?;
        if object.deleted || object.page != self.active_page || object.angle_marker_style.is_none()
        {
            return Err("Select an angle marker on the current page".into());
        }
        self.transaction(|doc| {
            if let Some(style) = doc.objects.edit(id - 1).angle_marker_style.as_mut() {
                style.arrow = arrow;
            }
            Ok(())
        })
    }

    pub(super) fn patch_angle_marker_styles(&self, mut bytes: Vec<u8>) -> Result<Vec<u8>, String> {
        if !self.objects.iter().any(|o| o.angle_marker_style.is_some()) {
            return Ok(bytes);
        }
        let rs = super::records(&bytes)?;
        let mut objects = self.objects.iter().filter(|o| !o.deleted);
        let mut current: Option<(AngleMarkerStyle, Option<u16>)> = None;
        for record in super::embedded_tools::document_records(&rs) {
            if record.kind == record_kind::GOBJ_HEADER {
                current = objects.next().and_then(|o| {
                    let style = o.angle_marker_style?;
                    let count = match o.kind {
                        Kind::AngleMarker(_, _, _, count) => Some(count),
                        _ => None,
                    };
                    Some((style, count))
                });
                if let Some((style, _)) = current {
                    bytes[record.data.start + 16..record.data.start + 18]
                        .copy_from_slice(&style.opacity.to_le_bytes());
                }
            } else if record.kind == record_kind::ANGLE_MARKER {
                if let Some((style, count)) = current {
                    if let Some(count) = count {
                        bytes[record.data.start..record.data.start + 2]
                            .copy_from_slice(&count.to_le_bytes());
                    }
                    bytes[record.data.start + 2..record.data.start + 4]
                        .copy_from_slice(&u16::from(style.arrow).to_le_bytes());
                }
            } else if record.kind == record_kind::GOBJ_END {
                current = None;
            }
        }
        Ok(bytes)
    }

    /// Native markers use a 24-unit radius, independent of their arm lengths.
    /// Additional marks are spaced six units apart; right angles use squares.
    pub fn angle_marker_geometry(&self, id: usize) -> Option<AngleMarkerGeometry> {
        let object = self.objects.get(id.checked_sub(1)?)?;
        if object.deleted {
            return None;
        }
        let (first, vertex, last, count) = match object.kind {
            Kind::AngleMarker(a, b, c, count) => (a, b, c, count),
            Kind::SignedAngleValue(a, b, c)
            | Kind::PolarAngleValue(a, b, c)
            | Kind::VertexAngleValue(a, b, c) => (a, b, c, 1),
            _ => return None,
        };
        let (first, vertex, last) = (
            self.position(first)?,
            self.position(vertex)?,
            self.position(last)?,
        );
        let (ax, ay) = (first.x - vertex.x, first.y - vertex.y);
        let (bx, by) = (last.x - vertex.x, last.y - vertex.y);
        let (al, bl) = (ax.hypot(ay), bx.hypot(by));
        if !al.is_finite() || !bl.is_finite() || al <= 1e-9 || bl <= 1e-9 {
            return None;
        }
        let (ax, ay, bx, by) = (ax / al, ay / al, bx / bl, by / bl);
        let start = ay.atan2(ax);
        let signed = (ax * by - ay * bx).atan2(ax * bx + ay * by);
        let sweep = match object.kind {
            Kind::PolarAngleValue(..) => -(-signed).rem_euclid(std::f64::consts::TAU),
            Kind::VertexAngleValue(..) => signed.rem_euclid(std::f64::consts::TAU),
            _ => {
                (signed + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
                    - std::f64::consts::PI
            }
        };
        if !sweep.is_finite() {
            return None;
        }
        let square = (sweep.abs() - std::f64::consts::FRAC_PI_2).abs() < 1e-9;
        let point = |x, y| Point {
            x: vertex.x + x,
            y: vertex.y + y,
        };
        // 07d5's double locates the label along the angle bisector: native
        // parameters 0, 1, 2 place it at radii -24, 48, 120 respectively.
        let label_parameter = object.label.as_ref().map_or(0., |label| {
            f64::from_le_bytes(label.payload()[14..22].try_into().unwrap())
        });
        let label_radius = 24. * (3. * label_parameter - 1.);
        let mut geometry = AngleMarkerGeometry {
            strokes: Vec::new(),
            sector: vec![vertex],
            arrows: Vec::new(),
            label_anchor: point(
                label_radius * (start + sweep / 2.).cos(),
                label_radius * (start + sweep / 2.).sin(),
            ),
        };
        if sweep.abs() <= 1e-9 {
            return Some(geometry);
        }
        for ring in 0..count {
            let radius = 24. + f64::from(ring) * 6.;
            let path: Vec<Point> = if square {
                let side = 24. / std::f64::consts::SQRT_2 + f64::from(ring) * 6.;
                vec![
                    point(ax * side, ay * side),
                    point((ax + bx) * side, (ay + by) * side),
                    point(bx * side, by * side),
                ]
            } else {
                let samples = (sweep.abs() * 24.).ceil() as usize;
                (0..=samples)
                    .map(|sample| {
                        let angle = start + sweep * sample as f64 / samples as f64;
                        point(radius * angle.cos(), radius * angle.sin())
                    })
                    .collect()
            };
            if ring == 0 {
                geometry.sector.extend_from_slice(&path);
            }
            if object.angle_marker_style?.arrow {
                let tip = *path.last()?;
                let (tx, ty) = if square {
                    (-ax, -ay)
                } else {
                    (-by * sweep.signum(), bx * sweep.signum())
                };
                geometry.arrows.push([
                    tip,
                    Point {
                        x: tip.x - tx * 6. - ty * 3.,
                        y: tip.y - ty * 6. + tx * 3.,
                    },
                    Point {
                        x: tip.x - tx * 6. + ty * 3.,
                        y: tip.y - ty * 6. - tx * 3.,
                    },
                ]);
            }
            geometry.strokes.push(path);
        }
        Some(geometry)
    }

    pub fn angle_marker_strokes(&self, id: usize) -> Option<Vec<Vec<Point>>> {
        Some(self.angle_marker_geometry(id)?.strokes)
    }

    pub fn angle_marker_label_anchor(&self, id: usize) -> Option<Point> {
        Some(self.angle_marker_geometry(id)?.label_anchor)
    }
}
