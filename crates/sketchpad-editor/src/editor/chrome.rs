use super::{
    Editor, PolygonToolMode, Tool,
    i18n::{Language, tr},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolFlyout {
    Arrow,
    Straightedge,
    Polygon,
    Marker,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ToolboxState {
    arrow: Tool,
    straightedge: Tool,
    polygon: Tool,
    marker: Tool,
    pub(super) open_flyout: Option<ToolFlyout>,
    flyout_anchor: egui::Pos2,
}

impl Default for ToolboxState {
    fn default() -> Self {
        Self {
            arrow: Tool::Select,
            straightedge: Tool::Segment,
            polygon: Tool::Polygon(PolygonToolMode::InteriorOnly),
            marker: Tool::Marker,
            open_flyout: None,
            flyout_anchor: egui::Pos2::ZERO,
        }
    }
}

impl ToolboxState {
    fn remember(&mut self, tool: Tool) {
        match tool {
            Tool::Select | Tool::RotateArrow | Tool::DilateArrow => self.arrow = tool,
            Tool::Segment | Tool::Ray | Tool::Line => self.straightedge = tool,
            Tool::Polygon(_) => self.polygon = tool,
            Tool::Marker | Tool::InkPen | Tool::InkEraser => self.marker = tool,
            _ => {}
        }
    }

    fn flyout_variants(flyout: ToolFlyout) -> &'static [(Tool, &'static str)] {
        match flyout {
            ToolFlyout::Arrow => &[
                (Tool::Select, "Selection Arrow"),
                (Tool::RotateArrow, "Rotate Arrow"),
                (Tool::DilateArrow, "Dilate Arrow"),
            ],
            ToolFlyout::Straightedge => &[
                (Tool::Segment, "Segment"),
                (Tool::Ray, "Ray"),
                (Tool::Line, "Line"),
            ],
            ToolFlyout::Polygon => &[
                (Tool::Polygon(PolygonToolMode::InteriorOnly), "Polygon"),
                (
                    Tool::Polygon(PolygonToolMode::InteriorAndEdges),
                    "Polygon with Edges",
                ),
                (Tool::Polygon(PolygonToolMode::EdgesOnly), "Polygon Edges"),
            ],
            ToolFlyout::Marker => &[
                (Tool::Marker, "Marker"),
                (Tool::InkPen, "Freehand Pen"),
                (Tool::InkEraser, "Eraser"),
            ],
        }
    }
}

pub(super) fn apply_style(ctx: &egui::Context) {
    let mut style = egui::Style {
        visuals: egui::Visuals::light(),
        ..Default::default()
    };
    style.visuals.panel_fill = egui::Color32::from_gray(240);
    style.visuals.window_fill = egui::Color32::from_gray(244);
    style.visuals.selection.bg_fill = egui::Color32::from_rgb(205, 224, 246);
    style.visuals.selection.stroke = egui::Stroke::new(1., egui::Color32::from_rgb(35, 65, 100));
    style.spacing.item_spacing = egui::vec2(6., 4.);
    style.spacing.button_padding = egui::vec2(6., 3.);
    ctx.set_theme(egui::Theme::Light);
    ctx.set_style_of(egui::Theme::Light, style);
}

fn draw_bevel_tile(painter: &egui::Painter, rect: egui::Rect, selected: bool, hovered: bool) {
    let fill = if selected {
        egui::Color32::from_rgb(228, 234, 242)
    } else if hovered {
        egui::Color32::from_gray(248)
    } else {
        egui::Color32::from_gray(240)
    };
    painter.rect_filled(rect, 0., fill);
    let (hi, lo) = if selected {
        (egui::Color32::from_gray(135), egui::Color32::from_gray(252))
    } else {
        (egui::Color32::from_gray(252), egui::Color32::from_gray(150))
    };
    let top_stroke = egui::Stroke::new(1., hi);
    let bot_stroke = egui::Stroke::new(1., lo);
    painter.line_segment([rect.left_top(), rect.right_top()], top_stroke);
    painter.line_segment([rect.left_top(), rect.left_bottom()], top_stroke);
    painter.line_segment([rect.left_bottom(), rect.right_bottom()], bot_stroke);
    painter.line_segment([rect.right_top(), rect.right_bottom()], bot_stroke);
}

fn draw_flyout_triangle(painter: &egui::Painter, rect: egui::Rect) {
    let br = rect.right_bottom() - egui::vec2(3.5, 3.5);
    painter.add(egui::Shape::convex_polygon(
        vec![
            br + egui::vec2(-5., -5.),
            br + egui::vec2(-5., 0.),
            br + egui::vec2(0., -2.5),
        ],
        egui::Color32::from_gray(30),
        egui::Stroke::NONE,
    ));
}

fn draw_tool_icon(painter: &egui::Painter, rect: egui::Rect, tool: Tool) {
    let center = rect.center();
    let dark = egui::Color32::from_gray(28);
    let stroke = egui::Stroke::new(1.6, dark);
    match tool {
        Tool::Select => {
            let pts = vec![
                center + egui::vec2(-5., -10.),
                center + egui::vec2(-5., 7.),
                center + egui::vec2(-1., 3.),
                center + egui::vec2(2.5, 9.),
                center + egui::vec2(5., 7.5),
                center + egui::vec2(1.5, 2.),
                center + egui::vec2(7., 2.),
            ];
            painter.add(egui::Shape::line(pts.clone(), egui::Stroke::new(1.2, dark)));
            painter.add(egui::Shape::convex_polygon(
                vec![pts[0], pts[1], pts[2], pts[6]],
                dark,
                egui::Stroke::NONE,
            ));
            painter.line_segment([pts[2], pts[3]], egui::Stroke::new(2.2, dark));
        }
        Tool::RotateArrow => {
            painter.circle_stroke(center, 8.5, stroke);
            let tip = center + egui::vec2(8.5, -2.);
            painter.line_segment([tip, tip + egui::vec2(-4.5, -3.)], stroke);
            painter.line_segment([tip, tip + egui::vec2(2., -4.5)], stroke);
            painter.circle_filled(center, 2.4, egui::Color32::from_rgb(190, 50, 40));
        }
        Tool::DilateArrow => {
            let a = center + egui::vec2(-8., 8.);
            let b = center + egui::vec2(8., -8.);
            painter.line_segment([a, b], stroke);
            painter.line_segment([b, b + egui::vec2(-5.5, 0.)], stroke);
            painter.line_segment([b, b + egui::vec2(0., 5.5)], stroke);
            painter.circle_filled(a, 2.6, egui::Color32::from_rgb(190, 50, 40));
        }
        Tool::Point => {
            painter.circle_filled(center, 3.3, dark);
        }
        Tool::Circle => {
            painter.circle_stroke(center, 11.5, egui::Stroke::new(1.5, dark));
            let cross = egui::Stroke::new(1.1, egui::Color32::from_rgb(55, 85, 130));
            painter.line_segment(
                [center + egui::vec2(-3.5, 0.), center + egui::vec2(3.5, 0.)],
                cross,
            );
            painter.line_segment(
                [center + egui::vec2(0., -3.5), center + egui::vec2(0., 3.5)],
                cross,
            );
        }
        Tool::Segment => {
            let a = center + egui::vec2(-10., 10.);
            let b = center + egui::vec2(10., -10.);
            painter.line_segment([a, b], stroke);
            painter.circle_filled(a, 2.1, dark);
            painter.circle_filled(b, 2.1, dark);
        }
        Tool::Ray => {
            let a = center + egui::vec2(-10., 10.);
            let b = center + egui::vec2(10., -10.);
            painter.line_segment([a, b], stroke);
            painter.circle_filled(a, 2.2, dark);
            painter.line_segment([b, b + egui::vec2(-6., 1.)], stroke);
            painter.line_segment([b, b + egui::vec2(-1., 6.)], stroke);
        }
        Tool::Line => {
            let a = center + egui::vec2(-10.5, 10.5);
            let b = center + egui::vec2(10.5, -10.5);
            painter.line_segment([a, b], stroke);
            painter.line_segment([a, a + egui::vec2(5.5, -0.8)], stroke);
            painter.line_segment([a, a + egui::vec2(0.8, -5.5)], stroke);
            painter.line_segment([b, b + egui::vec2(-5.5, 0.8)], stroke);
            painter.line_segment([b, b + egui::vec2(-0.8, 5.5)], stroke);
        }
        Tool::Polygon(mode) => {
            let r = 11.5f32;
            let verts: Vec<egui::Pos2> = (0..5)
                .map(|i| {
                    let angle =
                        -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::TAU / 5.0;
                    center + egui::vec2(r * angle.cos(), r * angle.sin())
                })
                .collect();
            let fill = match mode {
                PolygonToolMode::EdgesOnly => egui::Color32::TRANSPARENT,
                _ => egui::Color32::from_rgb(95, 155, 205),
            };
            let edge = match mode {
                PolygonToolMode::InteriorOnly => egui::Stroke::NONE,
                _ => egui::Stroke::new(1.5, dark),
            };
            painter.add(egui::Shape::convex_polygon(verts.clone(), fill, edge));
            for v in verts {
                painter.circle_filled(v, 1.9, dark);
            }
        }
        Tool::Text => {
            painter.text(
                center + egui::vec2(0., 1.),
                egui::Align2::CENTER_CENTER,
                "A",
                egui::FontId::new(26., egui::FontFamily::Proportional),
                dark,
            );
        }
        Tool::Marker => {
            // Classic GSP5 angled black marker nib with curved blue ink trail.
            let blue = egui::Color32::from_rgb(45, 130, 205);
            painter.line_segment(
                [center + egui::vec2(-9., 10.), center + egui::vec2(7., 9.)],
                egui::Stroke::new(1.8, blue),
            );
            let nib = center + egui::vec2(-9., 8.);
            let body_a = center + egui::vec2(-5., 4.);
            let body_b = center + egui::vec2(8., -9.);
            painter.line_segment([nib, body_a], egui::Stroke::new(2.2, dark));
            painter.line_segment([body_a, body_b], egui::Stroke::new(5.5, dark));
            painter.line_segment(
                [center + egui::vec2(-2., 1.), center + egui::vec2(6., -7.)],
                egui::Stroke::new(1.3, egui::Color32::from_gray(205)),
            );
        }
        Tool::InkPen => {
            let red = egui::Color32::from_rgb(205, 40, 40);
            let nib = center + egui::vec2(-9., 9.);
            let top = center + egui::vec2(8., -8.);
            painter.line_segment([nib, top], egui::Stroke::new(3.5, red));
            painter.circle_filled(nib, 2.0, dark);
        }
        Tool::InkEraser => {
            let box_rect = egui::Rect::from_center_size(center, egui::vec2(18., 12.));
            painter.rect(
                box_rect,
                2.,
                egui::Color32::from_rgb(245, 195, 200),
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.line_segment(
                [
                    egui::pos2(box_rect.center().x, box_rect.top()),
                    egui::pos2(box_rect.center().x, box_rect.bottom()),
                ],
                stroke,
            );
        }
        Tool::Info => {
            // Classic GSP5 blue speech bubble with bold 'i'.
            let bubble_color = egui::Color32::from_rgb(45, 115, 185);
            let bubble =
                egui::Rect::from_center_size(center + egui::vec2(0., -1.), egui::vec2(24., 19.));
            painter.rect(
                bubble,
                6.,
                egui::Color32::from_rgb(235, 245, 255),
                egui::Stroke::new(2.0, bubble_color),
                egui::StrokeKind::Inside,
            );
            painter.text(
                bubble.center(),
                egui::Align2::CENTER_CENTER,
                "i",
                egui::FontId::new(16., egui::FontFamily::Proportional),
                dark,
            );
        }
        Tool::Custom(_) => {}
    }
}

fn draw_custom_tools_icon(painter: &egui::Painter, rect: egui::Rect) {
    let center = rect.center();
    let dark = egui::Color32::from_gray(30);
    // Classic GSP5 ▶⋮ icon (play triangle + 3 stacked dots).
    painter.add(egui::Shape::convex_polygon(
        vec![
            center + egui::vec2(-10., -9.),
            center + egui::vec2(-10., 9.),
            center + egui::vec2(1., 0.),
        ],
        dark,
        egui::Stroke::NONE,
    ));
    for dy in [-6.5, 0., 6.5] {
        painter.rect_filled(
            egui::Rect::from_center_size(center + egui::vec2(8., dy), egui::vec2(3.5, 3.5)),
            0.,
            dark,
        );
    }
}

fn tool_tooltip(tool: Tool) -> &'static str {
    match tool {
        Tool::Select => "Selection Arrow",
        Tool::RotateArrow => "Rotate Arrow",
        Tool::DilateArrow => "Dilate Arrow",
        Tool::Point => "Point",
        Tool::Circle => "Compass",
        Tool::Segment => "Segment",
        Tool::Ray => "Ray",
        Tool::Line => "Line",
        Tool::Polygon(PolygonToolMode::InteriorOnly) => "Polygon",
        Tool::Polygon(PolygonToolMode::InteriorAndEdges) => "Polygon with Edges",
        Tool::Polygon(PolygonToolMode::EdgesOnly) => "Polygon Edges",
        Tool::Text => "Text",
        Tool::Marker => "Marker",
        Tool::InkPen => "Freehand Pen",
        Tool::InkEraser => "Eraser",
        Tool::Info => "Information",
        Tool::Custom(_) => "Custom Tools",
    }
}

impl Editor {
    fn activate_tool(&mut self, tool: Tool) {
        self.commit_inline_text_edit();
        self.tool = tool;
        self.toolbox.remember(tool);
        self.toolbox.open_flyout = None;
        self.pending = None;
        self.polygon_vertices.clear();
        self.marker_angle_points.clear();
        self.arrow_drag_anchor = None;
        self.ink.cancel_active();
        self.custom_tool_inputs.clear();
        if tool == Tool::Info {
            self.show_inspector = true;
        }
    }

    pub(super) fn window_menu_ui(&mut self, ui: &mut egui::Ui) {
        ui.menu_button(tr("Window"), |ui| {
            ui.checkbox(&mut self.show_inspector, tr("Object Information"));
            ui.checkbox(&mut self.show_toolbox, tr("Toolbox"));
            ui.separator();
            ui.menu_button(tr("Language"), |ui| {
                for (language, name) in [
                    (Language::English, "English"),
                    (Language::Chinese, "简体中文"),
                ] {
                    if ui
                        .selectable_label(self.language == language, name)
                        .clicked()
                    {
                        self.language = language;
                        language.activate();
                        if let Err(error) = language.save() {
                            self.status = format!("Could not save language preference: {error}");
                        }
                        ui.ctx().request_repaint();
                        ui.close();
                    }
                }
            });
        });
        ui.menu_button(tr("Help"), |ui| {
            if ui.button(tr("About Sketchpad RS")).clicked() {
                self.show_about = true;
                ui.close();
            }
        });
    }

    pub(super) fn tool_strip_ui(&mut self, root: &mut egui::Ui) {
        if !self.show_toolbox {
            return;
        }
        self.toolbox.remember(self.tool);
        let tile_size = egui::vec2(44., 42.);

        egui::Panel::left("tool_strip")
            .resizable(false)
            .exact_size(48.)
            .frame(
                egui::Frame::NONE
                    .fill(egui::Color32::from_gray(236))
                    .inner_margin(egui::Margin::symmetric(2, 2))
                    .stroke(egui::Stroke::new(1., egui::Color32::from_gray(185))),
            )
            .show(root, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(0., 1.);
                let slots: [(Tool, Option<ToolFlyout>); 8] = [
                    (self.toolbox.arrow, Some(ToolFlyout::Arrow)),
                    (Tool::Point, None),
                    (Tool::Circle, None),
                    (self.toolbox.straightedge, Some(ToolFlyout::Straightedge)),
                    (self.toolbox.polygon, Some(ToolFlyout::Polygon)),
                    (Tool::Text, None),
                    (self.toolbox.marker, Some(ToolFlyout::Marker)),
                    (Tool::Info, None),
                ];

                for (slot_tool, flyout) in slots {
                    let (rect, response) = ui.allocate_exact_size(tile_size, egui::Sense::click());
                    let selected = match flyout {
                        Some(ToolFlyout::Arrow) => matches!(
                            self.tool,
                            Tool::Select | Tool::RotateArrow | Tool::DilateArrow
                        ),
                        Some(ToolFlyout::Straightedge) => {
                            matches!(self.tool, Tool::Segment | Tool::Ray | Tool::Line)
                        }
                        Some(ToolFlyout::Polygon) => matches!(self.tool, Tool::Polygon(_)),
                        Some(ToolFlyout::Marker) => {
                            matches!(self.tool, Tool::Marker | Tool::InkPen | Tool::InkEraser)
                        }
                        None => self.tool == slot_tool,
                    };
                    draw_bevel_tile(ui.painter(), rect, selected, response.hovered());
                    draw_tool_icon(ui.painter(), rect, slot_tool);
                    if flyout.is_some() {
                        draw_flyout_triangle(ui.painter(), rect);
                    }
                    let tip = if flyout.is_some() {
                        format!(
                            "{} ({})",
                            tr(tool_tooltip(slot_tool)),
                            tr("click again or right-click for variants")
                        )
                    } else {
                        tr(tool_tooltip(slot_tool))
                    };
                    let response = response.on_hover_text(tip);
                    if let Some(kind) = flyout {
                        let clicked_corner = response.clicked()
                            && response.interact_pointer_pos().is_some_and(|p| {
                                p.x >= rect.right() - 13. && p.y >= rect.bottom() - 13.
                            });
                        if response.secondary_clicked() || clicked_corner {
                            self.toolbox.open_flyout = if self.toolbox.open_flyout == Some(kind) {
                                None
                            } else {
                                self.toolbox.flyout_anchor =
                                    egui::pos2(rect.right() + 2., rect.top());
                                Some(kind)
                            };
                        } else if response.clicked() {
                            if selected {
                                self.toolbox.open_flyout = if self.toolbox.open_flyout == Some(kind)
                                {
                                    None
                                } else {
                                    self.toolbox.flyout_anchor =
                                        egui::pos2(rect.right() + 2., rect.top());
                                    Some(kind)
                                };
                            } else {
                                self.activate_tool(slot_tool);
                            }
                        }
                    } else if response.clicked() {
                        self.activate_tool(slot_tool);
                    }
                }

                // Slot 9: Custom Tools (▶⋮) matching GSP5Chs.exe.
                let (rect, response) = ui.allocate_exact_size(tile_size, egui::Sense::click());
                let custom_active = matches!(self.tool, Tool::Custom(_));
                draw_bevel_tile(ui.painter(), rect, custom_active, response.hovered());
                draw_custom_tools_icon(ui.painter(), rect);
                let response = response.on_hover_text(tr("Custom Tools"));
                if response.clicked() {
                    self.toolbox.open_flyout = None;
                }
                egui::Popup::menu(&response).show(|ui| self.custom_tools_menu(ui));
            });

        // Horizontal flyout sub-toolbar next to the active toolbox slot (matching gsp5_flyout.png).
        if let Some(flyout) = self.toolbox.open_flyout {
            let variants = ToolboxState::flyout_variants(flyout);
            let mut chosen: Option<Tool> = None;
            egui::Area::new(egui::Id::unique("gsp5_tool_flyout"))
                .order(egui::Order::Foreground)
                .fixed_pos(self.toolbox.flyout_anchor)
                .show(root.ctx(), |ui| {
                    egui::Frame::NONE
                        .fill(egui::Color32::from_gray(236))
                        .inner_margin(egui::Margin::same(2))
                        .stroke(egui::Stroke::new(1., egui::Color32::from_gray(120)))
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(1., 0.);
                            ui.horizontal(|ui| {
                                for &(variant, label) in variants {
                                    let (rect, response) =
                                        ui.allocate_exact_size(tile_size, egui::Sense::click());
                                    draw_bevel_tile(
                                        ui.painter(),
                                        rect,
                                        self.tool == variant,
                                        response.hovered(),
                                    );
                                    draw_tool_icon(ui.painter(), rect, variant);
                                    if response.on_hover_text(tr(label)).clicked() {
                                        chosen = Some(variant);
                                    }
                                }
                            });
                        });
                });
            if let Some(tool) = chosen {
                self.activate_tool(tool);
            }
        }
    }

    pub(super) fn page_tabs_ui(&mut self, root: &mut egui::Ui) {
        if self.doc.page_count < 2 {
            return;
        }
        egui::Panel::bottom("page_tabs").show(root, |ui| {
            // Reserve space for the bar so it cannot cover short page tabs.
            ui.spacing_mut().scroll.floating = false;
            egui::ScrollArea::horizontal().show(ui, |ui| {
                ui.horizontal(|ui| {
                    for page in 0..self.doc.page_count {
                        let label = self
                            .doc
                            .page_names
                            .get(page)
                            .and_then(|name| name.clone())
                            .unwrap_or_else(|| tr(format!("Page {}", page + 1)));
                        if ui
                            .selectable_label(self.doc.active_page == page, label)
                            .clicked()
                        {
                            self.clear_animation_tracks();
                            self.movements.clear();
                            self.presentations.clear();
                            self.stop_all_sounds();
                            self.doc.active_page = page;
                            self.doc.selected.clear();
                            self.selection_order.clear();
                            self.pending = None;
                            self.custom_tool_inputs.clear();
                            self.fit();
                        }
                    }
                });
            });
        });
    }

    pub(super) fn about_ui(&mut self, root: &mut egui::Ui) {
        if !self.show_about {
            return;
        }
        let mut close = false;
        egui::Modal::new(egui::Id::unique("about_sketchpad_rs")).show(root.ctx(), |ui| {
            ui.heading(tr("About Sketchpad RS"));
            ui.label(tr("Dynamic geometry editor for GSP4/GSP5 sketches."));
            close = ui.button(tr("Close")).clicked();
        });
        if close {
            self.show_about = false;
        }
    }
}
