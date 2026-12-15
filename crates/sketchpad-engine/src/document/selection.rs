use super::kind::{is_arc_kind, is_point_kind};
use super::{Clipboard, ClipboardObject, Document, Kind, Object};
use crate::function_records;
use crate::graph::GridForm;
use std::collections::BTreeSet;

impl Document {
    pub fn can_split_point(&self, id: usize) -> bool {
        if self.page_count != 1 || !self.safe_structure {
            return false;
        }
        self.objects
            .get(id.saturating_sub(1))
            .is_some_and(|object| {
                !object.deleted
                    && object.page == self.active_page
                    && matches!(
                        object.kind,
                        Kind::PointOnSegment(..)
                            | Kind::PointOnRay(..)
                            | Kind::PointOnLine(..)
                            | Kind::PointOnCircle(..)
                            | Kind::PointOnArc(..)
                            | Kind::PointOnSector(..)
                            | Kind::PointOnCircularSegment(..)
                            | Kind::PointOnCurve(..)
                            | Kind::PointOnPolygon(..)
                            | Kind::SegmentMidpoint(..)
                            | Kind::Midpoint(..)
                            | Kind::Intersection(..)
                            | Kind::BoundaryIntersection(..)
                            | Kind::CurveIntersection(..)
                            | Kind::LineCircleIntersection(..)
                            | Kind::CircleCircleIntersection(..)
                            | Kind::PathLiteralPoint(..)
                            | Kind::PathValuePoint(..)
                            | Kind::PlottedPoint(..)
                            | Kind::NumericCoordinatePoint(..)
                            | Kind::GraphValuePoint(..)
                            | Kind::CoordinatePoint(..)
                    )
                    && self.position(id).is_some()
            })
    }

    pub fn split_point(&mut self, id: usize) -> Result<(), String> {
        if !self.can_split_point(id) {
            return Err(
                "Select one supported constructed point in a safe single-page sketch".into(),
            );
        }
        let position = self.position(id).ok_or("Selected point is undefined")?;
        let mut candidate = self.clone();
        candidate.checkpoint();
        let mut object = candidate.objects.edit(id - 1);
        object.kind = Kind::Free(position);
        object.midpoint_host = None;
        object.constraint_offset = None;
        object.point_offset = None;
        drop(object);
        let encoded = candidate.encode()?;
        let reparsed = Self::from_bytes(&encoded, None)?;
        candidate.validate_reparsed(&reparsed)?;
        *self = candidate;
        Ok(())
    }

    pub fn can_merge_points(&self, source: usize, target: usize) -> bool {
        if source == target || self.page_count != 1 || !self.safe_structure {
            return false;
        }
        let Some(source_object) = self.objects.get(source.saturating_sub(1)) else {
            return false;
        };
        let Some(target_object) = self.objects.get(target.saturating_sub(1)) else {
            return false;
        };
        !source_object.deleted
            && !target_object.deleted
            && source_object.page == self.active_page
            && target_object.page == self.active_page
            && matches!(source_object.kind, Kind::Free(_))
            && target_object.kind.is_point()
            && self.position(target).is_some()
    }

    pub fn merge_points(&mut self, source: usize, target: usize) -> Result<(), String> {
        if !self.can_merge_points(source, target) {
            return Err(
                "Select an independent point first and a defined target point second in a safe single-page sketch"
                    .into(),
            );
        }
        let mut candidate = self.clone();
        candidate.checkpoint();
        let mut ids: Vec<_> = (0..=candidate.objects.len()).collect();
        ids[source] = target;
        for mut object in candidate.objects.iter_mut() {
            if object.deleted || object.id == source {
                continue;
            }
            object.kind = object.kind.remap_checked(&ids)?;
            object.midpoint_host = object.midpoint_host.map(|host| ids[host]);
        }
        candidate.objects.edit(source - 1).deleted = true;
        candidate.merge_aliases.insert(source, target);
        candidate.selected.clear();
        candidate.selected.insert(target);
        candidate
            .dependency_index()
            .map_err(|error| error.to_string())?;
        let encoded = candidate.encode()?;
        let reparsed = Self::from_bytes(&encoded, None)?;
        candidate.validate_reparsed(&reparsed)?;
        *self = candidate;
        Ok(())
    }

    pub fn can_merge_point_to_path(&self, point_id: usize, host_id: usize) -> bool {
        if point_id == host_id || self.page_count != 1 || !self.safe_structure {
            return false;
        }
        let Some(point_object) = self.objects.get(point_id.saturating_sub(1)) else {
            return false;
        };
        let Some(host_object) = self.objects.get(host_id.saturating_sub(1)) else {
            return false;
        };
        if point_object.deleted
            || host_object.deleted
            || point_object.page != self.active_page
            || host_object.page != self.active_page
        {
            return false;
        }
        let Kind::Free(pos) = point_object.kind else {
            return false;
        };
        self.constrained_point(host_id, pos).is_some()
    }

    /// Merge an independent Free point onto a path host, preserving label, style, and children.
    pub fn merge_point_to_path(
        &mut self,
        point_id: usize,
        host_id: usize,
    ) -> Result<usize, String> {
        if !self.can_merge_point_to_path(point_id, host_id) {
            return Err(
                "Select one independent point and one path object in a safe single-page sketch"
                    .into(),
            );
        }
        let source_obj = &self.objects[point_id - 1];
        let Kind::Free(pos) = source_obj.kind else {
            unreachable!();
        };
        let constrained = self
            .constrained_point(host_id, pos)
            .ok_or("Selected host cannot constrain a point")?;
        let preserved_label = source_obj.label.clone();
        let preserved_style = source_obj.visual_style;
        let preserved_visible = source_obj.visible;
        let preserved_tracing = source_obj.tracing;
        let mut candidate = self.clone();
        candidate.checkpoint();
        let target_id = if point_id > host_id && point_id > candidate.source_count {
            let mut target = candidate.objects.edit(point_id - 1);
            target.kind = constrained;
            target.midpoint_host = None;
            target.constraint_offset = None;
            target.point_offset = None;
            drop(target);
            candidate.selected.clear();
            candidate.selected.insert(point_id);
            point_id
        } else {
            let target_id = candidate.add(constrained);
            {
                let mut target = candidate.objects.edit(target_id - 1);
                target.label = preserved_label;
                target.visual_style = preserved_style;
                target.visible = preserved_visible;
                target.tracing = preserved_tracing;
            }
            let original_len = candidate.objects.len();
            let mut ids: Vec<_> = (0..=original_len).collect();
            ids[point_id] = target_id;
            let mut relocated = std::collections::BTreeSet::from([point_id]);
            for id in (1..original_len).filter(|&id| id != point_id && id != target_id) {
                let object = &candidate.objects[id - 1];
                let depends_on_relocated = !object.deleted
                    && (object
                        .kind
                        .dependencies()
                        .iter()
                        .any(|dep| relocated.contains(dep))
                        || object
                            .midpoint_host
                            .is_some_and(|host| relocated.contains(&host)));
                if depends_on_relocated {
                    let remapped_kind = object.kind.remap_checked(&ids)?;
                    let remapped_midpoint = object.midpoint_host.map(|host| ids[host]);
                    let label = object.label.clone();
                    let visual_style = object.visual_style;
                    let visible = object.visible;
                    let tracing = object.tracing;
                    let interior_order = object.interior_order;
                    let angle_marker_style = object.angle_marker_style;
                    let new_id = candidate.add(remapped_kind);
                    {
                        let mut moved = candidate.objects.edit(new_id - 1);
                        moved.midpoint_host = remapped_midpoint;
                        moved.label = label;
                        moved.visual_style = visual_style;
                        moved.visible = visible;
                        moved.tracing = tracing;
                        moved.interior_order = interior_order;
                        moved.angle_marker_style = angle_marker_style;
                    }
                    candidate.objects.edit(id - 1).deleted = true;
                    ids[id] = new_id;
                    ids.push(new_id);
                    relocated.insert(id);
                }
            }
            candidate.objects.edit(point_id - 1).deleted = true;
            candidate.merge_aliases.insert(point_id, target_id);
            candidate.selected.clear();
            candidate.selected.insert(target_id);
            target_id
        };
        candidate
            .dependency_index()
            .map_err(|error| error.to_string())?;
        let encoded = candidate.encode()?;
        let reparsed = Self::from_bytes(&encoded, None)?;
        candidate.validate_reparsed(&reparsed)?;
        *self = candidate;
        Ok(target_id)
    }

    /// Reorder selected filled regions to the top (front) or bottom (back) of the active page.
    pub fn reorder_selected_regions(&mut self, to_front: bool) -> Result<usize, String> {
        let mut targets: Vec<usize> = self
            .selected
            .iter()
            .copied()
            .filter(|&id| {
                id.checked_sub(1)
                    .and_then(|idx| self.objects.get(idx))
                    .is_some_and(|object| {
                        !object.deleted
                            && object.page == self.active_page
                            && object.kind.is_filled_region()
                            && object.interior_order.is_some()
                    })
            })
            .collect();
        targets.sort_unstable();
        if targets.is_empty() {
            return Err(
                "Select one or more polygon, circle, sector, or arc-segment interiors".into(),
            );
        }
        let mut extreme = self
            .objects
            .iter()
            .filter(|object| {
                !object.deleted && object.page == self.active_page && object.kind.is_filled_region()
            })
            .filter_map(|object| object.interior_order)
            .fold(if to_front { i32::MIN } else { i32::MAX }, |acc, order| {
                if to_front {
                    acc.max(order)
                } else {
                    acc.min(order)
                }
            });
        if extreme == i32::MIN || extreme == i32::MAX {
            extreme = 0;
        }
        let mut candidate = self.clone();
        candidate.checkpoint();
        for &id in &targets {
            extreme = if to_front {
                extreme
                    .checked_add(1)
                    .ok_or("Interior drawing order overflow")?
            } else {
                extreme
                    .checked_sub(1)
                    .ok_or("Interior drawing order underflow")?
            };
            candidate.objects.edit(id - 1).interior_order = Some(extreme);
        }
        candidate.dirty = true;
        candidate.verify_roundtrip()?;
        *self = candidate;
        Ok(targets.len())
    }

    // Native flag 2 suppresses auxiliary objects. Flag 4 suppresses text
    // components used inside combined captions. Both retain their live values.
    // Ordinary hide/show leaves these independent flags intact.
    // Clipboard copies convert suppressed prerequisites to ordinary hidden.
    fn is_presentation_suppressed(&self, id: usize) -> bool {
        id.checked_sub(1)
            .and_then(|index| self.objects.get(index))
            .is_some_and(|object| {
                object.presentation_suppressed
                    || (matches!(
                        object.kind,
                        Kind::PlainText { .. } | Kind::ReferencedText { .. }
                    ) && object
                        .header_offset
                        .and_then(|offset| self.original.get(offset + 2))
                        .is_some_and(|flags| flags & 4 != 0))
            })
    }

    pub fn is_displayed(&self, id: usize) -> bool {
        let Some(object) = id.checked_sub(1).and_then(|at| self.objects.get(at)) else {
            return false;
        };
        if !object.visible
            || object.deleted
            || object.page != self.active_page
            || self.is_presentation_suppressed(id)
        {
            return false;
        }
        if matches!(object.kind, Kind::Colorized(_)) && self.colorized_color(id).is_none() {
            return false;
        }
        if matches!(object.kind, Kind::DistanceVerticalUnit(_, _, false)) {
            return false;
        }
        if matches!(object.kind, Kind::GraphVerticalUnit(_, _)) {
            let form = self
                .coordinate_system_for_object(id)
                .and_then(|frame| self.frame_styles.get(&frame))
                .map_or(self.grid_form[object.page], |style| style.0);
            if form != GridForm::Rectangular {
                return false;
            }
        }
        !self.objects.coordinate_systems().any(|frame| {
            let Kind::CoordinateSystem(x_axis, y_axis) = frame.kind else {
                return false;
            };
            if frame.visible || frame.deleted || frame.page != object.page {
                return false;
            }
            if let (
                Some(Kind::CircleAxis(circle, 1 | 0x1_0001)),
                Some(Kind::CircleAxis(other, 0 | 0x1_0000)),
            ) = (
                x_axis
                    .checked_sub(1)
                    .and_then(|at| self.objects.get(at))
                    .map(|o| &o.kind),
                y_axis
                    .checked_sub(1)
                    .and_then(|at| self.objects.get(at))
                    .map(|o| &o.kind),
            ) && circle == other
            {
                return [frame.id, x_axis, y_axis].contains(&id);
            }
            if let Some(Kind::DistanceAxis(origin, _, 1 | 0x1_0001)) = x_axis
                .checked_sub(1)
                .and_then(|at| self.objects.get(at))
                .map(|o| &o.kind)
            {
                let unit = match y_axis
                    .checked_sub(1)
                    .and_then(|at| self.objects.get(at))
                    .map(|o| &o.kind)
                {
                    Some(Kind::GraphAxis(_, unit, 0 | 0x1_0000)) => Some(*unit),
                    _ => None,
                };
                return [
                    Some(frame.id),
                    Some(x_axis),
                    Some(y_axis),
                    Some(*origin),
                    unit,
                ]
                .contains(&Some(id));
            }
            let Some(Kind::GraphAxis(origin, x_unit, 1 | 0x1_0001)) = x_axis
                .checked_sub(1)
                .and_then(|at| self.objects.get(at))
                .map(|o| &o.kind)
            else {
                return false;
            };
            let Some(Kind::GraphAxis(_, y_unit, 0 | 0x1_0000)) = y_axis
                .checked_sub(1)
                .and_then(|at| self.objects.get(at))
                .map(|o| &o.kind)
            else {
                return false;
            };
            [frame.id, x_axis, y_axis, *origin, *x_unit, *y_unit].contains(&id)
        })
    }
    pub fn dependencies_of(&self, id: usize) -> Option<Vec<usize>> {
        let object = self.objects.get(id.checked_sub(1)?)?;
        let mut dependencies = object.kind.dependencies();
        if let Some(host) = object.midpoint_host {
            dependencies.push(host);
        }
        Some(dependencies)
    }

    pub fn direct_children_of(&self, id: usize, active_page_only: bool) -> Vec<usize> {
        if let Ok(program) = self.objects.dependency_program() {
            return program
                .index()
                .reverse
                .get(&id)
                .map(|dependents| {
                    dependents
                        .iter()
                        .copied()
                        .filter(|&child| {
                            self.objects.get(child.saturating_sub(1)).is_some_and(|o| {
                                !o.deleted && (!active_page_only || o.page == self.active_page)
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
        }
        self.objects
            .iter()
            .filter(|candidate| {
                !candidate.deleted
                    && (!active_page_only || candidate.page == self.active_page)
                    && self
                        .dependencies_of(candidate.id)
                        .is_some_and(|parents| parents.contains(&id))
            })
            .map(|candidate| candidate.id)
            .collect()
    }
    fn copy_has_selected_ancestor(&self, root: usize) -> Result<bool, String> {
        let mut stack = self
            .dependencies_of(root)
            .ok_or("Invalid selection")?
            .into_iter()
            .map(|parent| (root, parent))
            .collect::<Vec<_>>();
        let mut visited = BTreeSet::new();
        while let Some((child, parent)) = stack.pop() {
            if parent == 0 || parent >= child {
                return Err("Clipboard has an invalid dependency".into());
            }
            if !visited.insert(parent) {
                continue;
            }
            let object = self.objects.get(parent - 1).ok_or("Invalid selection")?;
            if object.deleted
                || object.page != self.active_page
                || matches!(object.kind, Kind::Unsupported(_))
            {
                return Err(format!("Object {parent} cannot be copied safely"));
            }
            if self.selected.contains(&parent) {
                return Ok(true);
            }
            stack.extend(
                self.dependencies_of(parent)
                    .ok_or("Invalid selection")?
                    .into_iter()
                    .map(|ancestor| (parent, ancestor)),
            );
        }
        Ok(false)
    }

    pub fn copy_selected(&self) -> Result<Clipboard, String> {
        let mut included = BTreeSet::new();
        let mut pending: Vec<usize> = self.selected.iter().copied().collect();
        if pending.is_empty() {
            return Err("Select objects to copy".into());
        }
        // Ordinary point constructions are retained when the copied selection
        // includes an ancestor; isolated selected points become free snapshots.
        let mut frozen_points = std::collections::BTreeMap::new();
        for &id in &self.selected {
            let object = self
                .objects
                .get(id.checked_sub(1).ok_or("Invalid selection")?)
                .ok_or("Invalid selection")?;
            if object.deleted || object.page != self.active_page {
                return Err(format!("Object {id} cannot be copied safely"));
            }
            if matches!(
                object.kind,
                Kind::NumericCoordinatePoint(..)
                    | Kind::GraphValuePoint(..)
                    | Kind::Midpoint(..)
                    | Kind::SegmentMidpoint(_)
            ) && !self.copy_has_selected_ancestor(id)?
            {
                frozen_points.insert(id, self.position(id).ok_or("Selected point is undefined")?);
            }
        }
        for object in self
            .objects
            .iter()
            .filter(|object| !object.deleted && object.page == self.active_page)
        {
            match object.kind {
                Kind::FunctionPlot(definition, _, _, _, _, _)
                    if self.selected.contains(&definition) =>
                {
                    pending.push(object.id)
                }
                Kind::ParametricPlot(x, y, _, _, _, _, _)
                    if self.selected.contains(&x) || self.selected.contains(&y) =>
                {
                    pending.push(object.id)
                }
                _ => {}
            }
        }
        while let Some(id) = pending.pop() {
            if !included.insert(id) {
                continue;
            }
            let object = self
                .objects
                .get(id.checked_sub(1).ok_or("Invalid selection")?)
                .ok_or("Invalid selection")?;
            if object.deleted
                || object.page != self.active_page
                || matches!(object.kind, Kind::Unsupported(_))
            {
                return Err(format!("Object {id} cannot be copied safely"));
            }
            if !frozen_points.contains_key(&id) {
                pending.extend(self.dependencies_of(id).ok_or("Invalid selection")?);
            }
            if matches!(
                object.kind,
                Kind::PointParameterIteration(..)
                    | Kind::BranchingPolygonIteration { .. }
                    | Kind::MappedPointIteration { .. }
                    | Kind::SegmentIteration(_, _, _, _)
                    | Kind::CircleIteration(..)
                    | Kind::RayIteration(_, _, _, _)
                    | Kind::PointIteration(_, _, _)
            ) {
                pending.extend(self.objects.iter().filter(|child| {
                    !child.deleted && child.page == self.active_page
                        && matches!(child.kind, Kind::IterationBinding(_, parent) | Kind::IterationValues(parent, _) if parent == id)
                }).map(|child| child.id));
            }
        }
        let mut hide_on_paste = BTreeSet::new();
        for &id in &included {
            if frozen_points.contains_key(&id) {
                continue;
            }
            let object = &self.objects[id - 1];
            let host = match object.kind {
                Kind::Midpoint(..) => object.midpoint_host,
                Kind::SegmentMidpoint(host) => Some(host),
                _ => None,
            };
            if let Some(host) = host
                && !self.selected.contains(&host)
                && included.contains(&host)
            {
                hide_on_paste.insert(host);
            }
        }
        let rename_on_paste = self.objects.iter().find_map(|object| {
            let Kind::ParametricPlot(x, y, _, _, _, _, _) = object.kind else {
                return None;
            };
            if !included.contains(&object.id)
                || self.selected.contains(&x) == self.selected.contains(&y)
            {
                return None;
            }
            Some(if self.selected.contains(&x) { x } else { y })
        });
        for object in self
            .objects
            .iter()
            .filter(|object| included.contains(&object.id))
        {
            let frame = match object.kind {
                Kind::FunctionPlot(_, frame, _, _, _, _)
                | Kind::ParametricPlot(_, _, frame, _, _, _, _) => frame,
                _ => continue,
            };
            if self.selected.contains(&frame) {
                continue;
            }
            let mut stack = vec![frame];
            while let Some(id) = stack.pop() {
                let kind = &self.objects[id - 1].kind;
                if !matches!(
                    kind,
                    Kind::GraphHorizontalUnit(_, _)
                        | Kind::GraphVerticalUnit(_, _)
                        | Kind::GraphAxis(_, _, _)
                        | Kind::CircleAxis(_, _)
                        | Kind::DistanceAxis(_, _, _)
                        | Kind::DistanceVerticalUnit(_, _, _)
                        | Kind::CoordinateSystem(_, _)
                ) || !hide_on_paste.insert(id)
                {
                    continue;
                }
                stack.extend(kind.dependencies());
            }
        }
        Ok(Clipboard {
            hide_on_paste,
            rename_on_paste,
            objects: included
                .into_iter()
                .map(|id| -> Result<_, String> {
                    let object = &self.objects[id - 1];
                    let function_anchor = match &object.kind {
                        Kind::FunctionDefinition(expression) => {
                            Some(if let Some(anchor) = object.function_anchor {
                                anchor
                            } else {
                                function_records::group_expression_anchor(
                                    &function_records::encode_definition_group(expression)?,
                                )?
                            })
                        }
                        Kind::DerivativeFunction(sources, expression) => {
                            Some(if let Some(anchor) = object.function_anchor {
                                anchor
                            } else {
                                function_records::group_expression_anchor(
                                    &function_records::encode_derivative_group(
                                        sources, expression,
                                    )?,
                                )?
                            })
                        }
                        _ => None,
                    };
                    Ok(ClipboardObject {
                        old_id: id,
                        kind: frozen_points
                            .get(&id)
                            .map_or_else(|| object.kind.clone(), |point| Kind::Free(*point)),
                        visible: object.visible && !self.is_presentation_suppressed(id),
                        arrow_selectable: object.arrow_selectable,
                        iteration_final_only: object.iteration_final_only,
                        plot_presentation: object.plot_presentation,
                        tracing: object.tracing,
                        midpoint_host: if frozen_points.contains_key(&id) {
                            None
                        } else {
                            object.midpoint_host
                        },
                        visual_style: object.visual_style,
                        angle_marker_style: object.angle_marker_style,
                        locus_interval: object.locus_interval,
                        interior_order: object.interior_order,
                        text_style: self.text_font_state(id),
                        label: object.label.clone(),
                        rich_text: self.text_rich_template(id),
                        frame_style: self.frame_styles.get(&id).copied(),
                        function_anchor,
                        function_name: matches!(object.kind, Kind::FunctionDefinition(_))
                            .then(|| object.function_name.clone().unwrap_or_else(|| "f".into())),
                        measurement_precision: object.measurement_precision,
                        measurement_anchor: object.measurement_anchor,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?,
        })
    }
    pub fn paste(&mut self, clipboard: &Clipboard) -> Result<Vec<usize>, String> {
        if clipboard.is_empty() {
            return Err("Clipboard is empty".into());
        }
        if self.page_count == 1 && !self.safe_structure {
            return Err("Pasting objects in this document cannot be saved safely".into());
        }
        let mut candidate = self.clone();
        if candidate.needs_legacy_upgrade()? {
            candidate.checkpoint_structure();
            candidate.upgrade_legacy_document()?;
        } else {
            candidate.checkpoint();
        }
        candidate.selected.clear();
        let max_source = clipboard.objects.last().ok_or("Clipboard is empty")?.old_id;
        let mut ids = vec![0; max_source + 1];
        let mut created = Vec::with_capacity(clipboard.len());
        for ClipboardObject {
            old_id,
            kind,
            visible,
            arrow_selectable,
            iteration_final_only,
            plot_presentation,
            tracing,
            midpoint_host,
            locus_interval,
            visual_style,
            angle_marker_style,
            interior_order,
            text_style,
            label,
            rich_text,
            frame_style,
            function_anchor,
            function_name,
            measurement_precision,
            measurement_anchor,
        } in &clipboard.objects
        {
            if kind
                .dependencies()
                .into_iter()
                .chain(*midpoint_host)
                .any(|id| id >= ids.len() || ids[id] == 0)
            {
                return Err("Clipboard has an unresolved dependency".into());
            }
            let mut remapped = kind.remap_checked(&ids)?;
            if let Kind::Free(ref mut point) = remapped {
                point.x += 20.;
                point.y += 20.;
            }
            if let Kind::PlainText { ref mut rect, .. } = remapped {
                rect.left = rect.left.checked_add(20).ok_or("Pasted text is off page")?;
                rect.top = rect.top.checked_add(20).ok_or("Pasted text is off page")?;
                rect.right = rect
                    .right
                    .checked_add(20)
                    .ok_or("Pasted text is off page")?;
                rect.bottom = rect
                    .bottom
                    .checked_add(20)
                    .ok_or("Pasted text is off page")?;
            }
            let shifted_anchor = |(x, y): (i16, i16)| -> Result<(i16, i16), String> {
                Ok((
                    x.checked_add(20).ok_or("Pasted number is off page")?,
                    y.checked_add(20).ok_or("Pasted number is off page")?,
                ))
            };
            match &mut remapped {
                Kind::Parameter(group) => group.set_anchor(shifted_anchor(group.anchor())?)?,
                Kind::Calculation(group) => group.set_anchor(shifted_anchor(group.anchor())?)?,
                Kind::MeasuredCalculation(_, group) => {
                    group.set_anchor(shifted_anchor(group.anchor())?)?
                }
                Kind::LengthPairCalculation(_, _, group) => {
                    group.set_anchor(shifted_anchor(group.anchor())?)?
                }
                Kind::ParameterCalculation(_, group) => {
                    group.set_anchor(shifted_anchor(group.anchor())?)?
                }
                Kind::ValueTable(_, group)
                | Kind::ValueTablePair(_, _, group)
                | Kind::DataTable(_, group) => {
                    group.set_anchor(shifted_anchor(group.anchor())?);
                }
                _ => {}
            }
            let function_anchor = (*function_anchor).map(shifted_anchor).transpose()?;
            let mut function_name = function_name.clone();
            if clipboard.rename_on_paste == Some(*old_id) {
                let used = candidate
                    .objects
                    .iter()
                    .filter(|object| matches!(object.kind, Kind::FunctionDefinition(_)))
                    .map(|object| object.function_name.as_deref().unwrap_or("f"))
                    .collect::<BTreeSet<_>>();
                let next = (b'g'..=b'z')
                    .map(|letter| (letter as char).to_string())
                    .find(|name| !used.contains(name.as_str()))
                    .ok_or("No available function name")?;
                function_name = Some(next);
            }
            let id = candidate.objects.len() + 1;
            let interior_order = interior_order.or_else(|| {
                remapped.is_polygon().then_some({
                    if matches!(remapped, Kind::Polygon(_)) {
                        0
                    } else {
                        1
                    }
                })
            });
            candidate.objects.push(Object {
                node: sketchpad_ir::ObjectNode::new(id, candidate.active_page, remapped),
                visible: *visible && !clipboard.hide_on_paste.contains(old_id),
                arrow_selectable: *arrow_selectable,
                presentation_suppressed: false,
                iteration_final_only: *iteration_final_only,
                plot_presentation: *plot_presentation,
                tracing: *tracing,
                deleted: false,
                midpoint_host: midpoint_host.map(|host| ids[host]),
                locus_interval: *locus_interval,
                point_offset: None,
                constraint_offset: None,
                header_offset: None,
                label: label.clone(),
                visual_style: *visual_style,
                angle_marker_style: *angle_marker_style,
                interior_order,
                text_style_override: text_style.clone(),
                rich_text_override: rich_text.clone(),
                function_anchor,
                function_name,
                measurement_precision: *measurement_precision,
                measurement_anchor: measurement_anchor
                    .map(|(x, y)| {
                        Ok::<_, String>((
                            x.checked_add(20).ok_or("Measurement x is out of range")?,
                            y.checked_add(20).ok_or("Measurement y is out of range")?,
                        ))
                    })
                    .transpose()?,
            });
            if let Some(style) = frame_style {
                candidate.frame_styles.insert(id, *style);
            }
            ids[*old_id] = id;
            created.push(id);
        }
        if let Some((form, dotted)) = candidate
            .active_coordinate_system()
            .and_then(|frame| candidate.frame_styles.get(&frame).copied())
        {
            candidate.grid_form[candidate.active_page] = form;
            candidate.grid_dotted[candidate.active_page] = dotted;
        }
        candidate.selected.extend(created.iter().copied());
        let encoded = candidate.encode()?;
        let reparsed = Self::from_bytes(&encoded, None)?;
        if candidate.has_pending_multi_page_additions() {
            let mut survivors: Vec<_> = candidate
                .objects
                .iter()
                .filter(|object| !object.deleted)
                .collect();
            survivors
                .sort_by_key(|object| (object.page, object.id > candidate.source_count, object.id));
            candidate.validate_reparsed_in_order(&reparsed, survivors, true)?;
        } else {
            candidate.validate_reparsed(&reparsed)?;
        }
        *self = candidate;
        Ok(created)
    }
    pub fn clear_selected(&mut self) -> Result<Vec<usize>, String> {
        let mut removed: BTreeSet<usize> = self
            .objects
            .iter()
            .filter(|o| !o.deleted && self.selected.contains(&o.id))
            .map(|o| o.id)
            .collect();
        if removed.is_empty() {
            return Ok(vec![]);
        }
        if self.page_count == 1 && !self.safe_structure {
            return Err("Deleting objects in this document cannot be saved safely".into());
        }
        if removed
            .iter()
            .any(|id| matches!(self.objects[id - 1].kind, Kind::Image { .. }))
        {
            return Err("Removing a picture resource is not yet supported".into());
        }
        loop {
            let before = removed.len();
            for object in self.objects.iter().filter(|o| !o.deleted) {
                if self
                    .dependencies_of(object.id)
                    .unwrap_or_default()
                    .iter()
                    .any(|id| removed.contains(id))
                {
                    removed.insert(object.id);
                }
            }
            if removed.len() == before {
                break;
            }
        }
        let mut candidate = self.clone();
        candidate.checkpoint();
        for mut object in candidate.objects.iter_mut() {
            if removed.contains(&object.id) {
                object.deleted = true;
            }
        }
        if !candidate.objects.iter().any(|object| {
            object.page == candidate.active_page
                && !object.deleted
                && matches!(object.kind, Kind::CoordinateSystem(_, _))
        }) {
            candidate.grid_dotted[candidate.active_page] = false;
            candidate.snap_points[candidate.active_page] = false;
            candidate.grid_form[candidate.active_page] = GridForm::Square;
        }
        candidate.selected.clear();
        let encoded = candidate.encode()?;
        let reparsed = Self::from_bytes(&encoded, None)?;
        if candidate.page_count > 1 {
            let mut survivors: Vec<_> = candidate
                .objects
                .iter()
                .filter(|object| !object.deleted)
                .collect();
            survivors
                .sort_by_key(|object| (object.page, object.id > candidate.source_count, object.id));
            candidate.validate_reparsed_in_order(&reparsed, survivors, true)?;
        } else {
            candidate.validate_reparsed(&reparsed)?;
        }
        *self = candidate;
        Ok(removed.into_iter().collect())
    }
    pub fn set_selected_visibility(&mut self, visible: bool) {
        let ids: Vec<_> = self
            .objects
            .iter()
            .filter(|object| {
                !object.deleted
                    && self.selected.contains(&object.id)
                    && object.visible != visible
                    && !self.is_presentation_suppressed(object.id)
            })
            .map(|object| object.id)
            .collect();
        if ids.is_empty() {
            return;
        }
        self.checkpoint();
        for id in ids {
            self.objects.edit(id - 1).visible = visible;
        }
        if !visible {
            self.selected.clear();
        }
    }
    pub fn set_object_visibility(&mut self, id: usize, visible: bool) -> Result<bool, String> {
        let object = self
            .objects
            .get(id.checked_sub(1).ok_or("Invalid object")?)
            .ok_or("Invalid object")?;
        if object.deleted || object.page != self.active_page {
            return Err("Object is not on the active page".into());
        }
        if self.is_presentation_suppressed(id) {
            return Err("This object's presentation is suppressed".into());
        }
        if object.visible == visible {
            return Ok(false);
        }
        self.checkpoint();
        self.objects.edit(id - 1).visible = visible;
        Ok(true)
    }
    pub fn set_object_arrow_selectable(
        &mut self,
        id: usize,
        arrow_selectable: bool,
    ) -> Result<bool, String> {
        if self.partial_view && self.page_count == 1 {
            return Err("Cannot edit selection behavior in this sketch safely".into());
        }
        let object = self
            .objects
            .get(id.checked_sub(1).ok_or("Invalid object")?)
            .ok_or("Invalid object")?;
        if object.deleted || object.page != self.active_page {
            return Err("Object is not on the active page".into());
        }
        if object.arrow_selectable == arrow_selectable {
            return Ok(false);
        }
        let mut candidate = self.clone();
        candidate.checkpoint();
        candidate.objects.edit(id - 1).arrow_selectable = arrow_selectable;
        let encoded = candidate.encode()?;
        let reparsed = Self::from_bytes(&encoded, None)?;
        candidate.validate_reparsed_document(&reparsed)?;
        *self = candidate;
        Ok(true)
    }
    pub fn set_selected_tracing(&mut self, tracing: bool) -> Result<usize, String> {
        if self.partial_view && self.page_count == 1 {
            return Err("Cannot edit tracing in this sketch safely".into());
        }
        let ids: Vec<usize> = self
            .selected
            .iter()
            .copied()
            .filter(|&id| {
                self.objects.get(id - 1).is_some_and(|o| {
                    !o.deleted
                        && o.page == self.active_page
                        && (is_point_kind(&o.kind)
                            || self.line_points(id).is_some()
                            || o.kind.is_circle()
                            || is_arc_kind(&o.kind)
                            || o.kind.is_polygon()
                            || matches!(o.kind, Kind::SampledMapped(_)))
                        && o.tracing != tracing
                })
            })
            .collect();
        if !ids.is_empty() {
            self.checkpoint();
            for id in &ids {
                self.objects.edit(*id - 1).tracing = tracing;
            }
        }
        Ok(ids.len())
    }
    pub fn show_all_hidden(&mut self) {
        let ids: Vec<_> = self
            .objects
            .iter()
            .filter(|object| {
                !object.deleted
                    && object.page == self.active_page
                    && !object.visible
                    && !self.is_presentation_suppressed(object.id)
            })
            .map(|object| object.id)
            .collect();
        if ids.is_empty() {
            return;
        }
        self.checkpoint();
        for id in ids {
            self.objects.edit(id - 1).visible = true;
        }
    }
}
