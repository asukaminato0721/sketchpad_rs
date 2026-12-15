use super::menu_btn;
use crate::editor::Editor;
use crate::editor::i18n::tr;
use sketchpad_engine::document::{Kind, SegmentMarkerStyle, TextStyleCommand};
use sketchpad_engine::style_records::{LinePattern, LineWidth, PointStyle, RgbColor};

impl Editor {
    pub(super) fn display_menu_ui(&mut self, ui: &mut egui::Ui) {
        ui.menu_button(tr("Display"), |ui| {
            ui.menu_button(tr("Point Style"), |ui| {
                for (label, style) in [
                    ("Dot", PointStyle::Dot),
                    ("Small", PointStyle::Small),
                    ("Medium", PointStyle::Medium),
                    ("Thick", PointStyle::Large),
                ] {
                    let response = ui.button(tr(label));
                    if response.clicked() {
                        let update_defaults = !ui.input(|input| input.modifiers.shift);
                        self.apply_selected_point_style(style, update_defaults);
                        ui.close();
                    }
                }
            });
            ui.menu_button(tr("Line Width"), |ui| {
                for (label, width) in [
                    ("Hairline", LineWidth::Hairline),
                    ("Thin", LineWidth::Thin),
                    ("Medium", LineWidth::Medium),
                    ("Thick", LineWidth::Thick),
                ] {
                    let response = ui.button(tr(label));
                    if response.clicked() {
                        let update_defaults = !ui.input(|input| input.modifiers.shift);
                        self.apply_selected_line_width(width, update_defaults);
                        ui.close();
                    }
                }
                ui.separator();
                for (label, pattern) in [
                    ("Solid", LinePattern::Solid),
                    ("Dashed", LinePattern::Dashed),
                    ("Dotted", LinePattern::Dotted),
                ] {
                    let response = ui.button(tr(label));
                    if response.clicked() {
                        let update_defaults = !ui.input(|input| input.modifiers.shift);
                        self.apply_selected_line_pattern(pattern, update_defaults);
                        ui.close();
                    }
                }
            });
            ui.menu_button(tr("Color"), |ui| {
                for (label, color) in [
                    (
                        "Red",
                        RgbColor {
                            red: 255,
                            green: 0,
                            blue: 0,
                        },
                    ),
                    (
                        "Orange",
                        RgbColor {
                            red: 255,
                            green: 128,
                            blue: 0,
                        },
                    ),
                    (
                        "Green",
                        RgbColor {
                            red: 0,
                            green: 128,
                            blue: 0,
                        },
                    ),
                    (
                        "Blue",
                        RgbColor {
                            red: 0,
                            green: 0,
                            blue: 255,
                        },
                    ),
                    (
                        "Navy",
                        RgbColor {
                            red: 0,
                            green: 0,
                            blue: 128,
                        },
                    ),
                    (
                        "Purple",
                        RgbColor {
                            red: 128,
                            green: 0,
                            blue: 128,
                        },
                    ),
                    (
                        "Black",
                        RgbColor {
                            red: 0,
                            green: 0,
                            blue: 0,
                        },
                    ),
                ] {
                    let response = ui.button(tr(label));
                    if response.clicked() {
                        let update_defaults = !ui.input(|input| input.modifiers.shift);
                        self.apply_selected_color(color, update_defaults);
                        ui.close();
                    }
                }
                ui.separator();
                ui.menu_button(tr("Color from Values"), |ui| {
                    for (label, model) in [
                        ("Spectrum", crate::editor::colorized::ColorModel::Spectrum),
                        ("Grayscale", crate::editor::colorized::ColorModel::Grayscale),
                        (
                            "RGB (red, green, blue)",
                            crate::editor::colorized::ColorModel::Rgb,
                        ),
                        (
                            "HSV (hue, saturation, brightness)",
                            crate::editor::colorized::ColorModel::Hsv,
                        ),
                    ] {
                        if ui.button(tr(label)).clicked() {
                            self.colorize_selected(model);
                            ui.close();
                        }
                    }
                });
            });
            ui.menu_button(tr("Text"), |ui| {
                if ui.button(tr("Font Family…")).clicked() {
                    self.text_font_input = self
                        .doc
                        .selected
                        .iter()
                        .find_map(|id| self.doc.text_font_state(*id))
                        .map(|style| style.family)
                        .unwrap_or_else(|| "Tahoma".into());
                    self.text_font_dialog = true;
                    ui.close();
                }
                for (label, command) in [
                    ("Bold", TextStyleCommand::Bold),
                    ("Italic", TextStyleCommand::Italic),
                    ("Underline", TextStyleCommand::Underline),
                    ("Increase Size", TextStyleCommand::IncreaseSize),
                    ("Decrease Size", TextStyleCommand::DecreaseSize),
                ] {
                    if ui.button(tr(label)).clicked() {
                        self.apply_selected_text_style(command);
                        ui.close();
                    }
                }
            });
            ui.menu_button(tr("Marker Style"), |ui| {
                let marker_ids: Vec<usize> = self.doc.selected.iter().copied().collect();
                let seg_markers: Vec<usize> = marker_ids
                    .iter()
                    .copied()
                    .filter(|&id| {
                        matches!(
                            self.doc
                                .objects()
                                .get(id.saturating_sub(1))
                                .map(|o| &o.kind),
                            Some(Kind::SegmentMarker { .. } | Kind::SegmentArrow { .. })
                        )
                    })
                    .collect();
                let angle_markers: Vec<usize> = marker_ids
                    .iter()
                    .copied()
                    .filter(|&id| {
                        matches!(
                            self.doc
                                .objects()
                                .get(id.saturating_sub(1))
                                .map(|o| &o.kind),
                            Some(Kind::AngleMarker(..))
                        )
                    })
                    .collect();
                for (label, style) in [
                    ("1 Tick Mark", SegmentMarkerStyle::Ticks(1)),
                    ("2 Tick Marks", SegmentMarkerStyle::Ticks(2)),
                    ("3 Tick Marks", SegmentMarkerStyle::Ticks(3)),
                    ("Forward Arrow", SegmentMarkerStyle::ArrowForward),
                    ("Backward Arrow", SegmentMarkerStyle::ArrowBackward),
                ] {
                    if ui
                        .add_enabled(!seg_markers.is_empty(), egui::Button::new(tr(label)))
                        .clicked()
                    {
                        for &id in &seg_markers {
                            if let Err(error) = self.doc.set_segment_marker_style(id, style) {
                                self.status = error;
                            }
                        }
                        ui.close();
                    }
                }
                ui.separator();
                for (label, count) in [
                    ("1 Angle Arc", 1u16),
                    ("2 Angle Arcs", 2u16),
                    ("3 Angle Arcs", 3u16),
                ] {
                    if ui
                        .add_enabled(!angle_markers.is_empty(), egui::Button::new(tr(label)))
                        .clicked()
                    {
                        for &id in &angle_markers {
                            if let Err(error) = self.doc.set_angle_marker_count(id, count) {
                                self.status = error;
                            }
                        }
                        ui.close();
                    }
                }
                if ui
                    .add_enabled(
                        !angle_markers.is_empty(),
                        egui::Button::new(tr("Toggle Angle Arrow")),
                    )
                    .clicked()
                {
                    for &id in &angle_markers {
                        let current = self.doc.objects()[id - 1]
                            .angle_marker_style
                            .is_some_and(|s| s.arrow);
                        if let Err(error) = self.doc.set_angle_marker_arrow(id, !current) {
                            self.status = error;
                        }
                    }
                    ui.close();
                }
            });
            ui.menu_button(tr("Layer & Detail"), |ui| {
                let has_filled = self.doc.selected.iter().any(|&id| {
                    self.doc
                        .objects()
                        .get(id.saturating_sub(1))
                        .is_some_and(|o| o.kind.is_filled_region() && o.interior_order.is_some())
                });
                if ui
                    .add_enabled(has_filled, egui::Button::new(tr("Bring to Front")))
                    .clicked()
                {
                    self.status = match self.doc.reorder_selected_regions(true) {
                        Ok(count) => format!("Brought {count} interior(s) to front"),
                        Err(error) => error,
                    };
                    ui.close();
                }
                if ui
                    .add_enabled(has_filled, egui::Button::new(tr("Send to Back")))
                    .clicked()
                {
                    self.status = match self.doc.reorder_selected_regions(false) {
                        Ok(count) => format!("Sent {count} interior(s) to back"),
                        Err(error) => error,
                    };
                    ui.close();
                }
                ui.separator();
                if ui.button(tr("Increase Resolution")).clicked() {
                    self.status = match self.doc.adjust_selected_resolution(true) {
                        Ok(count) => format!("Increased resolution on {count} object(s)"),
                        Err(error) => error,
                    };
                    ui.close();
                }
                if ui.button(tr("Decrease Resolution")).clicked() {
                    self.status = match self.doc.adjust_selected_resolution(false) {
                        Ok(count) => format!("Decreased resolution on {count} object(s)"),
                        Err(error) => error,
                    };
                    ui.close();
                }
                if ui.button(tr("Increase Iterations")).clicked() {
                    self.status = match self.doc.adjust_selected_iteration_depth(1) {
                        Ok(count) => format!("Increased depth on {count} iteration(s)"),
                        Err(error) => error,
                    };
                    ui.close();
                }
                if ui.button(tr("Decrease Iterations")).clicked() {
                    self.status = match self.doc.adjust_selected_iteration_depth(-1) {
                        Ok(count) => format!("Decreased depth on {count} iteration(s)"),
                        Err(error) => error,
                    };
                    ui.close();
                }
            });
            ui.separator();
            if ui.add(menu_btn(tr("Hide Objects"), "Ctrl+H")).clicked() {
                self.doc.set_selected_visibility(false);
                self.selection_order
                    .retain(|id| self.doc.selected.contains(id));
                ui.close();
            }
            if ui
                .add(menu_btn(tr("Show All Hidden"), "Shift+Ctrl+H"))
                .clicked()
            {
                self.doc.show_all_hidden();
                ui.close();
            }
            ui.separator();
            let selected_labels = self
                .doc
                .selected
                .iter()
                .copied()
                .filter(|&id| {
                    self.doc.can_edit_geometry_label(id)
                        && self.doc.objects()[id - 1].label.is_some()
                })
                .collect::<Vec<_>>();
            let labels_visible = !selected_labels.is_empty()
                && selected_labels.iter().all(|&id| {
                    self.doc.objects()[id - 1]
                        .label
                        .as_ref()
                        .is_some_and(|label| label.visible())
                });
            if ui
                .add_enabled(
                    !selected_labels.is_empty(),
                    egui::Button::new(tr(if labels_visible {
                        "Hide Labels"
                    } else {
                        "Show Labels"
                    })),
                )
                .clicked()
            {
                self.status = match self
                    .doc
                    .set_selected_geometry_label_visibility(!labels_visible)
                {
                    Ok(count) => format!("Updated {count} object label(s)"),
                    Err(error) => error,
                };
                ui.close();
            }
            if ui.button(tr("Auto-Label Selected")).clicked() {
                self.auto_label_selected();
                ui.close();
            }
            if ui.button(tr("Reset Next Label")).clicked() {
                self.reset_next_label();
                ui.close();
            }
            ui.separator();
            let tracing = !self.doc.selected.is_empty()
                && self
                    .doc
                    .selected
                    .iter()
                    .all(|&id| self.doc.objects().get(id - 1).is_some_and(|o| o.tracing));
            if ui
                .add(menu_btn(
                    tr(if tracing {
                        "Stop Tracing"
                    } else {
                        "Trace Objects"
                    }),
                    "Ctrl+T",
                ))
                .clicked()
            {
                self.status = match self.doc.set_selected_tracing(!tracing) {
                    Ok(0) => "Select a geometric object".into(),
                    Ok(count) => format!("Updated tracing on {count} object(s)"),
                    Err(error) => error,
                };
                ui.close();
            }
            if ui
                .add(menu_btn(tr("Erase Traces"), "Shift+Ctrl+E"))
                .clicked()
            {
                self.trace_marks.clear();
                self.status = "Erased traces".into();
                ui.close();
            }
            ui.menu_button(tr("Freehand Pen"), |ui| {
                let is_smooth = self.ink.smoothing == crate::editor::ink::InkSmoothing::Smooth;
                if ui
                    .selectable_label(!is_smooth, tr("Freehand Effect"))
                    .clicked()
                {
                    self.ink.smoothing = crate::editor::ink::InkSmoothing::Freehand;
                    ui.close();
                }
                if ui.selectable_label(is_smooth, tr("Smooth Curve")).clicked() {
                    self.ink.smoothing = crate::editor::ink::InkSmoothing::Smooth;
                    ui.close();
                }
                ui.separator();
                for (label, px) in [
                    ("Hairline", 1.2f32),
                    ("Thin", 2.5),
                    ("Medium", 4.5),
                    ("Thick", 7.5),
                ] {
                    let active = (self.ink.width.px() - px).abs() < 0.1;
                    if ui.selectable_label(active, tr(label)).clicked() {
                        self.ink.width = crate::editor::ink::InkWidth::new(px);
                        ui.close();
                    }
                }
                ui.separator();
                for (label, rgb) in [
                    ("Red", [210, 35, 35]),
                    ("Blue", [30, 85, 200]),
                    ("Green", [25, 145, 65]),
                    ("Orange", [235, 125, 20]),
                    ("Black", [25, 25, 25]),
                ] {
                    if ui
                        .selectable_label(self.ink.color == rgb, tr(label))
                        .clicked()
                    {
                        self.ink.color = rgb;
                        ui.close();
                    }
                }
                ui.separator();
                if ui
                    .add_enabled(self.ink.can_undo(), egui::Button::new(tr("Undo Ink")))
                    .clicked()
                {
                    self.ink.undo();
                    ui.close();
                }
                if ui
                    .add_enabled(self.ink.can_redo(), egui::Button::new(tr("Redo Ink")))
                    .clicked()
                {
                    self.ink.redo();
                    ui.close();
                }
                let page_count = self.ink.page_stroke_count(self.doc.active_page);
                if ui
                    .add_enabled(page_count > 0, egui::Button::new(tr("Clear Ink Drawings")))
                    .clicked()
                {
                    let removed = self.ink.clear_page(self.doc.active_page);
                    self.status = format!("Cleared {removed} ink stroke(s)");
                    ui.close();
                }
            });
            ui.separator();
            if ui.button(tr("Animate Objects")).clicked() {
                self.animate_selected();
                ui.close();
            }
            if ui
                .add_enabled(
                    !self.animations.is_empty(),
                    egui::Button::new(tr("Increase Speed")),
                )
                .clicked()
            {
                self.animation_speed = (self.animation_speed * 2.).min(8.);
                ui.close();
            }
            if ui
                .add_enabled(
                    !self.animations.is_empty(),
                    egui::Button::new(tr("Decrease Speed")),
                )
                .clicked()
            {
                self.animation_speed = (self.animation_speed / 2.).max(0.125);
                ui.close();
            }
            if ui
                .add_enabled(
                    !self.animations.is_empty() || !self.movements.is_empty(),
                    egui::Button::new(tr("Stop Animation")),
                )
                .clicked()
            {
                self.stop_animation();
                ui.close();
            }
            ui.separator();
            if ui
                .add(menu_btn(
                    tr(if self.show_text_palette {
                        "Hide Text Palette"
                    } else {
                        "Show Text Palette"
                    }),
                    "Shift+Ctrl+T",
                ))
                .clicked()
            {
                self.show_text_palette = !self.show_text_palette;
                ui.close();
            }
            if ui
                .button(tr(if self.show_symbol_palette {
                    "Hide Symbol Palette"
                } else {
                    "Show Symbol Palette"
                }))
                .clicked()
            {
                self.show_symbol_palette = !self.show_symbol_palette;
                ui.close();
            }
            if ui
                .button(tr(if self.show_motion_controller {
                    "Hide Motion Controller"
                } else {
                    "Show Motion Controller"
                }))
                .clicked()
            {
                self.show_motion_controller = !self.show_motion_controller;
                ui.close();
            }
            if ui
                .button(tr(if self.show_script_view {
                    "Hide Script View"
                } else {
                    "Show Script View"
                }))
                .clicked()
            {
                self.show_script_view = !self.show_script_view;
                ui.close();
            }
            if ui
                .button(tr(if self.show_toolbox {
                    "Hide Toolbox"
                } else {
                    "Show Toolbox"
                }))
                .clicked()
            {
                self.show_toolbox = !self.show_toolbox;
                ui.close();
            }
            ui.separator();
            if ui.button(tr("Fit Sketch")).clicked() {
                self.fit();
                ui.close();
            }
        });
    }
}
