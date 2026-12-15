use super::calculations::{calculation_source_ids, calculation_source_units};
use super::iteration::{
    mapped_binding_kind, supported_branch_polygon_mapping, supported_iteration_values,
    supported_mapped_point_iteration, supported_point_iteration_mapping,
    supported_point_parameter_iteration,
};
use super::kind::{
    is_arc_kind, is_point_kind, is_segment_kind, is_straight_kind, literal_plot_path_accepts,
    locus_refs_match, parameter_locus_refs_match, polygon_vertex_count, straight_kind_mode,
};
use super::records::records;
use super::{Document, ImagePlacement, IterationDepth, Kind, LineMode, Object};
use crate::coordinate_measure_records::CoordinateMeasureKind;
use crate::image_records::ImageFile;
use crate::table_records::{
    CalculationGroup, LengthPairCalculationGroup, MeasuredCalculationGroup, NumericUnit,
    ParameterCalculationGroup, ParameterGroup, TableGroup,
};
use crate::value_equation_records::ValueEquationKind;
use crate::{plot_points_records, text_object};
use sketchpad_format::record_kind;
use std::collections::BTreeSet;

impl Document {
    pub fn can_save(&self) -> Result<(), String> {
        if self
            .objects
            .iter()
            .any(|object| matches!(object.kind, Kind::ToolInput(_) | Kind::ToolPointOnPath(_)))
        {
            return Err("Tool givens must be bound before saving a drawing".into());
        }
        // An untouched source document can be copied byte for byte even when
        // its geometry cannot yet be evaluated by this port. Revalidate once
        // anything has changed before serializing an edited document.
        if !self.dirty {
            return Ok(());
        }
        if self.image_read_only || (self.partial_view && self.page_count == 1) {
            self.encode_existing_state()?;
            return Ok(());
        }
        if self.page_count
            > records(&self.original)?
                .iter()
                .filter(|record| record.kind == record_kind::PAGE_START)
                .count()
        {
            self.encode_added_pages()?;
            return Ok(());
        }
        if self.page_count > 1 {
            if self.objects.iter().any(|object| object.deleted) {
                self.encode_multi_page_deletions()?;
            } else if self.has_pending_multi_page_additions() {
                self.encode_multi_page_additions()?;
            } else {
                self.encode_existing_state()?;
            }
            return Ok(());
        }
        if self.snap_points.len() != self.page_count
            || self.grid_dotted.len() != self.page_count
            || self.grid_form.len() != self.page_count
        {
            return Err("Invalid page grid state".into());
        }
        if self.objects.len() < self.source_count {
            return Err("Removing saved objects is not yet supported by the GSP writer".into());
        }
        if self.objects.iter().any(|o| o.deleted) && (!self.safe_structure || self.page_count != 1)
        {
            return Err("Deleting objects in this document cannot be saved safely".into());
        }
        let first_deleted = self.objects.iter().position(|object| object.deleted);
        let last_plot_related = self.objects.iter().rposition(|o| {
            !o.deleted
                && matches!(
                    o.kind,
                    Kind::FunctionDefinition(_)
                        | Kind::ReferencedFunction(_, _)
                        | Kind::DerivativeFunction(_, _)
                        | Kind::DataFunction { .. }
                        | Kind::FunctionPlot(_, _, _, _, _, _)
                        | Kind::ParametricPlot(_, _, _, _, _, _, _)
                        | Kind::PathLiteralPoint(_, _)
                        | Kind::PathValuePoint(_, _)
                        | Kind::PlottedPoint(_, _, _)
                        | Kind::NumericCoordinatePoint(_, _, _, _)
                        | Kind::GraphValuePoint(_, _)
                        | Kind::ParameterLocus(_, _, _, _)
                )
        });
        let only_independent_objects_deleted = self
            .objects
            .iter()
            .filter(|object| object.deleted)
            .all(|object| {
                matches!(object.kind, Kind::Free(_) | Kind::PlainText { .. })
                    && object.label.is_none()
            });
        if first_deleted.is_some_and(|first| last_plot_related.is_some_and(|last| first <= last))
            && self.objects[first_deleted.unwrap()..]
                .iter()
                .any(|object| !object.deleted)
            && !only_independent_objects_deleted
        {
            return Err(
                "Deleting an object before a surviving plot or function is not supported".into(),
            );
        }
        if self
            .objects
            .iter()
            .any(|o| o.deleted && matches!(o.kind, Kind::Image { .. }))
        {
            return Err("Removing a picture resource is not yet supported".into());
        }
        let pictures = self
            .objects
            .iter()
            .filter(|o| matches!(o.kind, Kind::Image { .. }))
            .collect::<Vec<_>>();
        if pictures.len() > 1
            && pictures.iter().any(|object| {
                object.id <= self.source_count
                    || !matches!(
                        object.kind,
                        Kind::Image {
                            placement: ImagePlacement::Point { .. },
                            ..
                        }
                    )
            })
        {
            return Err("Only new point-attached pictures can share a resource table".into());
        }
        for (i, o) in self.objects.iter().enumerate() {
            if o.id != i + 1 {
                return Err("Invalid object ID".into());
            }
            if o.deleted {
                continue;
            }
            if let Kind::Free(point) = o.kind
                && (!point.x.is_finite() || !point.y.is_finite())
            {
                return Err(format!("Non-finite coordinates in object {}", o.id));
            }
            if let Kind::PlainText { text, rect } = &o.kind {
                if let Some(template) = &o.rich_text_override {
                    template.encode_group(text, *rect)?;
                } else {
                    text_object::encode_plain_text_group(text, *rect)?;
                }
            }
            match &o.kind {
                Kind::ReferencedText { parents, text } => {
                    if !super::referenced_captions::supported(
                        parents,
                        text,
                        &self.objects,
                        o.page,
                        o.id,
                    ) {
                        return Err("Invalid referenced caption parents".into());
                    }
                }
                Kind::RayIteration(seed, image, ray, value) => {
                    if o.kind
                        .dependencies()
                        .iter()
                        .any(|id| *id == 0 || *id >= o.id)
                        || !self
                            .objects
                            .get(value.saturating_sub(1))
                            .is_some_and(|o| !o.deleted && o.kind.is_iteration_depth_value())
                        || !self
                            .objects
                            .get(seed.saturating_sub(1))
                            .is_some_and(|o| !o.deleted && matches!(o.kind, Kind::Free(_)))
                        || !supported_point_iteration_mapping(&self.objects, *seed, *image)
                        || !self.objects.get(ray.saturating_sub(1)).is_some_and(|o| {
                            !o.deleted && matches!(o.kind,Kind::Ray(a,b) if a==*seed&&b==*image)
                        })
                    {
                        return Err("Invalid carried ray iteration mapping or depth".into());
                    }
                }
                Kind::CurveIntersection(carrier, curve, _) => {
                    if !super::curve_intersection::supported(
                        &self.objects,
                        *carrier,
                        *curve,
                        o.page,
                        o.id,
                    ) {
                        return Err(format!("Invalid curve intersection {}", o.id));
                    }
                }
                Kind::BoundaryIntersection(straight, polygon) => {
                    if !super::boundary_intersection::supported(
                        &self.objects,
                        *straight,
                        *polygon,
                        o.page,
                        o.id,
                    ) {
                        return Err(format!("Invalid polygon boundary intersection {}", o.id));
                    }
                }
                Kind::SegmentMarker {
                    host,
                    parameter,
                    count,
                } => {
                    if !parameter.is_finite()
                        || !(0.0..=1.0).contains(parameter)
                        || !(1..=3).contains(count)
                        || *host == 0
                        || *host >= o.id
                        || !self.objects.get(*host - 1).is_some_and(|parent| {
                            !parent.deleted
                                && parent.page == o.page
                                && super::kind::is_segment_kind(&parent.kind)
                        })
                    {
                        return Err(format!("Invalid segment marker {}", o.id));
                    }
                }
                Kind::SegmentArrow {
                    host, parameter, ..
                } => {
                    if !parameter.is_finite()
                        || !(0.0..=1.0).contains(parameter)
                        || *host == 0
                        || *host >= o.id
                        || !super::segment_marker::arrow_host_supported(
                            &self.objects,
                            *host,
                            o.page,
                            o.id,
                        )
                    {
                        return Err(format!("Invalid segment arrow {}", o.id));
                    }
                }
                Kind::IterationPointAlias(binding) => {
                    if super::iteration_endpoint::binding_source(
                        &self.objects,
                        *binding,
                        o.page,
                        o.id,
                    )
                    .is_none()
                    {
                        return Err(format!("Invalid iteration point alias {}", o.id));
                    }
                }
                Kind::Colorized(definition) => {
                    if !definition.supported(&self.objects, o.page, o.id) {
                        return Err(format!("Invalid colorized geometry {}", o.id));
                    }
                }
                Kind::CoordinatePoint(definition) => {
                    if !definition.supported(&self.objects, o.page, o.id) {
                        return Err(format!("Invalid coordinate point {}", o.id));
                    }
                }
                Kind::MappedElement(definition) => {
                    if !definition.supported(&self.objects, o.page, o.id) {
                        return Err(format!("Invalid mapped element {}", o.id));
                    }
                }
                Kind::MappedPointIteration {
                    seeds,
                    branches,
                    carried,
                    depth,
                    ..
                } => {
                    let valid_depth = match depth {
                        IterationDepth::Fixed(n) => {
                            (1..=super::iteration::MAX_MAPPED_ITERATION_DEPTH).contains(n)
                        }
                        IterationDepth::Value(id) => {
                            *id > 0
                                && *id < o.id
                                && self.objects.get(id - 1).is_some_and(|p| {
                                    !p.deleted && p.kind.is_iteration_depth_value()
                                })
                        }
                    };
                    if !valid_depth
                        || !supported_mapped_point_iteration(
                            &self.objects,
                            seeds,
                            branches,
                            carried,
                        )
                    {
                        return Err(format!("Invalid mapped point iteration {}", o.id));
                    }
                }
                Kind::IterationBinding(image, iteration)
                    if self
                        .objects
                        .get(iteration.saturating_sub(1))
                        .is_some_and(|parent| {
                            matches!(parent.kind, Kind::MappedPointIteration { .. })
                        }) =>
                {
                    let Some(parent) = self.objects.get(iteration.saturating_sub(1)) else {
                        unreachable!()
                    };
                    let Kind::MappedPointIteration { carried, .. } = &parent.kind else {
                        unreachable!()
                    };
                    if *image == 0
                        || *image >= *iteration
                        || *iteration >= o.id
                        || parent.deleted
                        || parent.page != o.page
                        || !carried.contains(image)
                        || !self
                            .objects
                            .get(image.saturating_sub(1))
                            .is_some_and(|source| {
                                !source.deleted
                                    && source.page == o.page
                                    && (mapped_binding_kind(&source.kind))
                            })
                    {
                        return Err("Invalid mapped iteration binding".into());
                    }
                }
                Kind::PointIteration(seed, image, depth) => {
                    let valid_depth = match depth {
                        IterationDepth::Fixed(n) => (1..=128).contains(n),
                        IterationDepth::Value(id) => {
                            *id > 0
                                && *id < o.id
                                && self.objects.get(id - 1).is_some_and(|p| {
                                    !p.deleted && p.kind.is_iteration_depth_value()
                                })
                        }
                    };
                    if !valid_depth
                        || *seed == 0
                        || *image == 0
                        || *seed >= *image
                        || *image >= o.id
                        || !self
                            .objects
                            .get(seed - 1)
                            .is_some_and(|p| !p.deleted && matches!(p.kind, Kind::Free(_)))
                        || !supported_point_iteration_mapping(&self.objects, *seed, *image)
                    {
                        return Err("Invalid point iteration mapping or depth".into());
                    }
                }
                Kind::CircleIteration(seed, image, circle, depth) => {
                    let valid_depth = match depth {
                        IterationDepth::Fixed(n) => (1..=128).contains(n),
                        IterationDepth::Value(id) => {
                            *id > 0
                                && *id < o.id
                                && self.objects.get(id - 1).is_some_and(|p| {
                                    !p.deleted && p.kind.is_iteration_depth_value()
                                })
                        }
                    };
                    if !valid_depth
                        || o.kind
                            .dependencies()
                            .iter()
                            .any(|id| *id == 0 || *id >= o.id)
                        || !self
                            .objects
                            .get(seed.saturating_sub(1))
                            .is_some_and(|p| !p.deleted && matches!(p.kind, Kind::Free(_)))
                        || !supported_point_iteration_mapping(&self.objects, *seed, *image)
                        || !self.objects.get(circle.saturating_sub(1)).is_some_and(|p| {
                            !p.deleted && matches!(p.kind,Kind::Circle(a,b) if a==*seed&&b==*image)
                        })
                    {
                        return Err("Invalid carried circle iteration".into());
                    }
                }
                Kind::SegmentIteration(seed, image, segment, depth) => {
                    let valid_depth = match depth {
                        IterationDepth::Fixed(value) => (1..=128).contains(value),
                        IterationDepth::Value(id) => {
                            *id > 0
                                && *id < o.id
                                && self.objects.get(id - 1).is_some_and(|p| {
                                    !p.deleted && p.kind.is_iteration_depth_value()
                                })
                        }
                    };
                    if !valid_depth
                        || o.kind
                            .dependencies()
                            .iter()
                            .any(|id| *id == 0 || *id >= o.id)
                        || !supported_point_iteration_mapping(&self.objects, *seed, *image)
                        || !self
                            .objects
                            .get(segment.saturating_sub(1))
                            .is_some_and(|p| {
                                !p.deleted
                                    && matches!(p.kind,Kind::Segment(a,b) if a==*seed&&b==*image)
                            })
                    {
                        return Err("Invalid carried segment iteration".into());
                    }
                }
                Kind::BranchingPolygonIteration {
                    seed,
                    first,
                    second,
                    polygon,
                    segments,
                    depth,
                } => {
                    let valid_depth = match depth {
                        IterationDepth::Fixed(value) => (1..=128).contains(value),
                        IterationDepth::Value(id) => {
                            *id > 0
                                && *id < o.id
                                && self.objects.get(id - 1).is_some_and(|p| {
                                    !p.deleted && p.kind.is_iteration_depth_value()
                                })
                        }
                    };
                    if !valid_depth
                        || o.kind
                            .dependencies()
                            .iter()
                            .any(|id| *id == 0 || *id >= o.id)
                        || !supported_branch_polygon_mapping(
                            &self.objects,
                            *seed,
                            *first,
                            *second,
                            *polygon,
                            segments,
                        )
                    {
                        return Err("Invalid branching polygon iteration".into());
                    }
                }
                Kind::PointParameterIteration(
                    seed,
                    parameter,
                    image,
                    calculation,
                    label,
                    depth,
                ) => {
                    let valid_depth = match *depth {
                        IterationDepth::Fixed(value) => (1..=128).contains(&value),
                        IterationDepth::Value(id) => {
                            id > 0
                                && id < o.id
                                && id != *parameter
                                && self.objects.get(id - 1).is_some_and(|parent| {
                                    !parent.deleted && parent.kind.is_iteration_depth_value()
                                })
                        }
                    };
                    if !valid_depth
                        || [*seed, *parameter, *image, *calculation, *label]
                            .iter()
                            .any(|id| *id == 0 || *id >= o.id)
                        || !supported_point_parameter_iteration(
                            &self.objects,
                            *seed,
                            *parameter,
                            *image,
                            *calculation,
                            *label,
                        )
                    {
                        return Err("Invalid point and parameter iteration mapping".into());
                    }
                }
                Kind::IterationValues(iteration, values) => {
                    if !supported_iteration_values(&self.objects, o.page, o.id, *iteration, values)
                    {
                        return Err("Invalid iteration value series parents".into());
                    }
                }
                Kind::PointNumericLabel(point, value) => {
                    if [*point, *value].iter().any(|&id| {
                        id == 0
                            || id >= o.id
                            || !self
                                .objects
                                .get(id - 1)
                                .is_some_and(|parent| !parent.deleted && parent.page == o.page)
                    }) || !is_point_kind(&self.objects[*point - 1].kind)
                        || self.objects[*value - 1].kind.numeric_unit().is_none()
                    {
                        return Err("Invalid attached numeric label parents".into());
                    }
                }
                Kind::PointReferencedText {
                    point,
                    source,
                    text,
                } => {
                    if !super::point_numeric_labels::supported_referenced_label(
                        &self.objects,
                        o.page,
                        o.id,
                        *point,
                        *source,
                        text,
                    ) {
                        return Err("Invalid attached referenced text parents or roles".into());
                    }
                }
                Kind::Parameter(group) => {
                    ParameterGroup::parse(group.as_bytes())?;
                }
                Kind::Calculation(group) => {
                    CalculationGroup::parse(group.as_bytes())?;
                }
                Kind::MeasuredCalculation(source, group) => {
                    MeasuredCalculationGroup::parse(group.as_bytes())?;
                    if group.source_id() as usize != *source
                        || *source >= o.id
                        || !self
                            .objects
                            .get(source.saturating_sub(1))
                            .is_some_and(|object| {
                                !object.deleted && object.kind.is_distance_value()
                            })
                    {
                        return Err("Unsupported measured calculation source".into());
                    }
                }
                Kind::LengthPairCalculation(first, second, group) => {
                    LengthPairCalculationGroup::parse(group.as_bytes())?;
                    if group.sources() != [*first as u32, *second as u32]
                        || [*first, *second].iter().any(|&id| {
                            id >= o.id
                                || !self
                                    .objects
                                    .get(id.saturating_sub(1))
                                    .is_some_and(|parent| {
                                        !parent.deleted && parent.kind.is_distance_value()
                                    })
                        })
                    {
                        return Err("Invalid two-length calculation sources".into());
                    }
                }
                Kind::ParameterCalculation(source, group) => {
                    ParameterCalculationGroup::parse(group.as_bytes())?;
                    let sources = calculation_source_ids(*source, group);
                    if sources.iter().any(|id| {
                        *id == 0
                            || *id >= o.id
                            || self
                                .objects
                                .get(id - 1)
                                .is_none_or(|parent| parent.page != o.page)
                    }) {
                        return Err("Invalid calculation sources".into());
                    }
                    let units = calculation_source_units(group, &sources, &self.objects)
                        .ok_or("Invalid calculation sources")?;
                    if group.units_for_sources(&units)? != group.unit() {
                        return Err("Invalid calculation units".into());
                    }
                }
                Kind::ValueTable(source, group) => {
                    TableGroup::parse(group.as_bytes())?;
                    if group.source_id() as usize != *source
                        || !self.objects.get(source.saturating_sub(1)).is_some_and(|o| {
                            match &o.kind {
                                Kind::Parameter(parameter)
                                    if parameter.unit() == NumericUnit::Scalar =>
                                {
                                    match group.named_label_value() {
                                        Some((name, _)) => name == parameter.name(),
                                        None => parameter.name() == "t[1]",
                                    }
                                }
                                _ => false,
                            }
                        })
                    {
                        return Err("Unsupported table source".into());
                    }
                }
                Kind::ValueTablePair(first, second, group) => {
                    TableGroup::parse_pair(group.as_bytes())?;
                    if group.pair_source_ids() != Some([*first as u32, *second as u32])
                        || !matches!(self.objects.get(second - 1).map(|o| &o.kind), Some(Kind::Parameter(parameter)) if parameter.name() == "t[1]" && parameter.unit() == NumericUnit::Scalar)
                        || !matches!(self.objects.get(first - 1).map(|o| &o.kind), Some(Kind::Parameter(parameter)) if parameter.name() == "t[2]" && parameter.unit() == NumericUnit::Scalar)
                    {
                        return Err("Unsupported two-column table source".into());
                    }
                }
                Kind::DataTable(sources, group) => {
                    TableGroup::parse_general(group.as_bytes())?;
                    let page_base = self
                        .objects
                        .iter()
                        .find(|object| object.page == o.page)
                        .map(|object| object.id - 1)
                        .ok_or("General table page is missing")?;
                    let local_sources = sources
                        .iter()
                        .map(|id| id.checked_sub(page_base).map(|id| id as u32))
                        .collect::<Option<Vec<_>>>()
                        .ok_or("Invalid general table source")?;
                    if sources.len() < 2
                        || group.general_source_ids().as_deref() != Some(&local_sources)
                        || sources.iter().any(|id| {
                            *id == 0
                                || *id >= o.id
                                || self.objects.get(*id - 1).is_none_or(|parent| {
                                    parent.deleted
                                        || parent.page != o.page
                                        || parent.kind.numeric_unit().is_none()
                                            && !matches!(parent.kind, Kind::ReferencedText { .. })
                                })
                        })
                    {
                        return Err("Unsupported general table sources".into());
                    }
                }
                _ => {}
            }
            if let Kind::Image { png, placement } = &o.kind {
                ImageFile::png_size(png)?;
                let transform = match placement {
                    ImagePlacement::Independent(transform) => Some(transform),
                    ImagePlacement::Point { relative, .. } => Some(relative),
                    ImagePlacement::Rectangle { .. }
                    | ImagePlacement::Parallelogram { .. }
                    | ImagePlacement::Transformed(_) => None,
                };
                if transform.is_some_and(|values| values.iter().any(|value| !value.is_finite())) {
                    return Err(format!("Non-finite picture transform in object {}", o.id));
                }
                if o.id <= self.source_count && !self.image_read_only {
                    let source = ImageFile::parse(&self.original)?;
                    if source.png() != png.as_ref() {
                        return Err("Replacing a saved picture's PNG is not supported".into());
                    }
                }
                if let ImagePlacement::Transformed(definition) = placement {
                    let valid_source = self
                        .objects
                        .get(definition.source().saturating_sub(1))
                        .is_some_and(|parent| {
                            !parent.deleted
                                && parent.page == o.page
                                && matches!(&parent.kind, Kind::Image { png: source_png, .. } if source_png == png)
                        });
                    if definition.element() != super::transform_model::ElementType::Image
                        || !valid_source
                        || !super::transform_validation::definition_supported(self, definition)
                    {
                        return Err(format!(
                            "Invalid transformed picture dependencies in object {}",
                            o.id
                        ));
                    }
                }
            }
            if let Kind::CroppedImage { source, polygon } = o.kind {
                let Some(source_object) = self.objects.get(source.saturating_sub(1)) else {
                    return Err(format!("Invalid cropped picture source in object {}", o.id));
                };
                let Some(polygon_object) = self.objects.get(polygon.saturating_sub(1)) else {
                    return Err(format!("Invalid crop polygon in object {}", o.id));
                };
                if source >= o.id
                    || polygon >= o.id
                    || source_object.deleted
                    || polygon_object.deleted
                    || source_object.page != o.page
                    || polygon_object.page != o.page
                    || !matches!(source_object.kind, Kind::Image { .. })
                    || !polygon_object.kind.is_polygon()
                    || self
                        .polygon_points(polygon)
                        .is_none_or(|points| points.len() < 3)
                {
                    return Err(format!(
                        "Invalid cropped picture dependencies in object {}",
                        o.id
                    ));
                }
            }
            if o.label.is_some()
                && !is_point_kind(&o.kind)
                && !is_straight_kind(&o.kind)
                && !o.kind.is_circle()
                && !is_arc_kind(&o.kind)
                && o.kind.numeric_unit().is_none()
                && !matches!(
                    o.kind,
                    Kind::ValueEquation { .. }
                        | Kind::CoordinateMeasurement { .. }
                        | Kind::IterationValues(..)
                        | Kind::PlainText { .. }
                        | Kind::ReferencedText { .. }
                        | Kind::PointNumericLabel(..)
                        | Kind::PointReferencedText { .. }
                )
            {
                return Err(format!("Invalid object label in object {}", o.id));
            }
            if o.label.as_ref().is_some_and(|label| {
                if !is_straight_kind(&o.kind) && !o.kind.is_circle() && !is_arc_kind(&o.kind) {
                    return false;
                }
                label.geometric_parameter().is_none_or(|parameter| {
                    is_arc_kind(&o.kind) && !(0.0..=1.0).contains(&parameter)
                })
            }) {
                return Err(format!("Invalid geometric label in object {}", o.id));
            }
            if matches!(o.kind, Kind::PointOnSegment(_, t) | Kind::PointOnArc(_, t) | Kind::PointOnPolygon(_, _, t) if !t.is_finite() || !(0.0..=1.0).contains(&t))
                || matches!(o.kind, Kind::PointOnRay(_, t) if !t.is_finite() || t < 0.)
                || matches!(o.kind, Kind::PointOnLine(_, t) | Kind::PointOnSector(_, t) if !t.is_finite())
                || matches!(o.kind, Kind::PointOnCircularSegment(_, t) if !t.is_finite() || !(0.0..=1.0).contains(&t))
                || matches!(o.kind, Kind::PointOnCircle(_, x, y) if !x.is_finite() || !y.is_finite() || (x*x+y*y-1.).abs() > 1e-6)
            {
                return Err(format!("Invalid point constraint in object {}", o.id));
            }
            if matches!(o.kind, Kind::CircleInterior(source) if !super::circle_interior::supported_source(&self.objects, source, o.page, o.id))
            {
                return Err(format!("Invalid circle interior {}", o.id));
            }
            if matches!(o.kind, Kind::SectorBoundary(source) if !super::sector_boundary::supported_source(&self.objects, source, o.page, o.id))
                || matches!(o.kind, Kind::CircularSegmentBoundary(source) if !super::sector_boundary::supported_circular_segment_source(&self.objects, source, o.page, o.id))
                || matches!(o.kind, Kind::PointOnSector(host, _) if !super::sector_boundary::supported_host(&self.objects, host, o.page, o.id))
                || matches!(o.kind, Kind::PointOnCircularSegment(host, _) if !super::sector_boundary::supported_circular_segment_host(&self.objects, host, o.page, o.id))
            {
                return Err(format!("Invalid sector dependency in object {}", o.id));
            }
            super::transform_validation::validate_transform(self, o, i >= self.source_count)?;
            let refs = o.kind.dependencies();
            if refs
                .iter()
                .any(|&r| r == 0 || r >= o.id || self.objects[r - 1].deleted)
            {
                return Err(format!("Invalid dependency in object {}", o.id));
            }
            if i >= self.source_count {
                let point = |id: usize| is_point_kind(&self.objects[id - 1].kind);
                let valid = match &o.kind {
                    Kind::Segment(a, b)
                    | Kind::Circle(a, b)
                    | Kind::Ray(a, b)
                    | Kind::Line(a, b)
                    | Kind::Midpoint(a, b) => point(*a) && point(*b),
                    Kind::CircleBySegment(center, segment) => {
                        point(*center) && self.objects[*segment - 1].kind.is_defining_distance()
                    }
                    Kind::Polygon(vertices) => vertices.iter().all(|&id| point(id)),
                    _ => true,
                };
                if !valid {
                    return Err(format!(
                        "Invalid construction input types in object {}",
                        o.id
                    ));
                }
            }
            if let Kind::HideShowButton { targets, label, .. } = &o.kind
                && (self.page_count != 1
                    || targets.is_empty()
                    || targets
                        .iter()
                        .any(|&target| self.objects[target - 1].page != o.page)
                    || label.len() > u16::MAX as usize)
            {
                return Err(format!("Invalid Hide/Show button {}", o.id));
            }
            if let Kind::AnimationButton {
                targets,
                settings,
                label,
                ..
            } = &o.kind
                && (self.page_count != 1
                    || targets.is_empty()
                    || targets.len() != settings.len()
                    || targets
                        .iter()
                        .any(|&target| self.objects[target - 1].page != o.page)
                    || label.len() > u16::MAX as usize)
            {
                return Err(format!("Invalid Animation button {}", o.id));
            }
            if let Kind::AnimationButton { settings, .. } = &o.kind {
                for setting in settings {
                    setting
                        .validate()
                        .map_err(|error| format!("Invalid Animation button {}: {error}", o.id))?;
                }
            }
            if let Kind::SoundButton {
                functions, label, ..
            } = &o.kind
                && (self.page_count != 1
                    || !(1..=2).contains(&functions.len())
                    || functions.iter().enumerate().any(|(index, &function)| {
                        function == 0
                            || function >= o.id
                            || functions[..index].contains(&function)
                            || self.objects[function - 1].page != o.page
                            || !self.objects[function - 1].kind.is_function()
                    })
                    || label.len() > u16::MAX as usize)
            {
                return Err(format!("Invalid Sound button {}", o.id));
            }
            if let Kind::MovementButton { pairs, label, .. } = &o.kind
                && (pairs.is_empty()
                    || label.len() > u16::MAX as usize
                    || pairs.iter().any(|&(source, destination)| {
                        !self.movement_pair_valid(source, destination)
                            || self.objects[source - 1].page != o.page
                    }))
            {
                return Err(format!("Invalid Movement button {}", o.id));
            }
            if let Kind::ScrollButton { target, label, .. } = &o.kind
                && (self.page_count != 1
                    || *target == 0
                    || *target > self.objects.len()
                    || self.objects[*target - 1].page != o.page
                    || !is_point_kind(&self.objects[*target - 1].kind)
                    || self.position(*target).is_none()
                    || label.len() > u16::MAX as usize)
            {
                return Err(format!("Invalid Scroll button {}", o.id));
            }
            if let Kind::PresentationButton {
                targets,
                mode,
                options,
                label,
                ..
            } = &o.kind
                && (self.page_count != 1
                    || targets.is_empty()
                    || options.native_state as usize > targets.len()
                    || (*mode == crate::action_records::PresentationMode::Sequential
                        && options.stop != crate::action_records::PresentationStop::LastAction)
                    || targets.iter().enumerate().any(|(index, &target)| {
                        target == 0
                            || target >= o.id
                            || targets[..index].contains(&target)
                            || self.objects[target - 1].page != o.page
                            || !self.objects[target - 1].kind.is_action_button()
                    })
                    || label.len() > u16::MAX as usize)
            {
                return Err(format!("Invalid Presentation button {}", o.id));
            }
            if let Kind::LinkUrlButton { url, label, .. } = &o.kind
                && (self.page_count != 1
                    || url.is_empty()
                    || url.len() > u16::MAX as usize
                    || label.len() > u16::MAX as usize
                    || url.as_bytes().contains(&0)
                    || label.as_bytes().contains(&0))
            {
                return Err(format!("Invalid Link URL button {}", o.id));
            }
            if let Kind::Midpoint(a, b) = o.kind {
                let Some(host) = o.midpoint_host else {
                    return Err(format!("Midpoint {} has no segment host", o.id));
                };
                if host == 0
                    || host >= o.id
                    || self.objects[host - 1].deleted
                    || !matches!(self.objects[host - 1].kind, Kind::Segment(x, y) if (x == a && y == b) || (x == b && y == a))
                {
                    return Err(format!("Invalid segment host in midpoint {}", o.id));
                }
            }
            if let Kind::SegmentMidpoint(host) = o.kind
                && (host == 0
                    || host >= o.id
                    || !self.objects.get(host - 1).is_some_and(|parent| {
                        !parent.deleted && parent.page == o.page && is_segment_kind(&parent.kind)
                    }))
            {
                return Err(format!("Invalid finite segment host in midpoint {}", o.id));
            }
            if let Kind::ParameterLocus(ref refs, min, max, samples) = o.kind
                && (!min.is_finite()
                    || !max.is_finite()
                    || min >= max
                    || samples < 2
                    || !parameter_locus_refs_match(&self.objects, refs))
            {
                return Err(format!("Invalid parameter locus {}", o.id));
            }
            if let Kind::SampledMapped(ref definition) = o.kind
                && !definition.supported(&self.objects, o.page, o.id)
            {
                return Err(format!("Invalid sampled mapped construction {}", o.id));
            }
            if let Kind::SampledImage(ref definition) = o.kind
                && !definition.supported(&self.objects, o.page, o.id)
            {
                return Err(format!("Invalid sampled picture construction {}", o.id));
            }
            if let Kind::Locus(ref refs, samples) = o.kind
                && (samples < 2
                    || !locus_refs_match(&self.objects, refs)
                    || self.locus_segments(o.id, 2).is_none())
            {
                return Err(format!("Invalid locus {}", o.id));
            }
            if i >= self.source_count
                && let Kind::Polygon(vertices) = &o.kind
                && (vertices.len() < 3
                    || vertices.iter().collect::<BTreeSet<_>>().len() < 3
                    || self.polygon_points(o.id).is_none())
            {
                return Err(format!("Invalid polygon {}", o.id));
            }
            if matches!(o.kind, Kind::SegmentLength(_))
                && self
                    .segment_length_cm(o.id)
                    .is_none_or(|value| !value.is_finite())
            {
                return Err(format!("Invalid segment in length measurement {}", o.id));
            }
            if let Kind::PointDistance(first, second) = o.kind
                && ([first, second].iter().any(|&id| {
                    let parent = &self.objects[id - 1];
                    parent.page != o.page || !is_point_kind(&parent.kind)
                }) || self
                    .point_distance_cm(o.id)
                    .is_some_and(|value| !value.is_finite()))
            {
                return Err(format!("Invalid points in distance measurement {}", o.id));
            }
            if matches!(o.kind, Kind::PointLineDistance(_, _))
                && self.point_line_distance_cm(o.id).is_none()
            {
                return Err(format!(
                    "Invalid host in point-to-line distance measurement {}",
                    o.id
                ));
            }
            if matches!(o.kind, Kind::SegmentRatio(_, _) | Kind::PointRatio(_, _, _))
                && self.ratio_value(o.id).is_none()
            {
                return Err(format!("Invalid parents in ratio measurement {}", o.id));
            }
            if matches!(o.kind, Kind::GraphHorizontalUnit(_, step) | Kind::GraphVerticalUnit(_, step) if !step.is_finite() || step <= 0.0)
                || matches!(o.kind, Kind::DistanceVerticalUnit(_, step, _) if !step.is_finite() || step <= 0.0)
                || matches!(o.kind, Kind::GraphAxis(_, _, axis) if !matches!(axis, 0 | 1 | 0x1_0000 | 0x1_0001))
                || matches!(o.kind, Kind::CircleAxis(_, axis) if !matches!(axis, 0 | 1 | 0x1_0000 | 0x1_0001))
                || matches!(o.kind, Kind::DistanceAxis(_, _, axis) if !matches!(axis, 0 | 1 | 0x1_0000 | 0x1_0001))
            {
                return Err(format!("Invalid graph object {}", o.id));
            }
            if matches!(
                o.kind,
                Kind::GraphHorizontalUnit(_, _)
                    | Kind::GraphVerticalUnit(_, _)
                    | Kind::DistanceVerticalUnit(_, _, _)
            ) && self
                .position(o.id)
                .is_none_or(|p| !p.x.is_finite() || !p.y.is_finite())
                && !self.coordinate_geometry_undefined(o.id)
            {
                return Err(format!("Undefined graph point {}", o.id));
            }
            if matches!(
                o.kind,
                Kind::GraphAxis(_, _, _) | Kind::CircleAxis(_, _) | Kind::DistanceAxis(_, _, _)
            ) && self.line_points(o.id).is_none()
                && !self.coordinate_geometry_undefined(o.id)
            {
                return Err(format!("Undefined graph axis {}", o.id));
            }
            if matches!(o.kind, Kind::CoordinateSystem(_, _))
                && self.graph_frame(o.id).is_none()
                && !self.coordinate_geometry_undefined(o.id)
            {
                return Err(format!("Invalid coordinate system {}", o.id));
            }
            if let Kind::ReferencedFunction(sources, expression) = &o.kind
                && (sources.is_empty()
                    || !super::functions::function_sources_valid(
                        expression,
                        sources,
                        &self.objects,
                        o.page,
                    ))
            {
                return Err(format!(
                    "Invalid referenced function sources in object {}",
                    o.id
                ));
            }
            if let Kind::DerivativeFunction(sources, expression) = &o.kind
                && (sources.is_empty()
                    || sources[0] >= o.id
                    || self.function_expression(sources[0]).is_none()
                    || !super::functions::function_sources_valid(
                        expression,
                        sources,
                        &self.objects,
                        o.page,
                    ))
            {
                return Err(format!("Invalid derivative sources in object {}", o.id));
            }
            if let Kind::DataFunction {
                source,
                frame,
                smoothing,
            } = o.kind
                && (source >= o.id
                    || frame >= o.id
                    || smoothing > 20
                    || !self
                        .objects
                        .get(source.saturating_sub(1))
                        .is_some_and(|parent| {
                            !parent.deleted
                                && parent.page == o.page
                                && matches!(
                                    parent.kind,
                                    Kind::Image {
                                        placement: ImagePlacement::Independent(_),
                                        ..
                                    }
                                )
                        })
                    || self.graph_frame(frame).is_none()
                    || !self.data_function_supported(o.id))
            {
                return Err(format!("Invalid data-defined function {}", o.id));
            }
            if let Kind::FunctionPlot(definition, frame, min, max, samples, _) = o.kind
                && (self.function_expression(definition).is_none()
                    || self.graph_frame(frame).is_none()
                    || !min.is_finite()
                    || !max.is_finite()
                    || min >= max
                    || !crate::function_records::plot_sample_count_supported(samples)
                    || o.plot_presentation.is_none())
            {
                return Err(format!("Invalid function plot {}", o.id));
            }
            if let Kind::ParametricPlot(x, y, frame, min, max, samples, _) = o.kind
                && (x == y
                    || [x, y]
                        .into_iter()
                        .any(|id| self.function_expression(id).is_none())
                    || self.graph_frame(frame).is_none()
                    || !min.is_finite()
                    || !max.is_finite()
                    || min >= max
                    || !crate::function_records::plot_sample_count_supported(samples)
                    || o.plot_presentation.is_none())
            {
                return Err(format!("Invalid parametric plot {}", o.id));
            }
            if let Kind::PlottedPoint(frame, mode, stored) = o.kind {
                if (self.graph_frame(frame).is_none() && !self.coordinate_geometry_undefined(frame))
                    || stored.iter().any(|value| !value.is_finite())
                    || (self.position(o.id).is_none() && !self.coordinate_geometry_undefined(frame))
                {
                    return Err(format!("Invalid plotted point {}", o.id));
                }
                if o.id > self.source_count {
                    let group =
                        plot_points_records::encode_frame_point_group(frame as u32, mode, stored)?;
                    if plot_points_records::decode_group(&group)?.stored != stored {
                        return Err("Cannot encode this Plot Points value".into());
                    }
                }
            }
            if let Kind::PointOnCurve(path, t) = o.kind
                && (!t.is_finite()
                    || !super::curve_points::free_supported(&self.objects, path, o.page, o.id))
            {
                return Err(format!("Invalid curve point {}", o.id));
            }
            if let Kind::PathValuePoint(source, path) = o.kind
                && (!self
                    .objects
                    .get(source.saturating_sub(1))
                    .is_some_and(|parent| {
                        !parent.deleted
                            && parent.page == o.page
                            && source < o.id
                            && parent.kind.numeric_unit().is_some()
                    })
                    || !self
                        .objects
                        .get(path.saturating_sub(1))
                        .is_some_and(|host| {
                            !host.deleted
                                && host.page == o.page
                                && path < o.id
                                && (super::curve_points::supported(
                                    &self.objects,
                                    path,
                                    o.page,
                                    o.id,
                                ) || super::kind::is_value_plot_path_kind(&host.kind))
                        }))
            {
                return Err(format!("Invalid path value point {}", o.id));
            }
            if let Kind::PathLiteralPoint(path, value) = o.kind
                && (!self
                    .objects
                    .get(path.saturating_sub(1))
                    .is_some_and(|host| {
                        !host.deleted
                            && host.page == o.page
                            && path < o.id
                            && (literal_plot_path_accepts(&host.kind, value)
                                || value.is_finite()
                                    && super::curve_points::literal_supported(
                                        &self.objects,
                                        path,
                                        o.page,
                                        o.id,
                                    ))
                    })
                    || (self.position(o.id).is_none()
                        && !self.undefined_native_path_plot(path, value)))
            {
                return Err(format!("Invalid literal path point {}", o.id));
            }
            if let Kind::NumericCoordinatePoint(x, y, frame, _) = o.kind
                && (![x, y].iter().all(|&id| {
                    self.objects
                        .get(id.saturating_sub(1))
                        .is_some_and(|source| {
                            !source.deleted
                                && source.page == o.page
                                && id < o.id
                                && source.kind.numeric_unit().is_some()
                        })
                }) || self
                    .objects
                    .get(frame.saturating_sub(1))
                    .is_none_or(|source| {
                        source.deleted
                            || source.page != o.page
                            || frame >= o.id
                            || !matches!(source.kind, Kind::CoordinateSystem(_, _))
                    })
                    || (self.graph_frame(frame).is_none()
                        && !self.coordinate_geometry_undefined(frame)))
            {
                return Err(format!("Invalid numeric coordinate point {}", o.id));
            }
            if let Kind::GraphValuePoint(value, frame) = o.kind
                && (!self
                    .objects
                    .get(value.saturating_sub(1))
                    .is_some_and(|source| {
                        !source.deleted
                            && source.page == o.page
                            && value < o.id
                            && source.kind.numeric_unit().is_some()
                    })
                    || self
                        .objects
                        .get(frame.saturating_sub(1))
                        .is_none_or(|source| {
                            source.deleted
                                || source.page != o.page
                                || frame >= o.id
                                || !matches!(source.kind, Kind::CoordinateSystem(_, _))
                        })
                    || (self.position(o.id).is_none()
                        && !self.coordinate_geometry_undefined(frame)))
            {
                return Err(format!("Invalid graph value point {}", o.id));
            }
            if let Kind::SlopeMeasurement(line, frame) = o.kind
                && (!self
                    .objects
                    .get(line.saturating_sub(1))
                    .is_some_and(|o| is_straight_kind(&o.kind))
                    || self.line_points(line).is_none()
                    || (self.graph_frame(frame).is_none()
                        && !self.coordinate_geometry_undefined(frame)))
            {
                return Err(format!("Invalid slope measurement {}", o.id));
            }
            if let Kind::CoordinateMeasurement {
                kind,
                first,
                second,
                frame,
            } = o.kind
            {
                let point_ok = |id: usize| {
                    self.objects
                        .get(id.saturating_sub(1))
                        .is_some_and(|object| {
                            !object.deleted && object.page == o.page && is_point_kind(&object.kind)
                        })
                };
                if !point_ok(first)
                    || second.is_some_and(|id| !point_ok(id))
                    || (kind == CoordinateMeasureKind::CoordinateDistance) != second.is_some()
                    || !matches!(
                        self.objects
                            .get(frame.saturating_sub(1))
                            .map(|object| &object.kind),
                        Some(Kind::CoordinateSystem(_, _))
                    )
                {
                    return Err(format!("Invalid coordinate measurement {}", o.id));
                }
            }
            if let Kind::ValueEquation {
                kind,
                first,
                second,
            } = o.kind
            {
                let hosts_match = match kind {
                    ValueEquationKind::PointValue => super::measurements::point_value_refs_match(
                        &self.objects,
                        first,
                        second,
                        o.page,
                        o.id,
                    ),
                    ValueEquationKind::LineEquation => {
                        self.objects
                            .get(first.saturating_sub(1))
                            .is_some_and(|o| o.kind.is_line())
                            && matches!(
                                self.objects
                                    .get(second.saturating_sub(1))
                                    .map(|object| &object.kind),
                                Some(Kind::CoordinateSystem(_, _))
                            )
                    }
                    ValueEquationKind::CircleEquation => {
                        self.objects
                            .get(first.saturating_sub(1))
                            .is_some_and(|o| o.kind.is_circle())
                            && matches!(
                                self.objects
                                    .get(second.saturating_sub(1))
                                    .map(|object| &object.kind),
                                Some(Kind::CoordinateSystem(_, _))
                            )
                    }
                };
                let undefined_center_value = kind == ValueEquationKind::PointValue
                    && (self.undefined_center_arc(second) || self.undefined_arc_on_circle(second))
                    && self
                        .objects
                        .get(first.saturating_sub(1))
                        .is_some_and(|point| match point.kind {
                            Kind::PointOnArc(host, _) | Kind::PathLiteralPoint(host, _) => {
                                host == second
                            }
                            Kind::PathValuePoint(_, host) => host == second,
                            _ => false,
                        });
                // A valid straight path can become undefined when its defining
                // arms coincide or oppose. Native retains the measurement DAG.
                let undefined_straight_value = kind == ValueEquationKind::PointValue
                    && self
                        .objects
                        .get(second.saturating_sub(1))
                        .is_some_and(|host| {
                            is_straight_kind(&host.kind)
                                && self.point_constraint_line_points(second).is_none()
                        });
                let undefined_path_value = kind == ValueEquationKind::PointValue
                    && self
                        .objects
                        .get(first.saturating_sub(1))
                        .is_some_and(|point| match point.kind {
                            Kind::PathLiteralPoint(host, value) => {
                                host == second && self.undefined_native_path_plot(host, value)
                            }
                            Kind::PathValuePoint(source, host) => {
                                host == second
                                    && self.numeric_value(source).is_some_and(|value| {
                                        self.undefined_native_path_plot(host, value)
                                    })
                            }
                            _ => false,
                        });
                let undefined_curve_value = kind == ValueEquationKind::PointValue
                    && super::curve_points::free_supported(&self.objects, second, o.page, o.id);
                let undefined_sector_value = kind == ValueEquationKind::PointValue
                    && matches!(
                        self.objects.get(first.saturating_sub(1)).map(|point| &point.kind),
                        Some(Kind::PointOnSector(host, t)) if *host == second && t.is_finite()
                    )
                    && super::sector_boundary::supported_host(&self.objects, second, o.page, o.id);
                let undefined_circular_segment_value = kind == ValueEquationKind::PointValue
                    && matches!(
                        self.objects.get(first.saturating_sub(1)).map(|point| &point.kind),
                        Some(Kind::PointOnCircularSegment(host, t)) if *host == second && t.is_finite()
                    )
                    && super::sector_boundary::supported_circular_segment_host(
                        &self.objects,
                        second,
                        o.page,
                        o.id,
                    );
                if !hosts_match
                    || (self.value_equation_value(o.id).is_none()
                        && !undefined_center_value
                        && !undefined_straight_value
                        && !undefined_path_value
                        && !undefined_curve_value
                        && !undefined_sector_value
                        && !undefined_circular_segment_value)
                {
                    return Err(format!("Invalid Value/Equation measurement {}", o.id));
                }
            }
            if matches!(o.kind, Kind::PolygonPerimeter(_))
                && self
                    .perimeter_cm(o.id)
                    .is_none_or(|value| !value.is_finite())
                && !matches!(o.kind, Kind::PolygonPerimeter(host) if super::sector_boundary::supported_host(&self.objects, host, o.page, o.id) && self.undefined_sector(host))
                && !matches!(o.kind, Kind::PolygonPerimeter(host) if self.objects.get(host.saturating_sub(1)).is_some_and(|parent| parent.page == o.page) && self.undefined_circular_segment(host))
            {
                return Err(format!("Invalid polygon in perimeter measurement {}", o.id));
            }
            if matches!(o.kind, Kind::CircleCircumference(_))
                && self
                    .circle_circumference_cm(o.id)
                    .is_none_or(|value| !value.is_finite())
            {
                return Err(format!(
                    "Invalid circle in circumference measurement {}",
                    o.id
                ));
            }
            if matches!(o.kind, Kind::CircleRadius(_))
                && self
                    .circle_radius_cm(o.id)
                    .is_none_or(|value| !value.is_finite())
                && !matches!(o.kind, Kind::CircleRadius(host) if super::sector_boundary::supported_host(&self.objects, host, o.page, o.id) && self.undefined_sector(host))
                && !matches!(o.kind, Kind::CircleRadius(host) if self.objects.get(host.saturating_sub(1)).is_some_and(|parent| parent.page == o.page) && (self.undefined_three_point_arc(host) || self.undefined_center_arc(host) || self.undefined_arc_on_circle(host) || self.undefined_transformed_arc(host)))
            {
                return Err(format!(
                    "Invalid round object in radius measurement {}",
                    o.id
                ));
            }
            if matches!(o.kind, Kind::CircleArea(_))
                && self
                    .circle_area_cm2(o.id)
                    .is_none_or(|value| !value.is_finite())
            {
                return Err(format!("Invalid circle in area measurement {}", o.id));
            }
            if matches!(o.kind, Kind::PolygonArea(_))
                && self
                    .polygon_area_cm2(o.id)
                    .is_none_or(|value| !value.is_finite())
                && !matches!(o.kind, Kind::PolygonArea(host) if super::sector_boundary::supported_host(&self.objects, host, o.page, o.id) && self.undefined_sector(host))
                && !matches!(o.kind, Kind::PolygonArea(host) if self.objects.get(host.saturating_sub(1)).is_some_and(|parent| parent.page == o.page) && self.undefined_circular_segment(host))
            {
                return Err(format!("Invalid polygon in area measurement {}", o.id));
            }
            if matches!(o.kind, Kind::ArcAngle(_))
                && self
                    .arc_angle_degrees(o.id)
                    .is_none_or(|value| !value.is_finite())
                && !matches!(o.kind, Kind::ArcAngle(host) if self.objects.get(host.saturating_sub(1)).is_some_and(|parent| parent.page == o.page) && (self.undefined_three_point_arc(host) || self.undefined_center_arc(host) || self.undefined_arc_on_circle(host) || self.undefined_transformed_arc(host)))
            {
                return Err(format!("Invalid arc in angle measurement {}", o.id));
            }
            if matches!(o.kind, Kind::ArcLength(_))
                && self
                    .arc_length_cm(o.id)
                    .is_none_or(|value| !value.is_finite())
                && !matches!(o.kind, Kind::ArcLength(host) if super::sector_boundary::supported_host(&self.objects, host, o.page, o.id) && self.undefined_sector(host))
                && !matches!(o.kind, Kind::ArcLength(host) if self.objects.get(host.saturating_sub(1)).is_some_and(|parent| parent.page == o.page) && (self.undefined_three_point_arc(host) || self.undefined_center_arc(host) || self.undefined_arc_on_circle(host) || self.undefined_transformed_arc(host)))
            {
                return Err(format!("Invalid arc in length measurement {}", o.id));
            }
            if let Kind::CircleArcLength(circle, start, end) = o.kind
                && (!self
                    .objects
                    .get(circle.saturating_sub(1))
                    .is_some_and(|parent| {
                        !parent.deleted && parent.page == o.page && parent.kind.is_circle()
                    })
                    || [start, end].iter().any(|id| {
                        !self
                            .objects
                            .get(id.saturating_sub(1))
                            .is_some_and(|parent| {
                                !parent.deleted
                                    && parent.page == o.page
                                    && is_point_kind(&parent.kind)
                            })
                    })
                    || self
                        .arc_length_cm(o.id)
                        .is_some_and(|value| !value.is_finite()))
            {
                return Err(format!("Invalid circle arc length measurement {}", o.id));
            }
            if matches!(o.kind, Kind::AngleMeasurement(_, _, _))
                && self
                    .angle_degrees(o.id)
                    .is_none_or(|value| !value.is_finite())
            {
                return Err(format!("Invalid points in angle measurement {}", o.id));
            }
            if let Kind::PointOnPolygon(host, edge, _) = o.kind
                && (!self
                    .objects
                    .get(host.saturating_sub(1))
                    .is_some_and(|object| !object.deleted && object.page == o.page && host < o.id)
                    || !polygon_vertex_count(&self.objects, host).is_some_and(|count| edge < count))
            {
                return Err(format!("Invalid polygon boundary constraint {}", o.id));
            }
            if i >= self.source_count
                && matches!(o.kind, Kind::PointOnSegment(host, _) if self.objects.get(host.saturating_sub(1)).and_then(|o| straight_kind_mode(&o.kind)) != Some(LineMode::Segment))
            {
                return Err(format!("Invalid segment host in point {}", o.id));
            }
            if i >= self.source_count
                && matches!(o.kind, Kind::PointOnRay(host, _) if self.objects.get(host.saturating_sub(1)).and_then(|o| straight_kind_mode(&o.kind)) != Some(LineMode::Ray))
            {
                return Err(format!("Invalid ray host in point {}", o.id));
            }
            if i >= self.source_count
                && matches!(o.kind, Kind::PointOnLine(host, _) if self.objects.get(host.saturating_sub(1)).and_then(|o| straight_kind_mode(&o.kind)) != Some(LineMode::Line))
            {
                return Err(format!("Invalid line host in point {}", o.id));
            }
            if i >= self.source_count
                && matches!(o.kind, Kind::PointOnCircle(host, _, _) if self.circle_points(host).is_none())
            {
                return Err(format!("Invalid circle host in point {}", o.id));
            }
            if i >= self.source_count
                && matches!(o.kind, Kind::PointOnArc(host, _) if self.arc_geometry(host).is_none()
                    && !(self.objects.get(host.saturating_sub(1)).is_some_and(|parent| parent.page == o.page)
                        && (self.linear_three_point_arc(host).is_some() || self.undefined_three_point_arc(host) || self.undefined_center_arc(host) || self.undefined_arc_on_circle(host) || self.undefined_transformed_arc(host))))
            {
                return Err(format!("Invalid arc host in point {}", o.id));
            }
            if i >= self.source_count
                && matches!(o.kind, Kind::Segment(a, b) if [a, b].iter().any(|&id| {
                    !self.objects.get(id.saturating_sub(1)).is_some_and(|point| {
                        !point.deleted && point.page == o.page && id < o.id && is_point_kind(&point.kind)
                            && (self.position(id).is_some() || match point.kind {
                                Kind::CurveIntersection(carrier, curve, _) => super::curve_intersection::supported(&self.objects, carrier, curve, point.page, point.id),
                                Kind::CircleCircleIntersection(a, b, variant) => variant <= 1
                                    && [a, b].iter().any(|&id| self.objects.get(id.saturating_sub(1)).is_some_and(|host| is_arc_kind(&host.kind)))
                                    && [a, b].iter().all(|&id| id < point.id && self.objects.get(id.saturating_sub(1)).is_some_and(|host| !host.deleted && host.page == point.page && (host.kind.is_circle() || is_arc_kind(&host.kind)))),
                                Kind::BoundaryIntersection(straight, polygon) => super::boundary_intersection::supported(&self.objects, straight, polygon, point.page, point.id),
                                Kind::IterationPointAlias(binding) => super::iteration_endpoint::binding_source(&self.objects, binding, point.page, point.id).is_some(),
                                Kind::PointOnSector(host, t) => t.is_finite() && super::sector_boundary::supported_host(&self.objects, host, point.page, point.id),
                                Kind::PointOnCircularSegment(host, t) => (0.0..=1.0).contains(&t) && super::sector_boundary::supported_circular_segment_host(&self.objects, host, point.page, point.id),
                                Kind::PointOnCurve(path, _) => super::curve_points::free_supported(&self.objects, path, point.page, point.id),
                                Kind::PathValuePoint(source, path) => super::curve_points::supported(&self.objects, path, point.page, point.id)
                                    || self.numeric_value(source).is_some_and(|value| self.undefined_native_path_plot(path, value)),
                                Kind::PathLiteralPoint(path, value) => self.undefined_native_path_plot(path, value),
                                Kind::PointOnArc(path, _) => self.objects.get(path.saturating_sub(1)).is_some_and(|host| host.page == point.page)
                                    && (self.undefined_three_point_arc(path) || self.undefined_center_arc(path) || self.undefined_arc_on_circle(path)),
                                Kind::Transformed(ref definition)
                                    if definition.element()
                                        == super::transform_model::ElementType::Point =>
                                {
                                    super::transform_validation::definition_supported(
                                        self, definition,
                                    )
                                }
                                _ => false,
                            })
                    })
                }))
            {
                return Err(format!("Invalid point dependency in object {}", o.id));
            }
            if i >= self.source_count
                && matches!(o.kind,Kind::Line(a,b)|Kind::Ray(a,b)|Kind::Circle(a,b)|Kind::Midpoint(a,b)
                if (self.position(a).is_none()||self.position(b).is_none())
                    && !(matches!(o.kind, Kind::Midpoint(..)) && [a,b].into_iter().all(|id| self.position(id).is_some() || self.objects.get(id.saturating_sub(1)).is_some_and(|point| match point.kind {
                        Kind::PointOnSector(host, t) => t.is_finite() && super::sector_boundary::supported_host(&self.objects, host, point.page, point.id),
                        Kind::PointOnCircularSegment(host, t) => (0.0..=1.0).contains(&t) && super::sector_boundary::supported_circular_segment_host(&self.objects, host, point.page, point.id),
                        _ => false,
                    }))))
            {
                return Err(format!("Invalid point dependency in object {}", o.id));
            }
            if i >= self.source_count
                && matches!(o.kind,Kind::Parallel(_,line)|Kind::Perpendicular(_,line) if self.line_points(line).is_none())
            {
                return Err(format!("Invalid source line in object {}", o.id));
            }
            if i >= self.source_count
                && matches!(o.kind,Kind::Parallel(point,_)|Kind::Perpendicular(point,_) if self.position(point).is_none())
            {
                return Err(format!("Invalid anchor point in object {}", o.id));
            }
            if i >= self.source_count
                && matches!(o.kind,Kind::CircleBySegment(center,segment)
                    if self.position(center).is_none()
                    || !self.objects.get(segment.saturating_sub(1)).is_some_and(|object| object.kind.is_defining_distance()))
            {
                return Err(format!(
                    "Invalid center or radius segment in circle {}",
                    o.id
                ));
            }
            if i >= self.source_count
                && matches!(o.kind,Kind::Intersection(a,b) if self.line_points(a).is_none() || self.line_points(b).is_none())
            {
                return Err(format!("Invalid straight objects in intersection {}", o.id));
            }
            if i >= self.source_count
                && matches!(o.kind,Kind::Bisector(a,b,c)
                    if self.position(a).is_none() || self.position(b).is_none() || self.position(c).is_none())
            {
                return Err(format!("Invalid points in angle bisector {}", o.id));
            }
            if i >= self.source_count
                && matches!(o.kind,Kind::ThreePointArc(a,b,c) | Kind::CenterArc(a,b,c)
                    if self.position(a).is_none() || self.position(b).is_none() || self.position(c).is_none())
            {
                return Err(format!("Invalid points in three-point arc {}", o.id));
            }
            if i >= self.source_count
                && matches!(o.kind,Kind::ArcOnCircle(circle,start,end)
                    if self.objects.get(circle.saturating_sub(1)).is_none_or(|source|
                        source.deleted || source.page != o.page || circle >= o.id || !source.kind.is_circle())
                    || [start,end].into_iter().any(|id| self.objects.get(id.saturating_sub(1)).is_none_or(|point|
                        point.deleted || point.page != o.page || id >= o.id || !is_point_kind(&point.kind))))
            {
                return Err(format!("Invalid circle or endpoints in arc {}", o.id));
            }
            if i >= self.source_count
                && matches!(o.kind,Kind::LineCircleIntersection(a,b,variant)
                if variant > 1 || if self.objects.get(b.saturating_sub(1)).is_some_and(|o| is_arc_kind(&o.kind)) {
                    self.objects.get(a.saturating_sub(1)).is_none_or(|o| o.deleted || !is_straight_kind(&o.kind))
                        || self.objects[b - 1].deleted
                } else {
                    self.line_points(a).is_none() || self.circle_points(b).is_none()
                })
            {
                return Err(format!(
                    "Invalid straight and round path in intersection {}",
                    o.id
                ));
            }
            if i >= self.source_count
                && matches!(o.kind,Kind::CircleCircleIntersection(a,b,variant)
                    if variant > 1 || if [a, b].iter().any(|&id| self.objects.get(id.saturating_sub(1)).is_some_and(|o| is_arc_kind(&o.kind))) {
                        [a, b].iter().any(|&id| self.objects.get(id.saturating_sub(1)).is_none_or(|o| o.deleted || !(o.kind.is_circle() || is_arc_kind(&o.kind))))
                    } else { self.circle_points(a).is_none() || self.circle_points(b).is_none() })
            {
                return Err(format!("Invalid circles in intersection {}", o.id));
            }
            if matches!(o.kind, Kind::Unsupported(_)) && i >= self.source_count {
                return Err("Unsupported new object".into());
            }
        }
        if self.objects.len() > self.source_count && !self.safe_structure {
            return Err("This sketch has unsupported object records. Adding objects could change their references; save refused.".into());
        }
        Ok(())
    }
    pub(super) fn validate_reparsed(&self, reparsed: &Self) -> Result<(), String> {
        let survivors = self
            .objects
            .iter()
            .filter(|object| !object.deleted)
            .collect();
        self.validate_reparsed_in_order(reparsed, survivors, false)
    }
    pub(super) fn validate_reparsed_in_order(
        &self,
        reparsed: &Self,
        survivors: Vec<&Object>,
        ignore_active_page_frame: bool,
    ) -> Result<(), String> {
        if let Some(prepared) = self.materialized_measurement_names()? {
            let projected = survivors
                .iter()
                .map(|object| &prepared.objects[object.id - 1])
                .collect();
            return prepared.validate_reparsed_in_order(
                reparsed,
                projected,
                ignore_active_page_frame,
            );
        }
        let mut ids = vec![0; self.objects.len() + 1];
        for (index, object) in survivors.iter().enumerate() {
            ids[object.id] = index + 1;
        }
        let mut page_local_ids = vec![Vec::new(); self.page_count];
        for (page, local_ids) in page_local_ids.iter_mut().enumerate() {
            let Some(original_first) = self.objects.iter().find(|object| object.page == page)
            else {
                continue;
            };
            let original_base = original_first.id - 1;
            let output_base = survivors
                .iter()
                .position(|object| object.page == page)
                .unwrap_or(survivors.len());
            local_ids.resize(self.objects.len() + 1, 0);
            for object in self.objects.iter().filter(|object| object.page == page) {
                local_ids[object.id - original_base] = ids[object.id].saturating_sub(output_base);
            }
        }
        let expected_kinds = survivors
            .iter()
            .map(|object| {
                // Embedded numeric groups retain page-local wire references, while
                // Kind fields use document-wide IDs. Compare in the decoder's space.
                let local_ids = &page_local_ids[object.page];
                let kind = match &object.kind {
                    Kind::ParameterCalculation(source, group) => {
                        let sources = group
                            .sources()
                            .into_iter()
                            .map(|source| {
                                u32::try_from(local_ids[source as usize])
                                    .map_err(|_| "Invalid calculation source ID")
                            })
                            .collect::<Result<Vec<_>, _>>()?;
                        Kind::ParameterCalculation(ids[*source], group.remap_sources(&sources)?)
                    }
                    Kind::MeasuredCalculation(source, group) => Kind::MeasuredCalculation(
                        ids[*source],
                        group.remap_source(local_ids[group.source_id() as usize] as u32)?,
                    ),
                    Kind::LengthPairCalculation(first, second, group) => {
                        let sources = group.sources();
                        Kind::LengthPairCalculation(
                            ids[*first],
                            ids[*second],
                            group.remap_sources(
                                local_ids[sources[0] as usize] as u32,
                                local_ids[sources[1] as usize] as u32,
                            )?,
                        )
                    }
                    Kind::ValueTable(source, group) => {
                        Kind::ValueTable(ids[*source], group.remap_sources(local_ids)?)
                    }
                    Kind::ValueTablePair(first, second, group) => Kind::ValueTablePair(
                        ids[*first],
                        ids[*second],
                        group.remap_sources(local_ids)?,
                    ),
                    Kind::DataTable(sources, group) => Kind::DataTable(
                        sources.iter().map(|id| ids[*id]).collect(),
                        group.remap_general_sources(local_ids)?,
                    ),
                    _ => object.kind.remap_checked(&ids)?,
                };
                let presentation = |bytes: &[u8]| -> Result<Vec<u8>, String> {
                    let mut bytes = bytes.to_vec();
                    bytes[10] = (bytes[10] & !3)
                        | u8::from(!object.visible)
                        | (u8::from(object.presentation_suppressed) << 1);
                    if let Some(style) = &object.text_style_override {
                        let mut framed = b"GSP4".to_vec();
                        framed.extend_from_slice(&bytes);
                        let font = records(&framed)?
                            .into_iter()
                            .find(|r| r.kind == record_kind::GOBJ_LABEL_STYLE)
                            .ok_or("Missing numeric caption font")?;
                        bytes[font.data.start - 4..font.data.end - 4].copy_from_slice(
                            &reparsed.imported_caption_font_index(style)?.to_le_bytes(),
                        );
                    }
                    Ok(bytes)
                };
                Ok(match kind {
                    Kind::Parameter(group) => {
                        Kind::Parameter(ParameterGroup::parse(&presentation(group.as_bytes())?)?)
                    }
                    Kind::Calculation(group) => Kind::Calculation(CalculationGroup::parse(
                        &presentation(group.as_bytes())?,
                    )?),
                    Kind::ParameterCalculation(source, group) => {
                        let group = if let Some(style) = &object.text_style_override {
                            // Copied captions use the destination document's font table.
                            group.with_caption_font(reparsed.imported_caption_font_index(style)?)?
                        } else {
                            group
                        };
                        Kind::ParameterCalculation(
                            source,
                            group.with_presentation(
                                object.visible,
                                object.presentation_suppressed,
                            )?,
                        )
                    }
                    Kind::MeasuredCalculation(source, group) => Kind::MeasuredCalculation(
                        source,
                        MeasuredCalculationGroup::parse(&presentation(group.as_bytes())?)?,
                    ),
                    Kind::LengthPairCalculation(first, second, group) => {
                        Kind::LengthPairCalculation(
                            first,
                            second,
                            LengthPairCalculationGroup::parse(&presentation(group.as_bytes())?)?,
                        )
                    }
                    Kind::ValueTable(source, group) => Kind::ValueTable(
                        source,
                        TableGroup::parse(&presentation(group.as_bytes())?)?,
                    ),
                    Kind::ValueTablePair(first, second, group) => Kind::ValueTablePair(
                        first,
                        second,
                        TableGroup::parse_pair(&presentation(group.as_bytes())?)?,
                    ),
                    Kind::DataTable(sources, group) => Kind::DataTable(
                        sources,
                        TableGroup::parse_general(&presentation(group.as_bytes())?)?,
                    ),
                    other => other,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        if (reparsed.partial_view && self.safe_structure && !reparsed.image_read_only)
            || reparsed.snap_points != self.snap_points
            || reparsed.grid_dotted != self.grid_dotted
            || reparsed.grid_form != self.grid_form
            || reparsed.page_names != self.page_names
            || reparsed.angle_unit_radians != self.angle_unit_radians
            || reparsed.page_count != self.page_count
            || reparsed.marked_coordinate_system
                != self
                    .marked_coordinate_system
                    .iter()
                    .map(|id| id.and_then(|id| (ids[id] != 0).then_some(ids[id])))
                    .collect::<Vec<_>>()
            || reparsed.frame_styles
                != self
                    .frame_styles
                    .iter()
                    .filter_map(|(id, style)| {
                        let remapped = ids.get(*id).copied().unwrap_or(0);
                        (remapped != 0).then_some((remapped, *style))
                    })
                    .collect()
            || !ignore_active_page_frame
                && reparsed.active_coordinate_system()
                    != self.active_coordinate_system().map(|id| ids[id])
            || reparsed.custom_transform_definitions
                != self
                    .custom_transform_definitions
                    .iter()
                    .filter_map(|definition| {
                        let seed = ids.get(definition.seed()).copied().unwrap_or(0);
                        let output = ids.get(definition.output()).copied().unwrap_or(0);
                        (seed != 0 && output != 0).then(|| {
                            super::CustomTransformDefinition::from_remapped(
                                definition.name(),
                                seed,
                                output,
                            )
                        })
                    })
                    .collect::<Vec<_>>()
        {
            return Err("Serialized sketch does not preserve document metadata".into());
        }
        if reparsed.objects.len() != survivors.len() {
            return Err("Serialized sketch does not preserve the object count".into());
        }
        for (saved, (current, expected_kind)) in reparsed
            .objects
            .iter()
            .zip(survivors.iter().zip(&expected_kinds))
        {
            let field = if saved.id != ids[current.id] {
                Some("ID")
            } else if saved.page != current.page {
                Some("page")
            } else if saved.kind != *expected_kind {
                Some("kind")
            } else if saved.visible != current.visible {
                Some("visibility")
            } else if saved.arrow_selectable != current.arrow_selectable {
                Some("Arrow selectability")
            } else if saved.presentation_suppressed != current.presentation_suppressed {
                Some("presentation suppression")
            } else if saved.iteration_final_only != current.iteration_final_only {
                Some("iteration display mode")
            } else if saved.plot_presentation != current.plot_presentation {
                Some("plot presentation")
            } else if saved.label != current.label {
                Some("label")
            } else if saved.visual_style != current.visual_style {
                Some("visual style")
            } else if saved.angle_marker_style != current.angle_marker_style {
                Some("angle marker style")
            } else if saved.interior_order != current.interior_order {
                Some("drawing order")
            } else if saved.midpoint_host != current.midpoint_host.map(|host| ids[host]) {
                Some("midpoint host")
            } else if current.locus_interval.is_some()
                && saved.locus_interval != current.locus_interval
            {
                Some("locus interval")
            } else if current.function_anchor.is_some()
                && saved.function_anchor != current.function_anchor
            {
                Some("function anchor")
            } else if current.function_name.is_some()
                && saved.function_name != current.function_name
            {
                Some("function name")
            } else if current.measurement_anchor.is_some()
                && saved.measurement_anchor != current.measurement_anchor
            {
                Some("measurement anchor")
            } else if current.measurement_precision.is_some()
                && saved.measurement_precision != current.measurement_precision
            {
                Some("measurement precision")
            } else {
                None
            };
            if let Some(field) = field {
                return Err(format!(
                    "Serialized sketch changes object {} {field}",
                    current.id
                ));
            }
        }
        Ok(())
    }
    pub(super) fn validate_reparsed_document(&self, reparsed: &Self) -> Result<(), String> {
        if self.has_pending_multi_page_additions() {
            let mut survivors: Vec<_> = self
                .objects
                .iter()
                .filter(|object| !object.deleted)
                .collect();
            survivors.sort_by_key(|object| (object.page, object.id > self.source_count, object.id));
            self.validate_reparsed_in_order(reparsed, survivors, true)
        } else if self.page_count > 1 {
            let survivors = self
                .objects
                .iter()
                .filter(|object| !object.deleted)
                .collect();
            self.validate_reparsed_in_order(reparsed, survivors, true)
        } else {
            self.validate_reparsed(reparsed)
        }
    }
}
