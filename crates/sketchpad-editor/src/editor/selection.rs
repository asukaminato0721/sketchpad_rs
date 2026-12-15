use super::{Editor, Tool};
use crate::render::Viewport;
use sketchpad_engine::document::Kind;

impl Editor {
    fn point_at(&mut self, v: &Viewport, p: egui::Pos2) -> usize {
        if let Some(id) = self.hit_point(v, p) {
            return id;
        }
        if let Some(host) = self.hit(v, p)
            && let Some(kind) = self.doc.constrained_point(host, v.world(p))
        {
            return self.doc.add(kind);
        }
        self.doc.add(Kind::Free(self.doc.snap_point(v.world(p))))
    }
    pub(super) fn begin_inline_text_edit(&mut self, id: usize) {
        if let Some(Kind::PlainText { text, .. }) = self
            .doc
            .objects()
            .get(id.saturating_sub(1))
            .filter(|o| !o.deleted && o.page == self.doc.active_page)
            .map(|o| &o.kind)
        {
            self.edit_buffer = text.clone();
            self.inspected = Some(id);
            self.inline_text_edit = Some(id);
            self.inline_text_focus_pending = true;
            if self.preferences.show_text_palette_for_new_captions {
                self.show_text_palette = true;
            }
        }
    }

    pub(super) fn commit_inline_text_edit(&mut self) {
        let Some(id) = self.inline_text_edit.take() else {
            return;
        };
        self.inline_text_focus_pending = false;
        let unchanged = matches!(
            self.doc.objects().get(id.saturating_sub(1)).map(|o| &o.kind),
            Some(Kind::PlainText { text, .. }) if text == &self.edit_buffer
        );
        if !unchanged
            && !self.edit_buffer.is_empty()
            && let Err(error) = self.doc.edit_text(id, &self.edit_buffer)
        {
            self.status = error;
        }
    }

    pub(super) fn select_only(&mut self, id: usize) {
        self.doc.selected.clear();
        self.doc.selected.insert(id);
        self.selection_order.clear();
        self.selection_order.push(id);
    }
    pub(super) fn select_related(&mut self, children: bool) {
        let current = self.doc.selected.clone();
        let related: Vec<_> = if children {
            self.doc
                .objects()
                .iter()
                .filter(|object| {
                    object.page == self.doc.active_page && object.visible && !object.deleted
                })
                .filter(|object| {
                    self.doc
                        .dependencies_of(object.id)
                        .unwrap_or_default()
                        .iter()
                        .any(|id| current.contains(id))
                })
                .map(|object| object.id)
                .collect()
        } else {
            self.doc
                .objects()
                .iter()
                .filter(|object| current.contains(&object.id))
                .flat_map(|object| self.doc.dependencies_of(object.id).unwrap_or_default())
                .filter(|id| {
                    self.doc
                        .objects()
                        .get(id.saturating_sub(1))
                        .is_some_and(|object| {
                            object.page == self.doc.active_page && object.visible && !object.deleted
                        })
                })
                .collect()
        };
        self.doc.selected = related.iter().copied().collect();
        self.selection_order = related;
    }
    pub(super) fn clear_selected(&mut self) {
        match self.doc.clear_selected() {
            Ok(removed) if removed.is_empty() => self.status = "Select objects to clear".into(),
            Ok(removed) => {
                self.stop_all_sounds();
                self.selection_order.clear();
                self.status = format!("Cleared {} object(s), including dependents", removed.len());
            }
            Err(error) => self.status = error,
        }
    }
    pub(super) fn copy_selected(&mut self) -> bool {
        match self.doc.copy_selected() {
            Ok(clipboard) => {
                self.status = format!("Copied {} object(s)", clipboard.len());
                self.clipboard = Some(clipboard);
                true
            }
            Err(error) => {
                self.status = error;
                false
            }
        }
    }
    pub(super) fn cut_selected(&mut self) {
        let clipboard = match self.doc.copy_selected() {
            Ok(clipboard) => clipboard,
            Err(error) => {
                self.status = error;
                return;
            }
        };
        match self.doc.clear_selected() {
            Ok(removed) => {
                self.stop_all_sounds();
                self.clipboard = Some(clipboard);
                self.selection_order.clear();
                self.status = format!("Cut {} object(s)", removed.len());
            }
            Err(error) => self.status = error,
        }
    }
    pub(super) fn paste(&mut self) {
        let Some(clipboard) = &self.clipboard else {
            self.status = "Clipboard is empty".into();
            return;
        };
        match self.doc.paste(clipboard) {
            Ok(ids) => {
                self.selection_order = ids;
                self.status = format!("Pasted {} object(s)", self.selection_order.len());
            }
            Err(error) => self.status = error,
        }
    }
    pub(super) fn finish_polygon_tool(&mut self) {
        let Tool::Polygon(mode) = self.tool else {
            return;
        };
        let vertices = std::mem::take(&mut self.polygon_vertices);
        if vertices.len() < 3 {
            self.status = "Click at least three vertices to finish the polygon".into();
            return;
        }
        let result = self.doc.transaction(|doc| {
            let mut created = Vec::new();
            if matches!(
                mode,
                super::PolygonToolMode::InteriorOnly | super::PolygonToolMode::InteriorAndEdges
            ) {
                created.push(doc.add(Kind::Polygon(vertices.clone())));
            }
            if matches!(
                mode,
                super::PolygonToolMode::InteriorAndEdges | super::PolygonToolMode::EdgesOnly
            ) {
                for i in 0..vertices.len() {
                    let a = vertices[i];
                    let b = vertices[(i + 1) % vertices.len()];
                    if a != b {
                        created.push(doc.add(Kind::Segment(a, b)));
                    }
                }
            }
            Ok(created)
        });
        match result {
            Ok(created) => {
                self.doc.selected = created.iter().copied().collect();
                self.selection_order = created;
            }
            Err(error) => self.status = error,
        }
    }

    pub(super) fn select_all_matching_tool(&mut self) {
        let matches_tool = |kind: &Kind| -> bool {
            match self.tool {
                Tool::Point => kind.is_point(),
                Tool::Segment => matches!(kind, Kind::Segment(_, _)),
                Tool::Ray => matches!(kind, Kind::Ray(_, _) | Kind::Bisector(_, _, _)),
                Tool::Line => matches!(
                    kind,
                    Kind::Line(_, _) | Kind::Parallel(_, _) | Kind::Perpendicular(_, _)
                ),
                Tool::Circle => kind.is_circle(),
                Tool::Polygon(_) => kind.is_polygon(),
                Tool::Text => matches!(kind, Kind::PlainText { .. } | Kind::ReferencedText { .. }),
                Tool::Marker => matches!(
                    kind,
                    Kind::SegmentMarker { .. } | Kind::SegmentArrow { .. } | Kind::AngleMarker(..)
                ),
                _ => true,
            }
        };
        let ids: Vec<usize> = self
            .doc
            .objects()
            .iter()
            .filter(|object| {
                self.doc.is_displayed(object.id)
                    && object.arrow_selectable
                    && matches_tool(&object.kind)
            })
            .map(|object| object.id)
            .collect();
        self.doc.selected = ids.iter().copied().collect();
        self.selection_order = ids;
    }

    pub(super) fn click(&mut self, v: &Viewport, p: egui::Pos2, multi: bool) {
        if self.doc.partial_view
            && !matches!(
                self.tool,
                Tool::Select
                    | Tool::RotateArrow
                    | Tool::DilateArrow
                    | Tool::InkPen
                    | Tool::InkEraser
                    | Tool::Info
                    | Tool::Custom(_)
            )
            && !(self.doc.page_count > 1
                && matches!(
                    self.tool,
                    Tool::Point
                        | Tool::Segment
                        | Tool::Ray
                        | Tool::Line
                        | Tool::Circle
                        | Tool::Polygon(_)
                        | Tool::Text
                ))
        {
            self.status =
                "This page contains unsupported records; construction cannot be saved safely"
                    .into();
            return;
        }
        match self.tool {
            Tool::Custom(source) => self.custom_tool_click(source, v, p),
            Tool::Info => {
                let hit = self.hit(v, p);
                if let Some(id) = hit {
                    self.select_only(id);
                    self.show_inspector = true;
                    let parents = self.doc.dependencies_of(id).unwrap_or_default();
                    let children = self.doc.direct_children_of(id, true);
                    self.status = format!(
                        "Object {id}: {} parent(s), {} child(ren)",
                        parents.len(),
                        children.len()
                    );
                } else {
                    self.doc.selected.clear();
                    self.selection_order.clear();
                    self.status = "Click an object to inspect its definition".into();
                }
            }
            Tool::Select | Tool::RotateArrow | Tool::DilateArrow => {
                if !multi && let Some(id) = self.referenced_action_hit(v, p) {
                    if let Err(error) = self.activate_referenced_action(id, v) {
                        self.status = error;
                    }
                    self.selection_order.clear();
                    return;
                }
                let hit = self.hit(v, p);
                if !multi
                    && let Some(id) = hit
                    && matches!(self.doc.objects()[id - 1].kind, Kind::HideShowButton { .. })
                {
                    match self.doc.activate_hide_show_button(id) {
                        Ok(()) => self.status = format!("Activated button {id}"),
                        Err(error) => self.status = error,
                    }
                    self.selection_order.clear();
                    return;
                }
                if !multi
                    && let Some(id) = hit
                    && let Kind::AnimationButton {
                        targets, settings, ..
                    } = &self.doc.objects()[id - 1].kind
                {
                    let targets = targets.clone();
                    let settings = settings.clone();
                    self.animate_button_targets(id, &targets, &settings);
                    self.selection_order.clear();
                    return;
                }
                if !multi
                    && let Some(id) = hit
                    && matches!(self.doc.objects()[id - 1].kind, Kind::SoundButton { .. })
                {
                    if let Err(error) = self.activate_sound_button(id) {
                        self.status = error;
                    }
                    self.selection_order.clear();
                    return;
                }
                if !multi
                    && let Some(id) = hit
                    && matches!(self.doc.objects()[id - 1].kind, Kind::MovementButton { .. })
                {
                    self.activate_movement_button(id);
                    self.selection_order.clear();
                    return;
                }
                if !multi
                    && let Some(id) = hit
                    && let Kind::ScrollButton {
                        target, placement, ..
                    } = self.doc.objects()[id - 1].kind
                {
                    if let Err(error) = self.scroll_to_button_target(target, placement, v) {
                        self.status = error;
                    }
                    self.selection_order.clear();
                    return;
                }
                if !multi
                    && let Some(id) = hit
                    && matches!(
                        self.doc.objects()[id - 1].kind,
                        Kind::PresentationButton { .. }
                    )
                {
                    if let Err(error) = self.activate_presentation_button(id, v, 0) {
                        self.status = error;
                    }
                    self.selection_order.clear();
                    return;
                }
                if !multi
                    && let Some(id) = hit
                    && let Kind::LinkUrlButton { url, .. } = &self.doc.objects()[id - 1].kind
                {
                    let url = url.clone();
                    if let Err(error) = self.activate_link_url(&url) {
                        self.status = error;
                    }
                    self.selection_order.clear();
                    return;
                }
                if !multi
                    && let Some(id) = hit
                    && let Kind::LinkPageButton {
                        target_page,
                        target_button_ordinal,
                        ..
                    } = self.doc.objects()[id - 1].kind
                {
                    if let Err(error) =
                        self.activate_link_page(target_page, target_button_ordinal, v, 0)
                    {
                        self.status = error;
                    }
                    return;
                }
                let hit = hit.filter(|id| self.doc.objects()[*id - 1].arrow_selectable);
                if !multi && (hit.is_some() || !self.preferences.double_click_deselection) {
                    self.doc.selected.clear();
                    self.selection_order.clear();
                }
                if let Some(id) = hit {
                    if multi && !self.doc.selected.insert(id) {
                        self.doc.selected.remove(&id);
                        self.selection_order.retain(|selected| *selected != id);
                    } else {
                        self.doc.selected.insert(id);
                        self.selection_order.push(id);
                    }
                }
            }
            Tool::Point => {
                let id = self.point_at(v, p);
                self.select_only(id);
            }
            Tool::Text => {
                self.commit_inline_text_edit();
                match self.doc.add_text(&self.text_draft, v.world(p)) {
                    Ok(id) => {
                        self.select_only(id);
                        self.begin_inline_text_edit(id);
                    }
                    Err(error) => self.status = error,
                }
            }
            Tool::Segment | Tool::Ray | Tool::Line | Tool::Circle => {
                let id = self.point_at(v, p);
                if let Some(a) = self.pending.take() {
                    if a != id {
                        let k = match self.tool {
                            Tool::Segment => Kind::Segment(a, id),
                            Tool::Ray => Kind::Ray(a, id),
                            Tool::Line => Kind::Line(a, id),
                            _ => Kind::Circle(a, id),
                        };
                        let made = self.doc.add(k);
                        self.select_only(made);
                    }
                } else {
                    self.pending = Some(id);
                }
            }
            Tool::Polygon(_) => {
                if self.polygon_vertices.len() >= 3
                    && let Some(first) = self.polygon_vertices.first().copied()
                    && self.hit_point(v, p) == Some(first)
                {
                    self.finish_polygon_tool();
                    return;
                }
                let id = self.point_at(v, p);
                if self.polygon_vertices.last().copied() != Some(id) {
                    self.polygon_vertices.push(id);
                }
                self.select_only(id);
            }
            Tool::InkPen => {
                let world = v.world(p);
                self.ink.begin_stroke(self.doc.active_page, world);
                self.ink.finish_stroke();
            }
            Tool::InkEraser => {
                let world = v.world(p);
                let tol = 12.0 / f64::from(v.scale.max(0.05));
                self.ink.begin_erase();
                let removed = self.ink.erase_at(self.doc.active_page, world, tol);
                self.ink.finish_erase();
                if removed > 0 {
                    self.status = format!("Erased {removed} ink stroke(s)");
                }
            }
            Tool::Marker => {
                if let Some(hit) = self.hit(v, p) {
                    match self.doc.objects()[hit - 1].kind {
                        Kind::SegmentMarker { .. } | Kind::SegmentArrow { .. } => {
                            self.marker_angle_points.clear();
                            match self.doc.cycle_segment_marker(hit) {
                                Ok(style) => {
                                    self.select_only(hit);
                                    self.status = format!("Updated marker {hit} to {style:?}");
                                }
                                Err(error) => self.status = error,
                            }
                            return;
                        }
                        Kind::AngleMarker(..) => {
                            self.marker_angle_points.clear();
                            match self.doc.cycle_angle_marker(hit) {
                                Ok(count) => {
                                    self.select_only(hit);
                                    self.status = format!("Angle marker {hit}: {count} arc(s)");
                                }
                                Err(error) => self.status = error,
                            }
                            return;
                        }
                        _ => {}
                    }
                }
                if let Some(point_id) = self.hit_point(v, p) {
                    if !self.marker_angle_points.contains(&point_id) {
                        self.marker_angle_points.push(point_id);
                    }
                    if self.marker_angle_points.len() == 3 {
                        let [a, b, c] = [
                            self.marker_angle_points[0],
                            self.marker_angle_points[1],
                            self.marker_angle_points[2],
                        ];
                        self.marker_angle_points.clear();
                        match self.doc.add_angle_marker(a, b, c, 1) {
                            Ok(id) => {
                                self.select_only(id);
                                self.status = format!("Added angle marker {id}");
                            }
                            Err(error) => self.status = error,
                        }
                    } else {
                        self.status = format!(
                            "Angle marker: click {} more point(s)",
                            3 - self.marker_angle_points.len()
                        );
                    }
                    return;
                }
                self.marker_angle_points.clear();
                if let Some(host) = self.hit(v, p)
                    && let Some((start, end, sketchpad_engine::document::LineMode::Segment)) =
                        self.doc.line_points(host)
                {
                    let world = v.world(p);
                    let dx = end.x - start.x;
                    let dy = end.y - start.y;
                    let len_sq = dx * dx + dy * dy;
                    let parameter = if len_sq > 1e-12 {
                        (((world.x - start.x) * dx + (world.y - start.y) * dy) / len_sq)
                            .clamp(0.05, 0.95)
                    } else {
                        0.5
                    };
                    match self.doc.add_segment_marker(
                        host,
                        parameter,
                        sketchpad_engine::document::SegmentMarkerStyle::Ticks(1),
                    ) {
                        Ok(id) => {
                            self.select_only(id);
                            self.status = format!("Added tick mark {id}");
                        }
                        Err(error) => self.status = error,
                    }
                } else {
                    self.status =
                        "Click a segment to place a tick mark, or click 3 points for an angle marker"
                            .into();
                }
            }
        }
    }
}
