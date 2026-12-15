use super::calculations::calculation_source_ids;
use super::embedded_tools::document_records;
use super::kind::{
    is_arc_kind, is_locus_polygon_kind, is_locus_straight_kind, is_straight_kind,
    polygon_vertex_count_for_encoding, straight_kind_mode,
};
use super::records::{header, polygon_subtype, put_record, records, u32_at};
use super::transform_model::{ElementType, NativeTransformFlavor};
use super::{Document, ImagePlacement, IterationDepth, Kind, LineMode, Object};
use crate::action_records::{
    AnimationButtonGroup, HideShowButtonGroup, LinkUrlButtonGroup, MovementButtonGroup,
    PresentationButtonGroup, ScrollButtonGroup, SoundButtonGroup,
};
use crate::coordinate_measure_records::CoordinateMeasureKind;
use crate::graph::GridForm;
use crate::image_records::ImageFile;
use crate::plot_points_records::PlotPointsMode;
use crate::value_equation_records::ValueEquationKind;
use crate::{
    coordinate_measure_records, function_records, graph, plot_axis_records, plot_points_records,
    text_object, value_equation_records,
};
use sketchpad_format::record_kind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct LocalRef(u32);

impl LocalRef {
    #[inline]
    pub(super) fn new(raw: u32) -> Self {
        Self(raw)
    }

    #[inline]
    pub(super) fn raw(self) -> u32 {
        self.0
    }

    #[inline]
    pub(super) fn to_le_bytes(self) -> [u8; 4] {
        self.0.to_le_bytes()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LabelPlacement {
    None,
    BeforeRefs,
    AfterRefs,
    AfterExtra,
}

pub(super) fn styled_object_header(
    code: u16,
    object: &Object,
    include_suppressed: bool,
) -> Result<[u8; 28], String> {
    let mut h = header(code);
    h[2] = u8::from(!object.visible)
        | if include_suppressed {
            u8::from(object.presentation_suppressed) << 1
        } else {
            0
        };
    h[4] = u8::from(object.tracing);
    if let Some(style) = object.visual_style {
        crate::style_records::set_visual_style(&mut h, style)?;
    }
    Ok(h)
}

pub(super) fn append_framed_group(
    out: &mut Vec<u8>,
    header_bytes: &[u8],
    refs: &[LocalRef],
    extra: &[(u32, &[u8])],
    label: Option<&crate::text_records::LabelAux>,
    label_placement: LabelPlacement,
) -> Result<(), String> {
    put_record(out, record_kind::GOBJ_HEADER, header_bytes);
    if label_placement == LabelPlacement::BeforeRefs
        && let Some(label) = label
    {
        out.extend_from_slice(&crate::text_records::encode_point_label_records(label));
    }
    if !refs.is_empty() {
        let count = u32::try_from(refs.len()).map_err(|_| "Too many construction parents")?;
        let mut ref_bytes = Vec::with_capacity(4 + refs.len() * 4);
        ref_bytes.extend_from_slice(&count.to_le_bytes());
        for r in refs {
            ref_bytes.extend_from_slice(&r.to_le_bytes());
        }
        put_record(out, record_kind::GOBJ_PARENTS, &ref_bytes);
    }
    if label_placement == LabelPlacement::AfterRefs
        && let Some(label) = label
    {
        out.extend_from_slice(&crate::text_records::encode_point_label_records(label));
    }
    for &(kind, payload) in extra {
        put_record(out, kind, payload);
    }
    if label_placement == LabelPlacement::AfterExtra
        && let Some(label) = label
    {
        out.extend_from_slice(&crate::text_records::encode_point_label_records(label));
    }
    put_record(out, record_kind::GOBJ_END, &[]);
    Ok(())
}

pub(super) fn single_host_measurement_template(kind: &Kind) -> Option<&'static [u8]> {
    Some(match kind {
        Kind::SegmentLength(_) => {
            include_bytes!("../../../../assets/length_measurement_group.bin").as_slice()
        }
        Kind::PolygonPerimeter(_) => {
            include_bytes!("../../../../assets/perimeter_measurement_group.bin").as_slice()
        }
        Kind::CircleCircumference(_) => {
            include_bytes!("../../../../assets/circumference_measurement_group.bin").as_slice()
        }
        Kind::CircleRadius(_) => {
            include_bytes!("../../../../assets/radius_measurement_group.bin").as_slice()
        }
        Kind::CircleArea(_) | Kind::PolygonArea(_) => {
            include_bytes!("../../../../assets/area_measurement_group.bin").as_slice()
        }
        Kind::ArcAngle(_) => {
            include_bytes!("../../../../assets/arc_angle_measurement_group.bin").as_slice()
        }
        Kind::ArcLength(_) => {
            include_bytes!("../../../../assets/arc_length_measurement_group.bin").as_slice()
        }
        _ => return None,
    })
}

pub(super) fn finish_measurement_group(
    out: &mut Vec<u8>,
    mut group: Vec<u8>,
    format_offset: usize,
    measurement_row: &mut usize,
    visible: bool,
    label: Option<&crate::text_records::LabelAux>,
) -> Result<(), String> {
    Document::place_measurement(&mut group, format_offset, measurement_row)?;
    if !visible {
        group[10] = 1;
    }
    if let Some(label) = label {
        out.extend_from_slice(&Document::caption_group_with_label(&group, Some(label))?);
    } else {
        out.extend_from_slice(&group);
    }
    Ok(())
}

impl Document {
    pub(super) fn caption_group_with_label(
        group: &[u8],
        label: Option<&crate::text_records::LabelAux>,
    ) -> Result<Vec<u8>, String> {
        let Some(label) = label else {
            return Ok(group.to_vec());
        };
        let entries =
            sketchpad_format::records_from(group, 0).map_err(|error| error.to_string())?;
        let font = entries
            .iter()
            .find(|r| r.kind == record_kind::GOBJ_LABEL_STYLE)
            .ok_or("Caption is missing its font reference")?;
        let mut encoded = Vec::with_capacity(group.len() + label.payload().len() + 12);
        encoded.extend_from_slice(&group[..font.start]);
        put_record(&mut encoded, record_kind::GOBJ_LABEL, label.payload());
        encoded.extend_from_slice(&group[font.start..]);
        Ok(encoded)
    }

    pub(super) fn colorized_object_header(
        &self,
        object: &Object,
        definition: &super::colorized::ColorizedDefinition,
    ) -> Result<[u8; 28], String> {
        let mut h = header(match definition.element() {
            ElementType::Point => 0,
            ElementType::Segment => 2,
            ElementType::Ray => 64,
            ElementType::Line => 63,
            ElementType::Circle => 3,
            ElementType::Arc => 80,
            ElementType::Polygon => 8,
            ElementType::Sector => 82,
            ElementType::Disk => 10,
            ElementType::CircularSegment => {
                return Err("Colorized circular segments are not supported".into());
            }
            ElementType::Image => return Err("Colorized pictures are not supported".into()),
        });
        h[..2].copy_from_slice(&75u16.to_le_bytes());
        h[2] = u8::from(!object.visible) | (u8::from(object.presentation_suppressed) << 1);
        h[4] = u8::from(object.tracing);
        if matches!(
            definition.element(),
            ElementType::Disk | ElementType::Sector
        ) {
            h[20..24].copy_from_slice(
                &object
                    .interior_order
                    .ok_or("Missing region drawing order")?
                    .to_le_bytes(),
            );
        }
        if definition.element() == ElementType::Polygon {
            let count = polygon_vertex_count_for_encoding(&self.objects, definition.source())
                .ok_or("Colorized polygon has no supported source vertices")?;
            let native_polygon_profile =
                matches!(self.objects[definition.source() - 1].kind, Kind::Polygon(_))
                    && matches!(definition.native_operation(), 0x12 | 0x22 | 0x32 | 0x42)
                    && definition.range().0 == 0.
                    && (definition.range().1 == 1.
                        || (definition.native_operation() == 0x12 && definition.range().1 == 2.));
            let subtype = if native_polygon_profile {
                15
            } else {
                polygon_subtype(count).ok_or("Polygon has too many vertices")?
            };
            h[8..10].copy_from_slice(&subtype.to_le_bytes());
            h[20..24].copy_from_slice(
                &object
                    .interior_order
                    .ok_or("Missing polygon drawing order")?
                    .to_le_bytes(),
            );
        }
        if let Some(style) = object.visual_style {
            crate::style_records::set_visual_style(&mut h, style)?;
        }
        Ok(h)
    }
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        if let Some(prepared) = self.materialized_measurement_names()? {
            return prepared.encode();
        }
        if self
            .objects
            .iter()
            .any(|object| matches!(object.kind, Kind::ToolInput(_) | Kind::ToolPointOnPath(_)))
        {
            return Err("Tool givens must be bound before saving a drawing".into());
        }
        let bytes = self.patch_arrow_selectability(self.patch_iteration_properties(
            self.patch_sampled_image_properties(self.encode_core()?)?,
        )?)?;
        self.encode_page_names(self.patch_active_page(self.patch_measurement_precisions(
            self.patch_segment_markers(self.patch_angle_marker_styles(bytes)?)?,
        )?)?)
    }
    fn encode_core(&self) -> Result<Vec<u8>, String> {
        if !self.dirty {
            return Ok(self.original.to_vec());
        }
        if self.image_read_only || (self.partial_view && self.page_count == 1) {
            return self.encode_existing_state();
        }
        if self.page_count
            > records(&self.original)?
                .iter()
                .filter(|record| record.kind == record_kind::PAGE_START)
                .count()
        {
            return self.encode_added_pages();
        }
        if self.page_count > 1 && self.objects.iter().any(|object| object.deleted) {
            return self.encode_multi_page_deletions();
        }
        if self.has_pending_multi_page_additions() {
            return self.encode_multi_page_additions();
        }
        if self.page_count > 1 {
            return self.encode_existing_state();
        }
        self.can_save()?;
        let rs = records(&self.original)?;
        let mut out = self.original.to_vec();
        if let Some(record) =
            document_records(&rs).find(|record| record.kind == record_kind::ANGLE_UNIT_PREF)
        {
            if record.data.len() != 2 {
                return Err("Invalid angle-unit record".into());
            }
            out[record.data.start..record.data.end]
                .copy_from_slice(&[u8::from(!self.angle_unit_radians), 0]);
        } else if self.angle_unit_radians {
            return Err("Missing angle-unit record".into());
        }
        for o in self.objects.iter().take(self.source_count) {
            if let Some(i) = o.header_offset {
                let mut class = u32_at(&out, i);
                if matches!(o.kind, Kind::GraphVerticalUnit(_, _)) {
                    let form = self
                        .coordinate_system_for_object(o.id)
                        .and_then(|frame| self.frame_styles.get(&frame).copied())
                        .map_or(self.grid_form[o.page], |style| style.0);
                    let code = if form == GridForm::Rectangular {
                        55
                    } else {
                        54
                    };
                    class = (class & !0xffff) | code;
                }
                if let Kind::DistanceVerticalUnit(_, _, independent) = o.kind {
                    let code = if independent { 57 } else { 56 };
                    class =
                        (class & !0x0004_ffff) | code | if independent { 0 } else { 0x0004_0000 };
                }
                if matches!(o.kind, Kind::PathValuePoint(..)) {
                    if (class & 0x5_0000 == 0) != o.visible {
                        if o.visible {
                            class &= !0x5_0000;
                        } else {
                            class |= 0x1_0000;
                        }
                    }
                } else if o.visible {
                    class &= !0x1_0000;
                } else {
                    class |= 0x1_0000;
                }
                out[i..i + 4].copy_from_slice(&class.to_le_bytes());
                if o.kind.transform_definition().is_some_and(|definition| {
                    definition.element() == ElementType::Polygon
                        && definition.wire_flavor() == NativeTransformFlavor::Vector
                })
                    && self.objects.iter().any(|candidate| {
                        !candidate.deleted
                            && matches!(&candidate.kind, Kind::Locus(refs, _) if refs.first() == Some(&o.id))
                    })
                {
                    out[i + 18..i + 20].copy_from_slice(&[0x39, 0x20]);
                }
            }
            if let (Kind::Free(p), Some(i)) = (&o.kind, o.point_offset) {
                out[i..i + 8].copy_from_slice(&p.x.to_le_bytes());
                out[i + 8..i + 16].copy_from_slice(&p.y.to_le_bytes());
            }
            if let Kind::CoordinatePoint(d) = &o.kind {
                let i = o
                    .constraint_offset
                    .ok_or("Missing coordinate-point payload")?;
                if out.get(i..i + 4) != Some(&d.native_payload()[..4]) {
                    return Err("Invalid coordinate-point opcode".into());
                }
                out.get_mut(i..i + 12)
                    .ok_or("Short coordinate-point payload")?
                    .copy_from_slice(&d.native_payload());
            }
            if let Some(i) = o.constraint_offset {
                match o.kind {
                    Kind::GraphHorizontalUnit(_, step)
                        if out.get(i..i + 4) == Some(&[52, 0, 0, 0]) =>
                    {
                        out[i + 4..i + 12].copy_from_slice(&step.to_le_bytes());
                    }
                    Kind::GraphVerticalUnit(_, step)
                        if matches!(out.get(i..i + 4), Some([55, 0, 0, 0] | [54, 0, 0, 0])) =>
                    {
                        let form = self
                            .coordinate_system_for_object(o.id)
                            .and_then(|frame| self.frame_styles.get(&frame).copied())
                            .map_or(self.grid_form[o.page], |style| style.0);
                        let code: u16 = if form == GridForm::Rectangular {
                            55
                        } else {
                            54
                        };
                        out[i..i + 2].copy_from_slice(&code.to_le_bytes());
                        out[i + 4..i + 12].copy_from_slice(&step.to_le_bytes());
                    }
                    Kind::DistanceVerticalUnit(_, step, independent)
                        if matches!(out.get(i..i + 4), Some([56, 0, 0, 0] | [57, 0, 0, 0])) =>
                    {
                        let code: u16 = if independent { 57 } else { 56 };
                        out[i..i + 2].copy_from_slice(&code.to_le_bytes());
                        out[i + 4..i + 12].copy_from_slice(&step.to_le_bytes());
                    }
                    Kind::PointOnSegment(_, t) if out.get(i..i + 4) == Some(&[15, 0, 14, 0]) => {
                        out[i + 4..i + 12].copy_from_slice(&t.to_le_bytes());
                    }
                    Kind::PointOnRay(host, t)
                        if out.get(i..i + 4).is_some_and(|payload| {
                            super::kind::straight_point_constraint_matches(
                                &self.objects[host - 1].kind,
                                payload,
                            )
                        }) =>
                    {
                        out[i + 4..i + 12].copy_from_slice(&t.to_le_bytes());
                    }
                    Kind::PointOnLine(host, t)
                        if out.get(i..i + 4).is_some_and(|payload| {
                            payload == [15, 0, 12, 0]
                                || super::kind::straight_point_constraint_matches(
                                    &self.objects[host - 1].kind,
                                    payload,
                                )
                        }) =>
                    {
                        out[i + 4..i + 12].copy_from_slice(&t.to_le_bytes());
                    }
                    Kind::PointOnCurve(host, t)
                        if super::curve_points::free_constraint_subtype(&self.objects, host)
                            .is_some_and(|subtype| {
                                out.get(i..i + 4) == Some(&[15, 0, subtype, 0])
                            }) =>
                    {
                        out[i + 4..i + 12].copy_from_slice(&t.to_le_bytes());
                    }
                    Kind::PointOnSector(_, t) if out.get(i..i + 4) == Some(&[15, 0, 68, 0]) => {
                        out[i + 4..i + 12].copy_from_slice(&t.to_le_bytes());
                    }
                    Kind::PointOnCircularSegment(_, t)
                        if out.get(i..i + 4) == Some(&[15, 0, 69, 0]) =>
                    {
                        out[i + 4..i + 12].copy_from_slice(&t.to_le_bytes());
                    }
                    Kind::PointOnArc(_, t) if out.get(i..i + 4) == Some(&[15, 0, 67, 0]) => {
                        out[i + 4..i + 12].copy_from_slice(&t.to_le_bytes());
                    }
                    Kind::PointOnPolygon(_, edge, t) if out.get(i..i + 2) == Some(&[15, 0]) => {
                        out[i + 4..i + 12].copy_from_slice(&t.to_le_bytes());
                        out[i + 12..i + 14].copy_from_slice(&(edge as u16).to_le_bytes());
                    }
                    Kind::PointOnCircle(_, x, y) if out.get(i..i + 4) == Some(&[15, 0, 28, 0]) => {
                        out[i + 4..i + 12].copy_from_slice(&x.to_le_bytes());
                        out[i + 12..i + 20].copy_from_slice(&y.to_le_bytes());
                    }
                    _ => {}
                }
            }
        }
        if !self.image_read_only
            && let Some(Kind::Image {
                placement: ImagePlacement::Independent(transform),
                ..
            }) = self
                .objects
                .iter()
                .take(self.source_count)
                .find_map(|object| {
                    matches!(object.kind, Kind::Image { .. }).then_some(&object.kind)
                })
        {
            let mut picture = ImageFile::parse(&out)?;
            picture.set_transform(*transform)?;
            out = picture.encode().to_vec();
        }
        for (page_index, record) in document_records(&rs)
            .filter(|r| r.kind == record_kind::PAGE_START)
            .enumerate()
        {
            if self.objects.iter().any(|o| {
                o.page == page_index && !o.deleted && matches!(o.kind, Kind::CoordinateSystem(_, _))
            }) {
                out[record.data.start + 10] = u8::from(self.snap_points[page_index]);
            }
        }
        for object in self
            .objects
            .iter()
            .take(self.source_count)
            .filter(|object| matches!(object.kind, Kind::CoordinateSystem(_, _)) && !object.deleted)
        {
            let header = object
                .header_offset
                .ok_or("Missing coordinate-system header")?;
            let start = rs
                .iter()
                .position(|record| {
                    record.kind == record_kind::GOBJ_HEADER && record.data.start == header
                })
                .ok_or("Missing coordinate-system group")?;
            let flag = rs[start + 1..]
                .iter()
                .take_while(|record| record.kind != record_kind::GOBJ_END)
                .find(|record| record.kind == record_kind::GRID_STYLE && record.data.len() == 8)
                .ok_or("Missing coordinate-system grid record")?;
            let (form, dotted) = self
                .frame_styles
                .get(&object.id)
                .copied()
                .unwrap_or((self.grid_form[object.page], self.grid_dotted[object.page]));
            out[flag.data.start] = form.code();
            out[flag.data.start + 2] = u8::from(dotted);
        }
        for object in self
            .objects
            .iter()
            .take(self.source_count)
            .filter(|object| {
                !object.deleted
                    && matches!(
                        object.kind,
                        Kind::GraphAxis(_, _, 0 | 1 | 0x1_0000 | 0x1_0001)
                            | Kind::CircleAxis(_, 0 | 1 | 0x1_0000 | 0x1_0001)
                            | Kind::DistanceAxis(_, _, 0 | 1 | 0x1_0000 | 0x1_0001)
                    )
            })
        {
            let header = object.header_offset.ok_or("Missing axis header")?;
            let start = rs
                .iter()
                .position(|record| {
                    record.kind == record_kind::GOBJ_HEADER && record.data.start == header
                })
                .ok_or("Missing axis group")?;
            let format = rs[start + 1..]
                .iter()
                .take_while(|record| record.kind != record_kind::GOBJ_END)
                .find(|record| record.kind == record_kind::GRAPH_UNIT && record.data.len() == 4)
                .ok_or("Missing axis format")?;
            let axis = match object.kind {
                Kind::GraphAxis(_, _, axis)
                | Kind::CircleAxis(_, axis)
                | Kind::DistanceAxis(_, _, axis) => axis,
                _ => unreachable!(),
            };
            out[format.data.start..format.data.start + 4].copy_from_slice(&axis.to_le_bytes());
        }
        for (object, value) in self
            .objects
            .iter()
            .take(self.source_count)
            .filter_map(|object| match object.kind {
                Kind::PathLiteralPoint(_, value) => Some((object, value)),
                _ => None,
            })
        {
            let header = object
                .header_offset
                .ok_or("Missing literal axis point header")?;
            let start = rs
                .iter()
                .position(|record| {
                    record.kind == record_kind::GOBJ_HEADER && record.data.start == header
                })
                .ok_or("Missing literal axis point group")?;
            let constraint = rs[start + 1..]
                .iter()
                .take_while(|record| record.kind != record_kind::GOBJ_END)
                .find(|record| {
                    record.kind == record_kind::GOBJ_CONSTRAINT
                        && record.data.len() == 12
                        && u32_at(&out, record.data.start) == 123
                })
                .ok_or("Missing literal axis point value")?;
            out[constraint.data.start + 4..constraint.data.start + 12]
                .copy_from_slice(&value.to_le_bytes());
        }
        if self.objects.len() == self.source_count {
            let out = self.patch_marked_coordinate_link(out)?;
            let out = self.patch_text_font_overrides(self.patch_visual_styles(
                self.patch_trace_flags(self.patch_split_points(self.patch_text_and_labels(
                    self.patch_action_groups(self.compact_deleted(out)?)?,
                )?)?)?,
            )?)?;
            let out = self.patch_custom_transform_definitions(out)?;
            return self.patch_last_moved_marker(out);
        }
        let preamble = document_records(&rs)
            .find(|r| r.kind == record_kind::PAGE_START && r.data.len() >= 28)
            .ok_or("Missing document preamble")?;
        out[preamble.data.start + 24..preamble.data.start + 28]
            .copy_from_slice(&(self.objects.len() as u32).to_le_bytes());
        let trailer = document_records(&rs)
            .find(|r| r.kind == record_kind::PAGE_END)
            .ok_or("Missing document trailer")?
            .start;
        let last_group_end = document_records(&rs)
            .filter(|r| r.kind == record_kind::GOBJ_END && r.start < trailer)
            .map(|r| r.data.end)
            .max()
            .unwrap_or(0);
        let insert_at = document_records(&rs)
            .find(|r| {
                matches!(
                    r.kind,
                    record_kind::LAST_MOVED_OBJECT
                        | record_kind::MARKED_COORD_SYSTEM
                        | record_kind::CUSTOM_TRANSFORM
                ) && r.start >= last_group_end
                    && r.start < trailer
            })
            .map(|r| r.start)
            .unwrap_or(trailer);
        let mut added = Vec::new();
        let mut picture_resources = Vec::new();
        let mut measurement_row = self
            .objects
            .iter()
            .take(self.source_count)
            .filter(|o| !o.deleted && o.kind.is_measurement())
            .count();
        for o in self.objects.iter().skip(self.source_count) {
            self.encode_added_object(o, &mut added, &mut picture_resources, &mut measurement_row)?;
        }
        let added_headers: Vec<_> = if added.is_empty() {
            Vec::new()
        } else {
            sketchpad_format::records_from(&added, 0).map_err(|error| error.to_string())?
        }
        .into_iter()
        .filter(|record| record.kind == record_kind::GOBJ_HEADER)
        .collect();
        // Deleted additions are emitted here and removed by compact_deleted.
        // Their headers must stay aligned until that later pass remaps IDs.
        let added_objects: Vec<_> = self.objects.iter().skip(self.source_count).collect();
        if added_headers.len() != added_objects.len() {
            return Err("New object group count mismatch".into());
        }
        for (record, object) in added_headers.iter().zip(added_objects) {
            let flags = &mut added[record.data.start + 2];
            *flags = (*flags & !3)
                | u8::from(!object.visible)
                | (u8::from(object.presentation_suppressed) << 1);
        }
        let added_len = added.len();
        out.splice(insert_at..insert_at, added);
        let last_marker_object = self
            .objects
            .iter()
            .rev()
            .skip_while(|o| o.deleted)
            .find(|o| {
                matches!(
                    o.kind,
                    Kind::FunctionDefinition(_)
                        | Kind::ReferencedFunction(_, _)
                        | Kind::DerivativeFunction(_, _)
                        | Kind::DataFunction { .. }
                        | Kind::FunctionPlot(_, _, _, _, _, _)
                        | Kind::ParametricPlot(_, _, _, _, _, _, _)
                        | Kind::Locus(_, _)
                        | Kind::ParameterLocus(_, _, _, _)
                        | Kind::SampledMapped(_)
                        | Kind::PlottedPoint(_, _, _)
                        | Kind::NumericCoordinatePoint(_, _, _, _)
                        | Kind::CoordinateMeasurement { .. }
                ) || o
                    .kind
                    .transform_definition()
                    .is_some_and(|definition| definition.element() == ElementType::Polygon)
            })
            .map(|o| o.id);
        if let Some(id) = last_marker_object {
            if let Some(marker) = document_records(&rs).find(|r| {
                r.kind == record_kind::LAST_MOVED_OBJECT
                    && r.start >= insert_at
                    && r.start < trailer
            }) {
                if marker.data.len() == 4 {
                    let offset = marker.data.start + added_len;
                    out[offset..offset + 4].copy_from_slice(&(id as u32).to_le_bytes());
                }
            } else {
                let mut marker = Vec::new();
                put_record(
                    &mut marker,
                    record_kind::LAST_MOVED_OBJECT,
                    &(id as u32).to_le_bytes(),
                );
                out.splice(insert_at + added_len..insert_at + added_len, marker);
            }
        }
        let mut out = self.patch_marked_coordinate_link(out)?;
        let out_records = records(&out)?;
        if !picture_resources.is_empty() {
            let resource_at = out_records
                .iter()
                .find(|record| record.kind == record_kind::RESOURCE_SECTION_END)
                .ok_or("Missing picture resource section")?
                .start;
            out.splice(
                resource_at..resource_at,
                picture_resources.into_iter().flatten(),
            );
        }
        let out = self.patch_text_font_overrides(self.patch_defined_coordinate_grid_style(
            self.patch_visual_styles(self.patch_trace_flags(self.patch_split_points(
                self.patch_text_and_labels(self.patch_action_groups(self.compact_deleted(out)?)?)?,
            )?)?)?,
        )?)?;
        let out = self.patch_custom_transform_definitions(out)?;
        self.patch_last_moved_marker(out)
    }

    fn encode_added_object(
        &self,
        o: &Object,
        added: &mut Vec<u8>,
        picture_resources: &mut Vec<Vec<u8>>,
        measurement_row: &mut usize,
    ) -> Result<(), String> {
        let local_refs = |ids: &[usize]| -> Vec<LocalRef> {
            ids.iter().map(|&id| LocalRef::new(id as u32)).collect()
        };
        if o.deleted {
            // Keep one framed slot for compact_deleted's ID mapping, but
            // never evaluate a removed construction or its deleted sources.
            // This empty group is discarded before the bytes are returned.
            return append_framed_group(added, &header(0), &[], &[], None, LabelPlacement::None);
        }
        if let Kind::CoordinatePoint(definition) = &o.kind {
            let refs = definition
                .native_references()
                .into_iter()
                .map(|id| id as u32)
                .collect::<Vec<_>>();
            added.extend(super::coordinate_points::encode_group(
                o, definition, &refs,
            )?);
            return Ok(());
        }
        if let Kind::ReferencedText { parents, text } = &o.kind {
            let refs = parents
                .iter()
                .map(|id| u32::try_from(*id).map_err(|_| "Caption reference is too large"))
                .collect::<Result<Vec<_>, _>>()?;
            added.extend(super::referenced_captions::encode_group(o, &refs, text));
            return Ok(());
        }
        if let Kind::Colorized(ref definition) = o.kind {
            let refs = local_refs(&definition.native_references());
            let payload = definition.native_payload();
            return append_framed_group(
                added,
                &self.colorized_object_header(o, definition)?,
                &refs,
                &[(record_kind::GOBJ_CONSTRAINT, &payload)],
                o.label.as_ref(),
                LabelPlacement::AfterExtra,
            );
        }
        if let Kind::MappedElement(ref definition) = o.kind {
            let refs = local_refs(&definition.native_references());
            return append_framed_group(
                added,
                &styled_object_header(101, o, true)?,
                &refs,
                &[],
                o.label.as_ref(),
                LabelPlacement::AfterRefs,
            );
        }
        if let Kind::MappedPointIteration {
            ref seeds,
            ref branches,
            ref carried,
            depth,
            ..
        } = o.kind
        {
            let mut h = *include_bytes!("../../../../assets/mapped_point_iteration_header.bin");
            h[..2].copy_from_slice(
                &(if matches!(depth, IterationDepth::Fixed(_)) {
                    76u16
                } else {
                    89u16
                })
                .to_le_bytes(),
            );
            if !o.visible {
                h[2] |= 1;
            }
            let mut ids = Vec::new();
            if let IterationDepth::Value(id) = depth {
                ids.push(id);
            }
            ids.extend(seeds);
            ids.extend(branches.iter().flatten());
            ids.extend(carried);
            let mut definition =
                *include_bytes!("../../../../assets/mapped_point_iteration_definition.bin");
            definition[4..6].copy_from_slice(&u16::from(o.iteration_final_only).to_le_bytes());
            definition[6..8].copy_from_slice(&(seeds.len() as u16).to_le_bytes());
            definition[8..12].copy_from_slice(&(branches.len() as u32).to_le_bytes());
            definition[16..20].copy_from_slice(
                &self
                    .mapped_iteration_depth(depth)
                    .unwrap_or(0)
                    .to_le_bytes(),
            );
            return append_framed_group(
                added,
                &h,
                &local_refs(&ids),
                &[(record_kind::ITERATION_DISPLAY, &definition)],
                None,
                LabelPlacement::None,
            );
        }
        if let Kind::BranchingPolygonIteration {
            seed,
            first,
            second,
            polygon,
            ref segments,
            depth,
        } = o.kind
        {
            let template = include_bytes!("../../../../assets/branch_polygon_iteration_group.bin");
            let mut h = template[8..36].to_vec();
            h[..2].copy_from_slice(
                &(if matches!(depth, IterationDepth::Fixed(_)) {
                    76u16
                } else {
                    89u16
                })
                .to_le_bytes(),
            );
            if !o.visible {
                h[2] |= 1;
            }
            let mut ids = Vec::new();
            if let IterationDepth::Value(id) = depth {
                ids.push(id);
            }
            ids.extend([seed, first, second, second, first, polygon]);
            ids.extend(segments);
            let mut definition = template[96..120].to_vec();
            definition[4..6].copy_from_slice(&u16::from(o.iteration_final_only).to_le_bytes());
            definition[16..20].copy_from_slice(
                &self
                    .numeric_iteration_depth(depth)
                    .unwrap_or(0)
                    .to_le_bytes(),
            );
            return append_framed_group(
                added,
                &h,
                &local_refs(&ids),
                &[(record_kind::ITERATION_DISPLAY, &definition)],
                None,
                LabelPlacement::None,
            );
        }
        if let Kind::PointParameterIteration(seed, parameter, image, calculation, label, depth) =
            o.kind
        {
            let (mut group, shift) = match depth {
                IterationDepth::Fixed(_) => (
                    include_bytes!("../../../../assets/point_parameter_iteration_group.bin")
                        .to_vec(),
                    0,
                ),
                IterationDepth::Value(id) => {
                    let mut group = include_bytes!(
                        "../../../../assets/point_parameter_iteration_parameter_depth_group.bin"
                    )
                    .to_vec();
                    group[48..52].copy_from_slice(&(id as u32).to_le_bytes());
                    (group, 4)
                }
            };
            for (offset, id) in [
                (48, seed),
                (52, parameter),
                (56, image),
                (60, calculation),
                (64, calculation),
                (68, image),
                (72, label),
            ] {
                group[offset + shift..offset + shift + 4]
                    .copy_from_slice(&(id as u32).to_le_bytes());
            }
            let cached_depth = self.numeric_iteration_depth(depth).unwrap_or(0);
            group[88 + shift..90 + shift]
                .copy_from_slice(&u16::from(o.iteration_final_only).to_le_bytes());
            group[100 + shift..104 + shift].copy_from_slice(&cached_depth.to_le_bytes());
            if !o.visible {
                group[10] |= 1;
            }
            added.extend_from_slice(&group);
            return Ok(());
        }
        if let Kind::IterationValues(iteration, ref values) = o.kind {
            let template =
                include_bytes!("../../../../assets/point_parameter_iteration_values_group.bin");
            let mut h: [u8; 28] = template[8..36].try_into().unwrap();
            h[2] = u8::from(!o.visible) | (u8::from(o.presentation_suppressed) << 1);
            let mut refs = Vec::with_capacity(values.len() + 1);
            refs.push(LocalRef::new(iteration as u32));
            refs.extend(values.iter().map(|&value| LocalRef::new(value as u32)));
            let mut placement: [u8; 28] = template[64..92].try_into().unwrap();
            let anchor = o.measurement_anchor.unwrap_or((23, 193));
            placement[12..14].copy_from_slice(&anchor.0.to_le_bytes());
            placement[14..16].copy_from_slice(&anchor.1.to_le_bytes());
            let mut group = Vec::new();
            append_framed_group(
                &mut group,
                &h,
                &refs,
                &[
                    (record_kind::TABLE_LAYOUT, &placement),
                    (record_kind::GOBJ_LABEL_STYLE, &0u16.to_le_bytes()),
                ],
                None,
                LabelPlacement::None,
            )?;
            added.extend_from_slice(&Self::caption_group_with_label(&group, o.label.as_ref())?);
            return Ok(());
        }
        if let Kind::PointNumericLabel(point, value) = o.kind {
            let mut group = *include_bytes!("../../../../assets/point_numeric_label_group.bin");
            group[48..52].copy_from_slice(&(point as u32).to_le_bytes());
            group[52..56].copy_from_slice(&(value as u32).to_le_bytes());
            group[108..110].copy_from_slice(&0u16.to_le_bytes());
            if !o.visible {
                group[10] |= 1;
            }
            added.extend_from_slice(&Self::caption_group_with_label(&group, o.label.as_ref())?);
            return Ok(());
        }
        if let Kind::PointReferencedText {
            point,
            source,
            ref text,
        } = o.kind
        {
            let mut group =
                super::referenced_captions::encode_group(o, &[point as u32, source as u32], text);
            group[8..10].copy_from_slice(&90u16.to_le_bytes());
            added.extend_from_slice(&group);
            return Ok(());
        }
        if let Kind::RayIteration(seed, image, ray, parameter) = o.kind {
            let mut group = *include_bytes!("../../../../assets/ray_iteration_group.bin");
            for (offset, id) in [
                (48, parameter),
                (52, seed),
                (56, image),
                (60, image),
                (64, ray),
            ] {
                group[offset..offset + 4].copy_from_slice(&(id as u32).to_le_bytes());
            }
            group[92..96].copy_from_slice(
                &self
                    .iteration_depth_value(parameter)
                    .unwrap_or(0)
                    .to_le_bytes(),
            );
            group[80..82].copy_from_slice(&u16::from(o.iteration_final_only).to_le_bytes());
            if !o.visible {
                group[10] |= 1;
            }
            added.extend_from_slice(&group);
            return Ok(());
        }
        if let Kind::SegmentIteration(seed, image, segment, depth)
        | Kind::CircleIteration(seed, image, segment, depth) = o.kind
        {
            let (mut group, shift) = match depth {
                IterationDepth::Fixed(_) => (
                    include_bytes!("../../../../assets/segment_iteration_group.bin").to_vec(),
                    0,
                ),
                IterationDepth::Value(id) => {
                    let mut group = include_bytes!(
                        "../../../../assets/segment_value_depth_iteration_group.bin"
                    )
                    .to_vec();
                    group[48..52].copy_from_slice(&(id as u32).to_le_bytes());
                    (group, 4)
                }
            };
            for (offset, id) in [(48, seed), (52, image), (56, image), (60, segment)] {
                group[offset + shift..offset + shift + 4]
                    .copy_from_slice(&(id as u32).to_le_bytes());
            }
            group[88 + shift..92 + shift].copy_from_slice(
                &self
                    .numeric_iteration_depth(depth)
                    .unwrap_or(0)
                    .to_le_bytes(),
            );
            group[76 + shift..78 + shift]
                .copy_from_slice(&u16::from(o.iteration_final_only).to_le_bytes());
            if !o.visible {
                group[10] |= 1;
            }
            added.extend_from_slice(&group);
            return Ok(());
        }
        if let Kind::PointIteration(seed, image, depth) = o.kind {
            let (mut group, shift) = match depth {
                IterationDepth::Fixed(_) => (
                    include_bytes!("../../../../assets/point_iteration_group.bin").to_vec(),
                    0,
                ),
                IterationDepth::Value(id) => {
                    let mut group =
                        include_bytes!("../../../../assets/point_value_depth_iteration_group.bin")
                            .to_vec();
                    group[48..52].copy_from_slice(&(id as u32).to_le_bytes());
                    (group, 4)
                }
            };
            for (offset, id) in [(48, seed), (52, image), (56, image)] {
                group[offset + shift..offset + shift + 4]
                    .copy_from_slice(&(id as u32).to_le_bytes());
            }
            group[84 + shift..88 + shift].copy_from_slice(
                &self
                    .numeric_iteration_depth(depth)
                    .unwrap_or(0)
                    .to_le_bytes(),
            );
            group[72 + shift..74 + shift]
                .copy_from_slice(&u16::from(o.iteration_final_only).to_le_bytes());
            if !o.visible {
                group[10] |= 1;
            }
            added.extend_from_slice(&group);
            return Ok(());
        }
        if let Kind::IterationBinding(image, iteration) = o.kind {
            let mut group = self.iteration_binding_template(image, iteration).to_vec();
            group[48..52].copy_from_slice(&(image as u32).to_le_bytes());
            group[52..56].copy_from_slice(&(iteration as u32).to_le_bytes());
            if !o.visible {
                group[10] |= 1;
            }
            added.extend_from_slice(&group);
            return Ok(());
        }
        if let Kind::CroppedImage { source, polygon } = o.kind {
            let Kind::Image { png, .. } = &self.objects[source - 1].kind else {
                return Err("Cropped picture source is not a picture".into());
            };
            let dimensions = ImageFile::png_size(png)?;
            let mut group = ImageFile::cropped_picture_group(
                u32::try_from(source).map_err(|_| "Picture reference is too large")?,
                u32::try_from(polygon).map_err(|_| "Polygon reference is too large")?,
                dimensions,
            )?;
            if !o.visible {
                group[10] |= 1;
            }
            added.extend_from_slice(&group);
            return Ok(());
        }
        if let Kind::Image { png, placement } = &o.kind {
            let resource_id =
                u16::try_from(picture_resources.len()).map_err(|_| "Too many picture resources")?;
            let (mut group, resource) = match placement {
                ImagePlacement::Independent(transform) => {
                    let picture = ImageFile::independent_from_png(png, *transform)?;
                    (
                        picture.picture_group().to_vec(),
                        picture.resource_record().to_vec(),
                    )
                }
                ImagePlacement::Point { anchor, relative } => ImageFile::point_from_png(
                    png,
                    u32::try_from(*anchor).map_err(|_| "Picture reference is too large")?,
                    *relative,
                    resource_id,
                )?,
                ImagePlacement::Parallelogram {
                    top_left,
                    bottom_right,
                    bottom_left,
                } => ImageFile::parallelogram_from_png(
                    png,
                    u32::try_from(*top_left).map_err(|_| "Picture reference is too large")?,
                    u32::try_from(*bottom_right).map_err(|_| "Picture reference is too large")?,
                    u32::try_from(*bottom_left).map_err(|_| "Picture reference is too large")?,
                )?,
                _ => return Err("Adding this attached picture is not supported".into()),
            };
            if !o.visible {
                group[10] |= 1;
            }
            added.extend_from_slice(&group);
            picture_resources.push(resource);
            return Ok(());
        }
        if let Kind::PlainText { text, rect } = &o.kind {
            let mut group = if let Some(template) = &o.rich_text_override {
                template.encode_group(text, *rect)?
            } else {
                text_object::encode_plain_text_group(text, *rect)?
            };
            group = Self::caption_group_with_label(&group, o.label.as_ref())?;
            if !o.visible {
                group[10] |= 1;
            }
            added.extend_from_slice(&group);
            return Ok(());
        }
        let append_with_visibility = |added: &mut Vec<u8>, bytes: &[u8]| {
            let start = added.len();
            added.extend_from_slice(bytes);
            added[start + 10] = (added[start + 10] & !1) | u8::from(!o.visible);
        };
        match &o.kind {
            Kind::Parameter(group) => {
                append_with_visibility(added, group.as_bytes());
                return Ok(());
            }
            Kind::Calculation(group) => {
                append_with_visibility(added, group.as_bytes());
                return Ok(());
            }
            Kind::LengthPairCalculation(first, second, group) => {
                let remapped = group.remap_sources(*first as u32, *second as u32)?;
                append_with_visibility(added, remapped.as_bytes());
                return Ok(());
            }
            Kind::MeasuredCalculation(source, group) => {
                let remapped = group
                    .remap_source(u32::try_from(*source).map_err(|_| "Invalid measurement ID")?)?;
                append_with_visibility(added, remapped.as_bytes());
                return Ok(());
            }
            Kind::ParameterCalculation(source, group) => {
                let ids = calculation_source_ids(*source, group)
                    .into_iter()
                    .map(|id| id as u32)
                    .collect::<Vec<_>>();
                let remapped = group.remap_sources(&ids)?;
                append_with_visibility(added, remapped.as_bytes());
                return Ok(());
            }
            Kind::ValueTable(_, group)
            | Kind::ValueTablePair(_, _, group)
            | Kind::DataTable(_, group) => {
                append_with_visibility(added, group.as_bytes());
                return Ok(());
            }
            _ => {}
        }
        if let Kind::HideShowButton {
            targets,
            action,
            options,
            caption_flags,
            label,
            anchor,
        } = &o.kind
        {
            let ids = targets.iter().map(|&t| t as u32).collect::<Vec<_>>();
            let mut group =
                HideShowButtonGroup::from_original_template_targets(&ids, label, *anchor)?;
            group.set_action(*action);
            group.set_options(*options);
            group.set_caption_flags(*caption_flags)?;
            group.set_hidden(!o.visible);
            group.set_presentation_suppressed(o.presentation_suppressed);
            added.extend_from_slice(&group.encode());
            return Ok(());
        }
        if let Kind::AnimationButton {
            targets,
            label,
            anchor,
            settings,
        } = &o.kind
        {
            let ids = targets.iter().map(|&t| t as u32).collect::<Vec<_>>();
            let mut group =
                AnimationButtonGroup::from_original_template_targets(&ids, label, *anchor)?;
            group.set_hidden(!o.visible);
            group.set_settings_list(settings)?;
            added.extend_from_slice(&group.encode());
            return Ok(());
        }
        if let Kind::SoundButton {
            functions,
            label,
            anchor,
        } = &o.kind
        {
            let ids = functions.iter().map(|&f| f as u32).collect::<Vec<_>>();
            let mut group = SoundButtonGroup::from_original_template_targets(&ids, label, *anchor)?;
            group.set_hidden(!o.visible);
            added.extend_from_slice(&group.encode());
            return Ok(());
        }
        if let Kind::MovementButton {
            pairs,
            speed,
            follow,
            label,
            anchor,
        } = &o.kind
        {
            let mut group = MovementButtonGroup::from_original_template_pairs(
                &pairs
                    .iter()
                    .map(|&(source, destination)| (source as u32, destination as u32))
                    .collect::<Vec<_>>(),
                label,
                *anchor,
            )?;
            group.set_speed(*speed);
            group.set_follows_destination(*follow);
            group.set_hidden(!o.visible);
            added.extend_from_slice(&group.encode());
            return Ok(());
        }
        if let Kind::ScrollButton {
            target,
            placement,
            label,
            anchor,
        } = &o.kind
        {
            let mut group =
                ScrollButtonGroup::from_original_template(*target as u32, label, *anchor)?;
            group.set_placement(*placement);
            group.set_hidden(!o.visible);
            added.extend_from_slice(&group.encode());
            return Ok(());
        }
        if let Kind::PresentationButton {
            targets,
            mode,
            options,
            label,
            anchor,
        } = &o.kind
        {
            let ids = targets.iter().map(|&t| t as u32).collect::<Vec<_>>();
            let mut group =
                PresentationButtonGroup::from_original_template_targets(&ids, label, *anchor)?;
            group.set_options(*mode, *options);
            group.set_hidden(!o.visible);
            group.set_presentation_suppressed(o.presentation_suppressed);
            added.extend_from_slice(&group.encode());
            return Ok(());
        }
        if let Kind::LinkUrlButton { url, label, anchor } = &o.kind {
            let mut group = LinkUrlButtonGroup::from_original_template(url, label, *anchor)?;
            let index = self.objects[..o.id - 1]
                .iter()
                .filter(|object| !object.deleted)
                .count();
            group.set_page_object_index(index)?;
            group.set_hidden(!o.visible);
            added.extend_from_slice(&group.encode());
            return Ok(());
        }
        if let Some(group) = self.graph_template_group(o)? {
            added.extend_from_slice(&group);
            return Ok(());
        }
        let finish_function_group =
            |added: &mut Vec<u8>, mut group: Vec<u8>, apply_name: bool| -> Result<(), String> {
                if let Some(anchor) = o.function_anchor {
                    function_records::set_group_expression_anchor(&mut group, anchor)?;
                }
                if apply_name && let Some(name) = &o.function_name {
                    function_records::set_group_definition_name(&mut group, name)?;
                }
                if !o.visible {
                    group[10] |= 1;
                }
                added.extend_from_slice(&group);
                Ok(())
            };
        match &o.kind {
            Kind::DataFunction {
                source,
                frame,
                smoothing,
            } => {
                return finish_function_group(
                    added,
                    super::data_function::data_function_group(*source, *frame, *smoothing)?,
                    true,
                );
            }
            Kind::FunctionDefinition(expression) => {
                return finish_function_group(
                    added,
                    function_records::encode_definition_group(expression)?,
                    true,
                );
            }
            Kind::ReferencedFunction(sources, expression) => {
                let mut group =
                    function_records::encode_referenced_definition_group(sources, expression)?;
                // Native's template uses a later style in its own drawing namespace.
                // Newly authored formulas use this drawing's existing default style.
                let font = sketchpad_format::records_from(&group, 0)
                    .map_err(|error| error.to_string())?
                    .into_iter()
                    .find(|r| r.kind == record_kind::GOBJ_LABEL_STYLE && r.data.len() == 2)
                    .ok_or("Missing function text style")?;
                group[font.data.start..font.data.end].copy_from_slice(&0_u16.to_le_bytes());
                return finish_function_group(added, group, true);
            }
            Kind::DerivativeFunction(sources, expression) => {
                return finish_function_group(
                    added,
                    function_records::encode_derivative_group(sources, expression)?,
                    false,
                );
            }
            _ => {}
        }
        if let Kind::FunctionPlot(definition, frame, min, max, samples, mode) = o.kind {
            let expression = self
                .function_expression(definition)
                .ok_or("Invalid function definition")?;
            let mut group = function_records::encode_plot_group_with_range(
                expression,
                definition,
                frame,
                function_records::PlotSettings {
                    min,
                    max,
                    samples,
                    presentation: o.plot_presentation.unwrap_or_default(),
                },
                mode,
            )?;
            if !o.visible {
                group[10] |= 1;
            }
            added.extend_from_slice(&group);
            return Ok(());
        }
        if let Kind::ParametricPlot(x, y, frame, min, max, samples, mode) = o.kind {
            let mut group = function_records::encode_parametric_plot_group(
                x,
                y,
                frame,
                function_records::PlotSettings {
                    min,
                    max,
                    samples,
                    presentation: o.plot_presentation.unwrap_or_default(),
                },
                mode == PlotPointsMode::Polar,
            )?;
            if !o.visible {
                group[10] |= 1;
            }
            added.extend_from_slice(&group);
            return Ok(());
        }
        if let Kind::NumericCoordinatePoint(x, y, frame, mode) = o.kind {
            // Native PlotXY has only its point header and three references.
            let mut point_header = [
                if mode == PlotPointsMode::Polar {
                    70
                } else {
                    69
                },
                0,
                0,
                0,
                0,
                0,
                1,
                0,
                56,
                0,
                33,
                2,
                255,
                0,
                0,
                0,
                255,
                255,
                81,
                92,
                193,
                189,
                240,
                255,
                0,
                0,
                0,
                0,
            ];
            if !o.visible {
                point_header[2] |= 1;
            }
            return append_framed_group(
                added,
                &point_header,
                &local_refs(&[x, y, frame]),
                &[],
                o.label.as_ref(),
                LabelPlacement::AfterRefs,
            );
        }
        if let Kind::PlottedPoint(frame, mode, stored) = o.kind {
            let mut group =
                plot_points_records::encode_frame_point_group(frame as u32, mode, stored)?;
            if !o.visible {
                group[10] |= 1;
            }
            if let Some(label) = &o.label {
                let end = group.len() - 8;
                group.splice(
                    end..end,
                    crate::text_records::encode_point_label_records(label),
                );
            }
            added.extend_from_slice(&group);
            return Ok(());
        }
        let finish_axis_point =
            |added: &mut Vec<u8>, mut group: Vec<u8>, label_offset: usize| -> Result<(), String> {
                group[12] = u8::from(o.tracing);
                if let Some(style) = o.visual_style {
                    crate::style_records::set_visual_style(&mut group[8..36], style)?;
                }
                if o.presentation_suppressed {
                    group[10] |= 2;
                }
                if !o.visible {
                    group[10] |= 1;
                }
                if let Some(label) = &o.label {
                    let labels = crate::text_records::encode_point_label_records(label);
                    group.splice(label_offset..label_offset, labels);
                }
                added.extend_from_slice(&group);
                Ok(())
            };
        if let Kind::PathValuePoint(source, axis) = o.kind {
            return finish_axis_point(
                added,
                plot_axis_records::encode_group([source as u32, axis as u32])?,
                56,
            );
        }
        if let Kind::PathLiteralPoint(axis, value) = o.kind {
            return finish_axis_point(
                added,
                plot_axis_records::encode_literal_group(axis as u32, value)?,
                72,
            );
        }
        if let Kind::SampledMapped(ref definition) = o.kind {
            let mut h = header(102);
            if !o.visible {
                h[2] |= 1;
            }
            let refs = local_refs(&definition.native_references());
            return append_framed_group(
                added,
                &h,
                &refs,
                &[(record_kind::PLOT_RANGE, definition.range_payload())],
                o.label.as_ref(),
                LabelPlacement::AfterExtra,
            );
        }
        if let Kind::SampledImage(ref definition) = o.kind {
            if !definition.supported(&self.objects, o.page, o.id) {
                return Err("Invalid sampled picture source roles".into());
            }
            let mut h = header(96);
            h[2] = u8::from(!o.visible) | (u8::from(o.presentation_suppressed) << 1);
            h[4] = u8::from(o.tracing);
            let refs = definition
                .native_references()
                .into_iter()
                .map(|id| {
                    u32::try_from(id)
                        .map(LocalRef::new)
                        .map_err(|_| "Sampled picture reference is too large".to_string())
                })
                .collect::<Result<Vec<_>, _>>()?;
            let mut constraint = [0u8; 8];
            constraint[..4].copy_from_slice(&96u32.to_le_bytes());
            constraint[4..].copy_from_slice(&definition.resolution().to_le_bytes());
            return append_framed_group(
                added,
                &h,
                &refs,
                &[
                    (record_kind::GOBJ_CONSTRAINT, &constraint),
                    (record_kind::PLOT_RANGE, definition.range_payload()),
                ],
                None,
                LabelPlacement::None,
            );
        }
        if let Kind::ParameterLocus(ref refs, min, max, samples) = o.kind {
            let target = *refs.first().ok_or("Parameter locus has no target")?;
            let subtype = super::kind::parameter_locus_subtype(&self.objects, target)
                .ok_or("Unsupported parameter locus target")?;
            let mut h = [
                97,
                0,
                0,
                0,
                0,
                0,
                6,
                0,
                subtype as u8,
                0,
                34,
                1,
                128,
                0,
                0,
                0,
                255,
                255,
                81,
                92,
                193,
                189,
                240,
                255,
                0,
                0,
                0,
                0,
            ];
            if !o.visible {
                h[2] |= 1;
            }
            let mut range = min.to_le_bytes().to_vec();
            range.extend_from_slice(&max.to_le_bytes());
            range.extend_from_slice(&samples.to_le_bytes());
            range.extend_from_slice(&[
                4, 0, 3, 0, 0, 0, 0, 0, 36, 98, 92, 1, 1, 0, 0, 0, 0, 0, 0, 0,
            ]);
            let driver = *refs.get(1).ok_or("Parameter locus has no driver")?;
            let profile = super::kind::parameter_locus_driver_profile(&self.objects, driver)
                .ok_or("Parameter locus has no supported numeric driver")?;
            range[32..36].copy_from_slice(&profile.tag().to_le_bytes());
            return append_framed_group(
                added,
                &h,
                &local_refs(refs),
                &[(record_kind::PLOT_RANGE, &range)],
                None,
                LabelPlacement::None,
            );
        }
        if let Kind::Locus(ref refs, samples) = o.kind {
            let mut h = [
                35, 0, 0, 0, 0, 0, 6, 0, 42, 0, 0x22, 1, 0x80, 0, 0, 0, 0xff, 0xff, 0x39, 0x20,
                0xc1, 0xbd, 0xf0, 0xff, 0, 0, 0, 0,
            ];
            let target = *refs.first().ok_or("Locus has no traced object")?;
            let target_kind = &self
                .objects
                .get(target.saturating_sub(1))
                .ok_or("Missing locus target")?
                .kind;
            let straight_target = is_locus_straight_kind(target_kind);
            let curved_target = target_kind.is_circle()
                || is_arc_kind(target_kind)
                || super::kind::is_locus_curve_collection(&self.objects, target);
            let polygon_target = is_locus_polygon_kind(target_kind);
            if polygon_target {
                h[8] = 43;
                h[10] = 0x21;
                h[12..16].copy_from_slice(&[0xff, 0xb2, 0x66, 0]);
                h[17] = 0x7f;
                let flavor = target_kind
                    .transform_definition()
                    .filter(|definition| definition.element() == ElementType::Polygon)
                    .map(|definition| definition.wire_flavor());
                match flavor {
                    Some(NativeTransformFlavor::FixedPolar) => {
                        h[18..20].copy_from_slice(&[0xf0, 0x3f]);
                    }
                    Some(NativeTransformFlavor::FixedCartesian) => {
                        h[18..20].copy_from_slice(&[0, 0x40]);
                    }
                    _ => {}
                }
                let rank = if matches!(
                    flavor,
                    Some(
                        NativeTransformFlavor::Vector
                            | NativeTransformFlavor::FixedPolar
                            | NativeTransformFlavor::FixedCartesian
                    )
                ) {
                    2u32
                } else {
                    1u32
                };
                h[20..24].copy_from_slice(&rank.to_le_bytes());
            } else if straight_target || curved_target {
                h[8] = 43;
                h[12..16].copy_from_slice(if curved_target {
                    &[0x66, 0xb2, 0x66, 0]
                } else {
                    &[0x66, 0x66, 0xb2, 0]
                });
            }
            if !o.visible {
                h[2] = 1;
            }
            let path = *refs.get(1).ok_or("Locus has no path")?;
            let driver = *refs.get(2).ok_or("Locus has no moving point")?;
            let (_, closure) =
                super::locus::locus_driver_range_info_for_path(&self.objects, driver, path)
                    .ok_or("Unsupported locus moving point")?;
            let [minimum, maximum] = self
                .locus_sampling_interval(o.id)
                .ok_or("Invalid locus interval")?;
            let mut range = Vec::with_capacity(40);
            range.extend_from_slice(&minimum.to_le_bytes());
            range.extend_from_slice(&maximum.to_le_bytes());
            range.extend_from_slice(&samples.to_le_bytes());
            range.extend_from_slice(&[
                4,
                0,
                closure as u8,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                u8::from(!(straight_target || curved_target || polygon_target)),
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            ]);
            return append_framed_group(
                added,
                &h,
                &local_refs(refs),
                &[(record_kind::PLOT_RANGE, &range)],
                None,
                LabelPlacement::None,
            );
        }
        if let Kind::SlopeMeasurement(line, frame) = o.kind {
            let group = graph::slope_measurement_group(line, frame)?;
            return finish_measurement_group(
                added,
                group,
                64,
                measurement_row,
                o.visible,
                o.label.as_ref(),
            );
        }
        if let Kind::CoordinateMeasurement {
            kind,
            first,
            second,
            frame,
        } = o.kind
        {
            let mut refs = vec![u32::try_from(first).map_err(|_| "Too many objects")?];
            if let Some(second) = second {
                refs.push(u32::try_from(second).map_err(|_| "Too many objects")?);
            }
            refs.push(u32::try_from(frame).map_err(|_| "Too many objects")?);
            let mut group = coordinate_measure_records::encode_group(kind, &refs)?;
            if kind == CoordinateMeasureKind::Coordinates {
                let name = self
                    .coordinate_point_name(first)
                    .ok_or("Missing coordinate point")?;
                coordinate_measure_records::set_coordinates_name(&mut group, &name)?;
            }
            let format_offset = if second.is_some() { 68 } else { 64 };
            return finish_measurement_group(
                added,
                group,
                format_offset,
                measurement_row,
                o.visible,
                o.label.as_ref(),
            );
        }
        if let Kind::ValueEquation {
            kind,
            first,
            second,
        } = o.kind
        {
            let references = [
                u32::try_from(first).map_err(|_| "Too many objects")?,
                u32::try_from(second).map_err(|_| "Too many objects")?,
            ];
            let mut group = if kind == ValueEquationKind::PointValue
                && self
                    .objects
                    .get(second.saturating_sub(1))
                    .is_some_and(|object| {
                        matches!(
                            straight_kind_mode(&object.kind),
                            Some(LineMode::Ray | LineMode::Line)
                        )
                    }) {
                value_equation_records::encode_straight_point_value_group(references)?
            } else if kind == ValueEquationKind::PointValue
                && matches!(
                    self.objects
                        .get(second.saturating_sub(1))
                        .map(|object| &object.kind),
                    Some(Kind::CenterArc(..))
                )
            {
                value_equation_records::encode_circle_arc_point_value_group(references)?
            } else if kind == ValueEquationKind::PointValue
                && matches!(
                    self.objects
                        .get(second.saturating_sub(1))
                        .map(|object| &object.kind),
                    Some(
                        Kind::ThreePointArc(_, _, _)
                            | Kind::ArcOnCircle(_, _, _)
                            | Kind::CenterArc(_, _, _)
                    )
                )
            {
                let Some(crate::value_equation_records::EquationValue::PointValue(parameter)) =
                    self.value_equation_value(o.id)
                else {
                    return Err("Value of Point requires a defined arc parameter".into());
                };
                value_equation_records::encode_arc_point_value_group(
                    references,
                    matches!(self.objects[second - 1].kind, Kind::ThreePointArc(_, _, _)),
                    parameter,
                )?
            } else {
                value_equation_records::encode_group(kind, references)?
            };
            if kind == ValueEquationKind::PointValue {
                Self::place_measurement(&mut group, 64, measurement_row)?;
            }
            if !o.visible {
                group[10] |= 1;
            }
            added.extend_from_slice(&Self::caption_group_with_label(&group, o.label.as_ref())?);
            return Ok(());
        }
        if let Some(template) = single_host_measurement_template(&o.kind) {
            let host = match o.kind {
                Kind::SegmentLength(id)
                | Kind::PolygonPerimeter(id)
                | Kind::CircleCircumference(id)
                | Kind::CircleRadius(id)
                | Kind::CircleArea(id)
                | Kind::PolygonArea(id)
                | Kind::ArcAngle(id)
                | Kind::ArcLength(id) => id,
                _ => unreachable!(),
            };
            let (group, format_offset) = if matches!(o.kind, Kind::ArcLength(_)) {
                Self::arc_length_measurement_group(&[host as u32])?
            } else {
                let mut group = template.to_vec();
                group[48..52].copy_from_slice(&(host as u32).to_le_bytes());
                (group, 60)
            };
            return finish_measurement_group(
                added,
                group,
                format_offset,
                measurement_row,
                o.visible,
                o.label.as_ref(),
            );
        }
        if let Kind::PointDistance(a, b) | Kind::PointLineDistance(a, b) = o.kind {
            let mut group = if matches!(o.kind, Kind::PointLineDistance(_, _)) {
                include_bytes!("../../../../assets/point_line_distance_measurement_group.bin")
                    .to_vec()
            } else {
                include_bytes!("../../../../assets/distance_measurement_group.bin").to_vec()
            };
            group[48..52].copy_from_slice(&(a as u32).to_le_bytes());
            group[52..56].copy_from_slice(&(b as u32).to_le_bytes());
            return finish_measurement_group(
                added,
                group,
                64,
                measurement_row,
                o.visible,
                o.label.as_ref(),
            );
        }
        if let Kind::SegmentRatio(a, b) | Kind::PointRatio(a, b, _) = o.kind {
            let references = match o.kind {
                Kind::SegmentRatio(_, _) => vec![a as u32, b as u32],
                Kind::PointRatio(_, _, c) => vec![a as u32, b as u32, c as u32],
                _ => unreachable!(),
            };
            let (group, format_offset) = Self::ratio_measurement_group(&references)?;
            return finish_measurement_group(
                added,
                group,
                format_offset,
                measurement_row,
                o.visible,
                o.label.as_ref(),
            );
        }
        if let Kind::CircleArcLength(arc, start, end) = o.kind {
            let (group, format_offset) =
                Self::arc_length_measurement_group(&[arc as u32, start as u32, end as u32])?;
            return finish_measurement_group(
                added,
                group,
                format_offset,
                measurement_row,
                o.visible,
                o.label.as_ref(),
            );
        }
        if let Kind::PolarAngleValue(a, b, c)
        | Kind::VertexAngleValue(a, b, c)
        | Kind::SignedAngleValue(a, b, c)
        | Kind::AngleMarker(a, b, c, _) = o.kind
        {
            let code = match o.kind {
                Kind::SignedAngleValue(..) => 114,
                Kind::PolarAngleValue(..) => 115,
                Kind::VertexAngleValue(..) => 116,
                _ => 113,
            };
            let mut h = styled_object_header(code, o, false)?;
            h[4] = 0;
            let presentation = o.angle_marker_style.unwrap();
            h[16..18].copy_from_slice(&presentation.opacity.to_le_bytes());
            let mut marker = [1, 0, 1, 0, 0, 0, 0, 0, 254, 254, 254, 0];
            if let Kind::AngleMarker(_, _, _, style) = o.kind {
                marker[..2].copy_from_slice(&style.to_le_bytes());
            }
            marker[2..4].copy_from_slice(&u16::from(presentation.arrow).to_le_bytes());
            return append_framed_group(
                added,
                &h,
                &local_refs(&[a, b, c]),
                &[(record_kind::ANGLE_MARKER, &marker)],
                o.label.as_ref(),
                LabelPlacement::AfterExtra,
            );
        }
        let segment_marker = match o.kind {
            Kind::SegmentMarker {
                host,
                parameter,
                count,
            } => Some((host, parameter, u32::from(count), 1_u32)),
            Kind::SegmentArrow {
                host,
                parameter,
                forward,
            } => Some((host, parameter, 0x0001_0001, u32::from(forward))),
            _ => None,
        };
        if let Some((host, parameter, marker_kind, marker_tail)) = segment_marker {
            if !parameter.is_finite()
                || !(0.0..=1.0).contains(&parameter)
                || !matches!(marker_kind, 1..=3 | 0x0001_0001)
                || !self
                    .objects
                    .get(host.saturating_sub(1))
                    .is_some_and(|parent| {
                        !parent.deleted
                            && parent.page == o.page
                            && super::kind::is_segment_kind(&parent.kind)
                    })
            {
                return Err("Invalid segment marker".into());
            }
            let mut h = styled_object_header(121, o, false)?;
            h[4] = 0;
            let mut marker = [0u8; 16];
            marker[..8].copy_from_slice(&parameter.to_le_bytes());
            marker[8..12].copy_from_slice(&marker_kind.to_le_bytes());
            marker[12..16].copy_from_slice(&marker_tail.to_le_bytes());
            return append_framed_group(
                added,
                &h,
                &[LocalRef::new(host as u32)],
                &[(record_kind::SEGMENT_MARKER, &marker)],
                None,
                LabelPlacement::None,
            );
        }
        if let Kind::NumericAlias {
            source,
            unit: crate::table_records::NumericUnit::Degrees,
        } = o.kind
        {
            let mut group =
                include_bytes!("../../../../assets/angle_measurement_group.bin").to_vec();
            group[8..10].copy_from_slice(&120_u16.to_le_bytes());
            group[36..40].copy_from_slice(&8_u32.to_le_bytes());
            group[44..48].copy_from_slice(&1_u32.to_le_bytes());
            group[48..52].copy_from_slice(&(source as u32).to_le_bytes());
            group.drain(52..60);
            return finish_measurement_group(
                added,
                group,
                60,
                measurement_row,
                o.visible,
                o.label.as_ref(),
            );
        }
        if let Kind::AngleMeasurement(a, b, c) = o.kind {
            let mut group =
                include_bytes!("../../../../assets/angle_measurement_group.bin").to_vec();
            group[48..52].copy_from_slice(&(a as u32).to_le_bytes());
            group[52..56].copy_from_slice(&(b as u32).to_le_bytes());
            group[56..60].copy_from_slice(&(c as u32).to_le_bytes());
            return finish_measurement_group(
                added,
                group,
                68,
                measurement_row,
                o.visible,
                o.label.as_ref(),
            );
        }
        if matches!(o.kind, Kind::TransformedCroppedImage(..)) {
            return Err("Adding a transformed cropped picture is not supported".into());
        }
        if let Some(definition) = o.kind.transform_definition() {
            use super::transform_wire::{PolygonWire, TransformWirePresentation};
            let polygon = if definition.element() == ElementType::Polygon {
                Some(PolygonWire {
                    vertex_count: polygon_vertex_count_for_encoding(
                        &self.objects,
                        definition.source(),
                    )
                    .ok_or("Interior transform requires a supported polygon source")?,
                    interior_order: o.interior_order.ok_or("Missing polygon drawing order")?,
                    vector_locus_target: definition.wire_flavor() == NativeTransformFlavor::Vector
                        && self.objects.iter().any(|candidate| {
                            !candidate.deleted
                                && matches!(&candidate.kind,
                                Kind::Locus(refs, _) if refs.first() == Some(&o.id))
                        }),
                })
            } else {
                None
            };
            let mut group = super::transform_wire::encode_group(
                &definition,
                TransformWirePresentation {
                    visible: o.visible,
                    label: o.label.as_ref(),
                    polygon,
                    region_order: if matches!(
                        definition.element(),
                        ElementType::Sector | ElementType::CircularSegment | ElementType::Disk
                    ) {
                        Some(o.interior_order.ok_or("Missing region drawing order")?)
                    } else {
                        None
                    },
                    visual_style: o.visual_style,
                },
            )?;
            if o.presentation_suppressed {
                group[10] |= 2;
            }
            added.extend_from_slice(&group);
            return Ok(());
        }
        let (code, refs): (u16, Vec<usize>) = match o.kind {
            Kind::IterationPointAlias(binding) => (88, vec![binding]),
            Kind::Free(_) => (0, vec![]),
            Kind::PointOnSegment(host, _)
            | Kind::PointOnRay(host, _)
            | Kind::PointOnLine(host, _)
            | Kind::PointOnCircle(host, _, _)
            | Kind::PointOnArc(host, _)
            | Kind::PointOnSector(host, _)
            | Kind::PointOnCircularSegment(host, _)
            | Kind::PointOnCurve(host, _)
            | Kind::PointOnPolygon(host, _, _) => (15, vec![host]),
            Kind::Midpoint(_, _) => (
                1,
                vec![
                    o.midpoint_host
                        .ok_or("Midpoint requires an existing segment")?,
                ],
            ),
            Kind::SegmentMidpoint(host) => (1, vec![host]),
            Kind::Segment(a, b) => (2, vec![a, b]),
            Kind::Circle(a, b) => (3, vec![a, b]),
            Kind::CircleBySegment(a, b) => (4, vec![a, b]),
            Kind::Polygon(ref vertices) => (8, vertices.clone()),
            Kind::Perpendicular(a, b) => (5, vec![a, b]),
            Kind::Parallel(a, b) => (6, vec![a, b]),
            Kind::Bisector(a, b, c) => (7, vec![a, b, c]),
            Kind::Intersection(a, b) => (9, vec![a, b]),
            Kind::CurveIntersection(a, b, _) => (98, vec![a, b]),
            Kind::BoundaryIntersection(a, b) => (93, vec![a, b]),
            Kind::LineCircleIntersection(a, b, variant) => {
                (if variant == 0 { 12 } else { 11 }, vec![a, b])
            }
            Kind::CircleCircleIntersection(a, b, variant) => {
                (if variant == 0 { 14 } else { 13 }, vec![a, b])
            }
            Kind::Line(a, b) => (63, vec![a, b]),
            Kind::Ray(a, b) => (64, vec![a, b]),
            Kind::ThreePointArc(a, b, c) => (81, vec![a, b, c]),
            Kind::ArcOnCircle(a, b, c) => (79, vec![a, b, c]),
            Kind::CenterArc(a, b, c) => (80, vec![a, b, c]),
            Kind::SectorBoundary(arc) => (82, vec![arc]),
            Kind::CircularSegmentBoundary(arc) => (83, vec![arc]),
            Kind::CircleInterior(circle) => (10, vec![circle]),
            _ => return Err("Unsupported new object".into()),
        };
        let mut h = header(code);
        if let Kind::Polygon(ref vertices) = o.kind {
            h[8..10].copy_from_slice(
                &polygon_subtype(vertices.len())
                    .ok_or("Polygon has too many vertices")?
                    .to_le_bytes(),
            );
        }
        if !o.visible {
            h[2] = 1;
        }
        if o.presentation_suppressed {
            h[2] |= 2;
        }
        if o.kind.is_filled_region() {
            h[20..24].copy_from_slice(
                &o.interior_order
                    .ok_or("Missing polygon drawing order")?
                    .to_le_bytes(),
            );
        }
        let label_placement = if matches!(
            o.kind,
            Kind::CurveIntersection(..)
                | Kind::PointOnSegment(..)
                | Kind::PointOnRay(..)
                | Kind::PointOnLine(..)
                | Kind::PointOnCircle(..)
                | Kind::PointOnArc(..)
                | Kind::PointOnSector(..)
                | Kind::PointOnCircularSegment(..)
                | Kind::PointOnCurve(..)
                | Kind::PointOnPolygon(..)
        ) {
            LabelPlacement::AfterExtra
        } else if matches!(
            o.kind,
            Kind::IterationPointAlias(..)
                | Kind::Midpoint(..)
                | Kind::SegmentMidpoint(..)
                | Kind::Intersection(..)
                | Kind::BoundaryIntersection(..)
                | Kind::LineCircleIntersection(..)
                | Kind::CircleCircleIntersection(..)
        ) || is_straight_kind(&o.kind)
            || o.kind.is_circle()
            || is_arc_kind(&o.kind)
        {
            LabelPlacement::AfterRefs
        } else {
            LabelPlacement::BeforeRefs
        };
        if let Kind::Free(p) = o.kind {
            let mut pair = [0u8; 16];
            pair[..8].copy_from_slice(&p.x.to_le_bytes());
            pair[8..].copy_from_slice(&p.y.to_le_bytes());
            return append_framed_group(
                added,
                &h,
                &[],
                &[(record_kind::POINT_COORDS, &pair)],
                o.label.as_ref(),
                label_placement,
            );
        }
        let extra_payload: Option<Vec<u8>> = match o.kind {
            Kind::CurveIntersection(_, _, branch) => {
                let mut payload = Vec::with_capacity(8);
                payload.extend_from_slice(&98u32.to_le_bytes());
                payload.extend_from_slice(&branch.to_le_bytes());
                Some(payload)
            }
            Kind::PointOnSegment(_, t) => Some(point_param_constraint(14, t)),
            Kind::PointOnRay(host, t) | Kind::PointOnLine(host, t) => {
                let code =
                    super::kind::straight_point_constraint_subtype(&self.objects[host - 1].kind)
                        .ok_or("Invalid straight-point host")?;
                Some(point_param_constraint(code, t))
            }
            Kind::PointOnCurve(host, t) => {
                let subtype = super::curve_points::free_constraint_subtype(&self.objects, host)
                    .ok_or("Invalid curve-point host")?;
                Some(point_param_constraint(subtype, t))
            }
            Kind::PointOnSector(_, t) => Some(point_param_constraint(68, t)),
            Kind::PointOnCircularSegment(_, t) => Some(point_param_constraint(69, t)),
            Kind::PointOnArc(_, t) => Some(point_param_constraint(67, t)),
            Kind::PointOnPolygon(host, edge, t) => {
                let count = polygon_vertex_count_for_encoding(&self.objects, host)
                    .ok_or("Missing polygon boundary host")?;
                let subtype = super::decode::polygon_constraint_subtype(
                    &self.objects,
                    &self.original,
                    host,
                    count,
                )
                .ok_or("Too many polygon vertices")?;
                let mut payload = Vec::with_capacity(20);
                payload.extend_from_slice(&15u16.to_le_bytes());
                payload.extend_from_slice(&subtype.to_le_bytes());
                payload.extend_from_slice(&t.to_le_bytes());
                payload.extend_from_slice(&(edge as u32).to_le_bytes());
                payload.extend_from_slice(&[255, 255, 0, 0]);
                Some(payload)
            }
            Kind::PointOnCircle(_, x, y) => {
                let mut payload = Vec::with_capacity(20);
                payload.extend_from_slice(&[15, 0, 28, 0]);
                payload.extend_from_slice(&x.to_le_bytes());
                payload.extend_from_slice(&y.to_le_bytes());
                Some(payload)
            }
            _ => None,
        };
        let extra_slice: &[(u32, &[u8])] = match extra_payload.as_deref() {
            Some(payload) => &[(record_kind::GOBJ_CONSTRAINT, payload)],
            None => &[],
        };
        append_framed_group(
            added,
            &h,
            &local_refs(&refs),
            extra_slice,
            o.label.as_ref(),
            label_placement,
        )
    }
}

fn point_param_constraint(subtype: u8, t: f64) -> Vec<u8> {
    let mut payload = Vec::with_capacity(12);
    payload.extend_from_slice(&[15, 0, subtype, 0]);
    payload.extend_from_slice(&t.to_le_bytes());
    payload
}
