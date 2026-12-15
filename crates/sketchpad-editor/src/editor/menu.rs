use super::i18n::tr;
use super::{
    Editor, LinkButtonDraft, MovementButtonDraft, OutputAction, PendingAction,
    PresentationButtonDraft, ScrollButtonDraft, ShapeMeasure,
};
use sketchpad_engine::action_records::{MovementSpeed, PresentationMode, ScrollPlacement};
use sketchpad_engine::coordinate_measure_records::CoordinateMeasureKind;
use sketchpad_engine::document::{
    Document, ImagePlacement, Kind, SegmentMarkerStyle, TextStyleCommand,
};
use sketchpad_engine::graph::GridForm;
use sketchpad_engine::plot_points_records::PlotPointsMode;
use sketchpad_engine::style_records::{LinePattern, LineWidth, PointStyle, RgbColor};

fn menu_btn(label: impl Into<egui::WidgetText>, shortcut: &str) -> egui::Button<'static> {
    let btn = egui::Button::new(label.into());
    if shortcut.is_empty() {
        btn
    } else {
        btn.shortcut_text(shortcut)
    }
}

impl Editor {
    pub(super) fn menu_ui(&mut self, root: &mut egui::Ui) {
        self.language.activate();
        egui::Panel::top("menu").show(root, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button(tr("File"), |ui| {
                    if ui.add(menu_btn(tr("New"), "Ctrl+N")).clicked() {
                        if self.doc.dirty {
                            self.pending_action = Some(PendingAction::New);
                        } else {
                            self.replace_document(Document::new());
                        }
                        ui.close();
                    }
                    if ui.add(menu_btn(tr("Open…"), "Ctrl+O")).clicked() {
                        if let Some(p) = rfd::FileDialog::new()
                            .add_filter("Sketchpad document", &["gsp"])
                            .pick_file()
                        {
                            if self.doc.dirty {
                                self.pending_action = Some(PendingAction::Open(p));
                            } else {
                                self.open(p);
                            }
                        }
                        ui.close();
                    }
                    if ui.button(tr("Open Built-in Demo")).clicked() {
                        if self.doc.dirty {
                            self.pending_action = Some(PendingAction::Demo);
                        } else {
                            self.open_demo();
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui.add(menu_btn(tr("Save"), "Ctrl+S")).clicked() {
                        self.save(false);
                        ui.close();
                    }
                    if ui.add(menu_btn(tr("Save As…"), "Shift+Ctrl+S")).clicked() {
                        self.save(true);
                        ui.close();
                    }
                    if ui.add(menu_btn(tr("Close"), "Ctrl+W")).clicked() {
                        if self.doc.dirty {
                            self.pending_action = Some(PendingAction::New);
                        } else {
                            self.replace_document(Document::new());
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .add(menu_btn(tr("Document Options…"), "Shift+Ctrl+D"))
                        .clicked()
                    {
                        self.document_options_page = self.doc.active_page;
                        self.page_name_draft = self.doc.page_names[self.doc.active_page]
                            .clone()
                            .unwrap_or_default();
                        self.document_options_dialog = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(tr("Page Setup…")).clicked() {
                        self.page_setup_dialog = true;
                        ui.close();
                    }
                    if ui.button(tr("Print Preview")).clicked() {
                        self.print_preview_texture = None;
                        self.print_preview_error = None;
                        self.print_preview_dialog = true;
                        ui.close();
                    }
                    if ui.button(tr("Print…")).clicked() {
                        self.pending_output = Some(OutputAction::Print);
                        ui.close();
                    }
                    ui.separator();
                    ui.menu_button(tr("Import / Export"), |ui| {
                        if ui.button(tr("Import PNG Picture…")).clicked() {
                            self.import_picture();
                            ui.close();
                        }
                        ui.separator();
                        if ui.button(tr("Export SVG…")).clicked() {
                            self.pending_output = Some(OutputAction::Svg);
                            ui.close();
                        }
                        if ui.button(tr("Save as Web Page…")).clicked() {
                            self.pending_output = Some(OutputAction::Html);
                            ui.close();
                        }
                        if ui.button(tr("Export PDF…")).clicked() {
                            self.pending_output = Some(OutputAction::Pdf);
                            ui.close();
                        }
                    });
                    ui.separator();
                    if ui.add(menu_btn(tr("Quit"), "Ctrl+Q")).clicked() {
                        if self.doc.dirty {
                            self.pending_action = Some(PendingAction::Quit);
                        } else {
                            self.exit_requested = true;
                        }
                        ui.close();
                    }
                });
                ui.menu_button(tr("Edit"), |ui| {
                    if ui
                        .add_enabled(self.doc.undo_len() > 0, menu_btn(tr("Undo"), "Ctrl+Z"))
                        .clicked()
                    {
                        self.apply_history(false);
                        ui.close();
                    }
                    if ui
                        .add_enabled(self.doc.redo_len() > 0, menu_btn(tr("Redo"), "Ctrl+R"))
                        .clicked()
                    {
                        self.apply_history(true);
                        ui.close();
                    }
                    ui.separator();
                    if ui.add(menu_btn(tr("Cut"), "Ctrl+X")).clicked() {
                        self.cut_selected();
                        ui.close();
                    }
                    if ui.add(menu_btn(tr("Copy"), "Ctrl+C")).clicked() {
                        self.copy_selected();
                        ui.close();
                    }
                    if ui.add(menu_btn(tr("Paste"), "Ctrl+V")).clicked() {
                        self.paste();
                        ui.close();
                    }
                    if ui.add(menu_btn(tr("Clear"), "Del")).clicked() {
                        self.clear_selected();
                        ui.close();
                    }
                    ui.separator();
                    ui.menu_button(tr("Action Buttons"), |ui| {
                        let targets: Vec<_> = self
                            .selection_order
                            .iter()
                            .copied()
                            .filter(|id| {
                                self.doc.objects().get(id - 1).is_some_and(|object| {
                                object.page == self.doc.active_page
                                    && object.visible
                                    && !object.deleted
                                    && !object.kind.is_action_button()
                                    && !matches!(object.kind, Kind::Unsupported(_))
                                })
                            })
                            .collect();
                        if ui
                            .add_enabled(
                                self.doc.can_add_hide_show_button_for_targets(&targets).is_ok(),
                                egui::Button::new(tr("Hide/Show")),
                            )
                            .clicked()
                        {
                            match self.doc.add_hide_show_button_for_targets(&targets) {
                                Ok(id) => self.select_only(id),
                                Err(error) => self.status = error,
                            }
                            ui.close();
                        }
                        let sound_functions = self
                            .selection_order
                            .iter()
                            .copied()
                            .filter(|&id| {
                                self.doc.objects().get(id - 1).is_some_and(|object| {
                                    object.page == self.doc.active_page
                                        && object.visible
                                        && !object.deleted
                                        && object.kind.is_function()
                                })
                            })
                            .collect::<Vec<_>>();
                        if ui
                            .add_enabled(
                                sound_functions.len() == self.selection_order.len()
                                    && self
                                        .doc
                                        .can_add_sound_button_for_functions(&sound_functions)
                                        .is_ok(),
                                egui::Button::new(tr("Sound")),
                            )
                            .clicked()
                        {
                            match self.doc.add_sound_button_for_functions(&sound_functions) {
                                Ok(id) => self.select_only(id),
                                Err(error) => self.status = error,
                            }
                            ui.close();
                        }
                        let animation_draft = self.animation_button_draft();
                        let animation_ready = animation_draft.as_ref().is_some_and(|draft| {
                            let settings = draft
                                .targets
                                .iter()
                                .copied()
                                .zip(draft.settings.iter().copied())
                                .collect::<Vec<_>>();
                            self.doc
                                .can_add_animation_button_for_targets_with_settings_and_label(
                                    &settings,
                                    draft.label.as_deref(),
                                )
                                .is_ok()
                        });
                        if ui
                            .add_enabled(
                                animation_ready,
                                egui::Button::new(tr("Animation")),
                            )
                            .clicked()
                        {
                            self.animation_button_dialog = animation_draft;
                            ui.close();
                        }
                        let movement_pairs = self.selection_order.as_chunks::<2>().0.iter()
                            .map(|pair| (pair[0], pair[1])).collect::<Vec<_>>();
                        let movement_enabled = self.selection_order.len().is_multiple_of(2)
                            && self.doc.can_add_movement_button_for_pairs(&movement_pairs).is_ok();
                        if ui.add_enabled(movement_enabled, egui::Button::new(tr("Movement"))).clicked() {
                            self.movement_button_dialog = Some(MovementButtonDraft {
                                pairs: movement_pairs, speed: MovementSpeed::Medium, follow: true,
                            });
                            ui.close();
                        }
                        let presentation_targets = self.selection_order.iter().copied()
                            .filter(|id| self.doc.objects().get(id - 1).is_some_and(|object| {
                                object.visible && !object.deleted && object.page == self.doc.active_page
                                    && object.kind.is_action_button()
                            }))
                            .collect::<Vec<_>>();
                        if ui.add_enabled(presentation_targets.len() == self.selection_order.len()
                            && self.doc.can_add_presentation_button_for_targets(&presentation_targets).is_ok(),
                            egui::Button::new(tr("Presentation"))).clicked()
                        {
                            self.presentation_button_dialog = Some(PresentationButtonDraft {
                                targets: presentation_targets,
                                mode: PresentationMode::Simultaneous,
                                options: sketchpad_engine::action_records::PresentationOptions::for_mode(
                                    PresentationMode::Simultaneous,
                                ),
                            });
                            ui.close();
                        }
                        if ui.add_enabled(
                            (!self.doc.partial_view && self.doc.page_count == 1)
                                || (self.doc.page_count > 1
                                    && !self.doc.objects().iter().any(|object| matches!(object.kind, Kind::Unsupported(_)))),
                            egui::Button::new(tr("Link…"))).clicked()
                        {
                            self.link_dialog = Some(LinkButtonDraft {
                                use_page: self.doc.page_count > 1,
                                target_page: usize::from(self.doc.active_page == 0),
                                target_button_ordinal: None,
                                url: "https://".into(),
                            });
                            ui.close();
                        }
                        let scroll_target = match self.selection_order.as_slice() {
                            [target] if self.doc.can_add_scroll_button(*target).is_ok() => Some(*target),
                            _ => None,
                        };
                        if ui.add_enabled(scroll_target.is_some(),
                            egui::Button::new(tr("Scroll"))).clicked()
                        {
                            self.scroll_button_dialog = Some(ScrollButtonDraft {
                                target: scroll_target.unwrap(),
                                placement: ScrollPlacement::UpperLeft,
                            });
                            ui.close();
                        }
                    });
                    let select_all_label = match self.tool {
                        super::Tool::Point => "Select All Points",
                        super::Tool::Segment => "Select All Segments",
                        super::Tool::Ray => "Select All Rays",
                        super::Tool::Line => "Select All Lines",
                        super::Tool::Circle => "Select All Circles",
                        super::Tool::Polygon(_) => "Select All Polygons",
                        super::Tool::Text => "Select All Text",
                        super::Tool::Marker => "Select All Markers",
                        _ => "Select All",
                    };
                    if ui.add(menu_btn(tr(select_all_label), "Ctrl+A")).clicked() {
                        self.select_all_matching_tool();
                        ui.close();
                    }
                    if ui.button(tr("Select Parents")).clicked() {
                        self.select_related(false);
                        ui.close();
                    }
                    if ui.button(tr("Select Children")).clicked() {
                        self.select_related(true);
                        ui.close();
                    }
                    ui.separator();
                    let crop_pair = if self.selection_order.len() == 2 {
                        let picture = self.selection_order.iter().copied().find(|id| {
                            self.doc.objects().get(id - 1).is_some_and(|object| {
                                matches!(
                                    object.kind,
                                    Kind::Image {
                                        placement: ImagePlacement::Independent(_),
                                        ..
                                    }
                                )
                            })
                        });
                        let polygon = self.selection_order.iter().copied().find(|id| {
                            self.doc
                                .objects()
                                .get(id - 1)
                                .is_some_and(|object| object.kind.is_polygon())
                        });
                        picture.zip(polygon).filter(|(picture, polygon)| {
                            self.doc
                                .can_crop_picture_to_polygon(*picture, *polygon)
                                .is_ok()
                        })
                    } else {
                        None
                    };
                    if ui
                        .add_enabled(
                            crop_pair.is_some(),
                            egui::Button::new(tr("Crop Picture to Polygon")),
                        )
                        .clicked()
                    {
                        let (picture, polygon) = crop_pair.unwrap();
                        match self.doc.crop_picture_to_polygon(picture, polygon) {
                            Ok(id) => {
                                self.select_only(id);
                                self.status = "Created a live cropped picture".into();
                            }
                            Err(error) => self.status = error,
                        }
                        ui.close();
                    }
                    ui.separator();
                    let split_point = (self.doc.selected.len() == 1)
                        .then(|| *self.doc.selected.iter().next().unwrap())
                        .filter(|&id| self.doc.can_split_point(id));
                    if ui
                        .add_enabled(split_point.is_some(), egui::Button::new(tr("Split Point")))
                        .clicked()
                    {
                        let id = split_point.unwrap();
                        match self.doc.split_point(id) {
                            Ok(()) => self.status = format!("Split point {id} from its parents"),
                            Err(error) => self.status = error,
                        }
                        ui.close();
                    }
                    let merge_points = {
                        let ordered = self
                            .selection_order
                            .iter()
                            .copied()
                            .filter(|id| self.doc.selected.contains(id))
                            .collect::<Vec<_>>();
                        match ordered.as_slice() {
                            &[source, target] if self.doc.can_merge_points(source, target) => {
                                Some((source, target))
                            }
                            _ => None,
                        }
                    };
                    if ui
                        .add_enabled(merge_points.is_some(), egui::Button::new(tr("Merge Points")))
                        .clicked()
                    {
                        let (source, target) = merge_points.unwrap();
                        match self.doc.merge_points(source, target) {
                            Ok(()) => {
                                self.selection_order = vec![target];
                                self.status =
                                    format!("Merged independent point {source} into point {target}");
                            }
                            Err(error) => self.status = error,
                        }
                        ui.close();
                    }
                    let merge_to_path = {
                        let ordered = self
                            .selection_order
                            .iter()
                            .copied()
                            .filter(|id| self.doc.selected.contains(id))
                            .collect::<Vec<_>>();
                        match *ordered.as_slice() {
                            [first, second] if self.doc.can_merge_point_to_path(first, second) => {
                                Some((first, second))
                            }
                            [first, second] if self.doc.can_merge_point_to_path(second, first) => {
                                Some((second, first))
                            }
                            _ => None,
                        }
                    };
                    if ui
                        .add_enabled(
                            merge_to_path.is_some(),
                            egui::Button::new(tr("Merge Point to Path")),
                        )
                        .clicked()
                    {
                        let (point_id, host_id) = merge_to_path.unwrap();
                        match self.doc.merge_point_to_path(point_id, host_id) {
                            Ok(id) => {
                                self.select_only(id);
                                self.status =
                                    format!("Merged point {point_id} onto path {host_id}");
                            }
                            Err(error) => self.status = error,
                        }
                        ui.close();
                    }
                    let edit_definition = if self.doc.selected.len() == 1 {
                        let id = *self.doc.selected.iter().next().unwrap();
                        self.doc.objects().get(id - 1).and_then(|object| {
                            (object.page == self.doc.active_page && !object.deleted)
                                .then_some(&object.kind)
                        }).and_then(|kind| match kind {
                            Kind::FunctionDefinition(_) | Kind::ReferencedFunction(_, _) => {
                                Some((id, "Edit Function"))
                            }
                            Kind::Parameter(_) => Some((id, "Edit Parameter")),
                            Kind::Calculation(_) | Kind::ParameterCalculation(..)
                            | Kind::MeasuredCalculation(..) | Kind::LengthPairCalculation(..) => Some((id, "Edit Calculation")),
                            _ => None,
                        })
                    } else {
                        None
                    };
                    if ui
                        .add_enabled(
                            edit_definition.is_some(),
                            menu_btn(
                                tr(edit_definition
                                    .map_or("Edit Definition", |(_, label)| label)),
                                "Ctrl+E",
                            ),
                        )
                        .clicked()
                    {
                        let (id, _) = edit_definition.unwrap();
                        if let Err(error) = self.begin_edit_definition(id) {
                            self.status = error;
                        }
                        ui.close();
                    }
                    ui.separator();
                    let properties_id = (self.doc.selected.len() == 1)
                        .then(|| *self.doc.selected.iter().next().unwrap())
                        .filter(|id| {
                            self.doc.objects().get(id - 1).is_some_and(|object| {
                                object.page == self.doc.active_page && !object.deleted
                            })
                        });
                    if ui
                        .add_enabled(properties_id.is_some(), egui::Button::new(tr("Properties…")))
                        .clicked()
                    {
                        self.dialogs.properties_dialog = properties_id;
                        self.dialogs.properties_draft_for = None;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(tr("Preferences…")).clicked() {
                        self.preferences_draft = self.preferences;
                        self.preferences_dialog = true;
                        ui.close();
                    }
                });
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
                                ("Spectrum", super::colorized::ColorModel::Spectrum),
                                ("Grayscale", super::colorized::ColorModel::Grayscale),
                                ("RGB (red, green, blue)", super::colorized::ColorModel::Rgb),
                                ("HSV (hue, saturation, brightness)", super::colorized::ColorModel::Hsv),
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
                                    self.doc.objects().get(id.saturating_sub(1)).map(|o| &o.kind),
                                    Some(Kind::SegmentMarker { .. } | Kind::SegmentArrow { .. })
                                )
                            })
                            .collect();
                        let angle_markers: Vec<usize> = marker_ids
                            .iter()
                            .copied()
                            .filter(|&id| {
                                matches!(
                                    self.doc.objects().get(id.saturating_sub(1)).map(|o| &o.kind),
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
                                .add_enabled(
                                    !angle_markers.is_empty(),
                                    egui::Button::new(tr(label)),
                                )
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
                                .is_some_and(|o| {
                                    o.kind.is_filled_region() && o.interior_order.is_some()
                                })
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
                        let is_smooth = self.ink.smoothing == super::ink::InkSmoothing::Smooth;
                        if ui
                            .selectable_label(!is_smooth, tr("Freehand Effect"))
                            .clicked()
                        {
                            self.ink.smoothing = super::ink::InkSmoothing::Freehand;
                            ui.close();
                        }
                        if ui
                            .selectable_label(is_smooth, tr("Smooth Curve"))
                            .clicked()
                        {
                            self.ink.smoothing = super::ink::InkSmoothing::Smooth;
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
                                self.ink.width = super::ink::InkWidth::new(px);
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
                            .add_enabled(
                                page_count > 0,
                                egui::Button::new(tr("Clear Ink Drawings")),
                            )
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
                        .add_enabled(!self.animations.is_empty(), egui::Button::new(tr("Increase Speed")))
                        .clicked()
                    {
                        self.animation_speed = (self.animation_speed * 2.).min(8.);
                        ui.close();
                    }
                    if ui
                        .add_enabled(!self.animations.is_empty(), egui::Button::new(tr("Decrease Speed")))
                        .clicked()
                    {
                        self.animation_speed = (self.animation_speed / 2.).max(0.125);
                        ui.close();
                    }
                    if ui
                        .add_enabled(!self.animations.is_empty() || !self.movements.is_empty(), egui::Button::new(tr("Stop Animation")))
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
                    if ui.button(tr(if self.show_toolbox { "Hide Toolbox" } else { "Show Toolbox" })).clicked() {
                        self.show_toolbox = !self.show_toolbox;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(tr("Fit Sketch")).clicked() {
                        self.fit();
                        ui.close();
                    }
                });
                ui.menu_button(tr("Construct"), |ui| {
                    if ui.button(tr("Point on Object")).clicked() {
                        self.point_on_object();
                        ui.close();
                    }
                    if ui.add(menu_btn(tr("Midpoint"), "Ctrl+M")).clicked() {
                        self.pair(2);
                        ui.close();
                    }
                    if ui
                        .add(menu_btn(tr("Intersection"), "Shift+Ctrl+I"))
                        .clicked()
                    {
                        self.intersection();
                        ui.close();
                    }
                    ui.separator();
                    if ui.add(menu_btn(tr("Segment"), "Ctrl+L")).clicked() {
                        self.pair(0);
                        ui.close();
                    }
                    if ui.button(tr("Ray")).clicked() {
                        self.pair(4);
                        ui.close();
                    }
                    if ui.button(tr("Line")).clicked() {
                        self.pair(3);
                        ui.close();
                    }
                    if ui.button(tr("Parallel Line")).clicked() {
                        self.derived_line(false);
                        ui.close();
                    }
                    if ui.button(tr("Perpendicular Line")).clicked() {
                        self.derived_line(true);
                        ui.close();
                    }
                    if ui.button(tr("Angle Bisector")).clicked() {
                        self.angle_bisector();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(tr("Circle by Center and Point")).clicked() {
                        self.pair(1);
                        ui.close();
                    }
                    if ui.button(tr("Circle by Center and Radius Segment")).clicked() {
                        self.circle_by_segment();
                        ui.close();
                    }
                    if ui.button(tr("Arc on Circle")).clicked() {
                        self.arc_on_circle();
                        ui.close();
                    }
                    if ui.button(tr("Arc through 3 Points")).clicked() {
                        self.three_point_arc();
                        ui.close();
                    }
                    if ui.button(tr("Arc by Center")).clicked() {
                        self.center_arc();
                        ui.close();
                    }
                    ui.separator();
                    if ui.add(menu_btn(tr("Polygon Interior"), "Ctrl+P")).clicked() {
                        self.polygon_interior();
                        ui.close();
                    }
                    if ui.button(tr("Circle Interior")).clicked() {
                        self.circle_interior();
                        ui.close();
                    }
                    if ui.button(tr("Sector Interior")).clicked() {
                        self.sector_boundary();
                        ui.close();
                    }
                    if ui.button(tr("Arc Segment Interior")).clicked() {
                        self.circular_segment_boundary();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(tr("Locus")).clicked() {
                        self.construct_locus();
                        ui.close();
                    }
                });
                ui.menu_button(tr("Transform"), |ui| {
                    if ui
                        .add(menu_btn(tr("Mark Center"), "Shift+Ctrl+F"))
                        .clicked()
                    {
                        self.mark_center_selected();
                        ui.close();
                    }
                    if ui.button(tr("Mark Mirror")).clicked() {
                        self.mark_mirror_selected();
                        ui.close();
                    }
                    if ui.button(tr("Mark Angle")).clicked() {
                        self.mark_angle_selected();
                        ui.close();
                    }
                    if ui.button(tr("Mark Ratio")).clicked() {
                        self.mark_ratio_selected();
                        ui.close();
                    }
                    if ui.button(tr("Mark Vector")).clicked() {
                        self.mark_vector_selected();
                        ui.close();
                    }
                    if ui.button(tr("Mark Distance")).clicked() {
                        self.mark_distance_selected();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(tr("Translate…")).clicked() {
                        self.translate_dialog = true;
                        ui.close();
                    }
                    if ui.button(tr("Rotate…")).clicked() {
                        self.rotate_dialog = true;
                        ui.close();
                    }
                    if ui.button(tr("Dilate by Ratio…")).clicked() {
                        self.dilate_dialog = true;
                        ui.close();
                    }
                    if ui.button(tr("Reflect across Line")).clicked() {
                        self.reflect_selected();
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(tr("Iterate…")).clicked() {
                        self.dialogs.iterate_dialog = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui
                        .add_enabled(
                            self.can_define_custom_transform(),
                            egui::Button::new(tr("Define Custom Transform…")),
                        )
                        .clicked()
                    {
                        self.begin_define_custom_transform();
                        ui.close();
                    }
                    let custom_transforms = self.doc.custom_transform_definitions().to_vec();
                    if ui
                        .add_enabled(
                            !custom_transforms.is_empty(),
                            egui::Button::new(tr("Edit Custom Transforms…")),
                        )
                        .clicked()
                    {
                        self.custom_transform_edit_selected = 0;
                        self.edit_custom_transforms_dialog = true;
                        ui.close();
                    }
                    if !custom_transforms.is_empty() {
                        ui.separator();
                    }
                    for (index, definition) in custom_transforms.into_iter().enumerate() {
                        let enabled = self.selection_order.len() == 1
                            && self
                                .doc
                                .custom_transform_carried(definition.seed(), definition.output())
                                .is_ok();
                        if ui
                            .add_enabled(enabled, egui::Button::new(definition.name()))
                            .clicked()
                        {
                            self.apply_custom_transform(index);
                            ui.close();
                        }
                    }
                });
                ui.menu_button(tr("Measure"), |ui| {
                    if ui.button(tr("Length")).clicked() {
                        self.measure_length();
                        ui.close();
                    }
                    if ui.button(tr("Distance")).clicked() {
                        self.measure_distance();
                        ui.close();
                    }
                    if ui.button(tr("Perimeter")).clicked() {
                        self.measure_perimeter();
                        ui.close();
                    }
                    if ui.button(tr("Circumference")).clicked() {
                        self.measure_shape(ShapeMeasure::Circumference);
                        ui.close();
                    }
                    if ui.button(tr("Angle")).clicked() {
                        self.measure_angle();
                        ui.close();
                    }
                    if ui.button(tr("Area")).clicked() {
                        self.measure_shape(ShapeMeasure::Area);
                        ui.close();
                    }
                    if ui.button(tr("Arc Angle")).clicked() {
                        self.measure_arc_angle();
                        ui.close();
                    }
                    if ui.button(tr("Arc Length")).clicked() {
                        self.measure_arc_length();
                        ui.close();
                    }
                    if ui.button(tr("Radius")).clicked() {
                        self.measure_shape(ShapeMeasure::Radius);
                        ui.close();
                    }
                    if ui.button(tr("Ratio")).clicked() {
                        self.measure_ratio();
                        ui.close();
                    }
                    if ui.button(tr("Value of Point")).clicked() {
                        self.measure_value_equation(false);
                        ui.close();
                    }
                    ui.separator();
                    for (label, kind) in [
                        ("Coordinates", CoordinateMeasureKind::Coordinates),
                        ("Abscissa (x)", CoordinateMeasureKind::Abscissa),
                        ("Ordinate (y)", CoordinateMeasureKind::Ordinate),
                        (
                            "Coordinate Distance",
                            CoordinateMeasureKind::CoordinateDistance,
                        ),
                    ] {
                        if ui.button(tr(label)).clicked() {
                            self.measure_coordinate(kind);
                            ui.close();
                        }
                    }
                    if ui.button(tr("Slope")).clicked() {
                        self.measure_slope();
                        ui.close();
                    }
                    if ui.button(tr("Equation")).clicked() {
                        self.measure_value_equation(true);
                        ui.close();
                    }
                    ui.separator();
                    ui.menu_button(tr("Decimal Places"), |ui| {
                        for precision in 0..=5 {
                            if ui.button(precision.to_string()).clicked() {
                                let ids = self.doc.selected.iter().copied().collect::<Vec<_>>();
                                match self.doc.set_numeric_precision(&ids, precision) {
                                    Ok(count) => self.status = format!("Updated precision for {count} numeric captions"),
                                    Err(error) => self.status = error,
                                }
                                ui.close();
                            }
                        }
                    });
                });
                ui.menu_button(tr("Number"), |ui| {
                    if ui
                        .add(menu_btn(tr("New Named Parameter…"), "Shift+Ctrl+P"))
                        .clicked()
                    {
                        self.dialogs.parameter_name_draft = "a".into();
                        self.dialogs.parameter_value_draft = "1".into();
                        self.dialogs.named_parameter_dialog = true;
                        ui.close();
                    }
                    if ui.button(tr("New Parameter (1.00)")).clicked() {
                        let anchor = if self.doc.objects().len() == 1 {
                            (10, 38)
                        } else {
                            (10, 5)
                        };
                        match self.doc.add_default_parameter(anchor) {
                            Ok(id) => self.status = format!("Created parameter {id}"),
                            Err(error) => self.status = error,
                        }
                        ui.close();
                    }
                    if ui.button(tr("Edit Selected Parameter…")).clicked() {
                        let selected = self.doc.selected.iter().copied().find(|&id| {
                            self.doc
                                .objects()
                                .get(id - 1)
                                .is_some_and(|object| matches!(object.kind, Kind::Parameter(_)))
                        });
                        if let Some(id) = selected {
                            if let Err(error) = self.begin_parameter_dialog(id) {
                                self.status = error;
                            }
                        } else {
                            self.status = "Select a parameter".into();
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui.add(menu_btn(tr("Calculate…"), "Alt+=")).clicked() {
                        self.dialogs.calculation_edit_id = None;
                        self.dialogs.calculation_draft = if self.doc.selected.len() >= 2 {
                            let ids = self.selection_order.iter().copied().filter(|id| self.doc.selected.contains(id)).collect::<Vec<_>>();
                            let argument = ids.iter().position(|id| self.doc.objects()[*id - 1].kind.numeric_unit().is_some())
                                .map(|index| format!("v{}", index+1)).unwrap_or_else(|| "2".into());
                            let calls = ids.iter().enumerate().filter(|(_, id)| matches!(self.doc.objects()[**id - 1].kind, Kind::FunctionDefinition(_) | Kind::ReferencedFunction(_, _) | Kind::DerivativeFunction(_, _)))
                                .map(|(index, _)| format!("f{}({argument})", index+1)).collect::<Vec<_>>();
                            if calls.is_empty() { "a + b".into() } else { calls.join(" + ") }
                        } else if self.doc.selected.len() == 1 {
                            match self.doc.selected.iter().next().and_then(|&id| self.doc.objects().get(id - 1)).map(|object| &object.kind) {
                                Some(Kind::FunctionDefinition(_) | Kind::ReferencedFunction(_, _) | Kind::DerivativeFunction(_, _)) => "f1(2)".into(),
                                Some(Kind::Parameter(group)) => {
                                    let source = *self.doc.selected.iter().next().unwrap();
                                    let name = self.doc.parameter_display_name(source).unwrap_or_else(|| "v1".into());
                                    if group.display_mode() == 0 { format!("({name})^2") } else { format!("{name}^2") }
                                },
                                Some(kind) if kind.numeric_unit() == Some(sketchpad_engine::table_records::NumericUnit::Degrees) => "v / 2".into(),
                                Some(Kind::AngleMeasurement(_,_,_) | Kind::ArcAngle(_)) => "v / 2".into(),
                                Some(Kind::ParameterCalculation(_, group)) if matches!(group.unit(),sketchpad_engine::table_records::NumericUnit::Length | sketchpad_engine::table_records::NumericUnit::Area) => "v * 2".into(),
                                Some(Kind::ParameterCalculation(_, _)) => "v + 1".into(),
                                Some(kind) if kind.is_distance_value() => "× 2".into(),
                                Some(kind) if kind.numeric_unit()==Some(sketchpad_engine::table_records::NumericUnit::Area) => "v * 2".into(),
                                Some(kind) if kind.numeric_unit().is_some() => "v + 1".into(),
                                _ => "2 + 3".into(),
                            }
                        } else { "2 + 3".into() };
                        self.dialogs.calculation_dialog = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(tr("Tabulate Selected Parameter")).clicked() {
                        let pair_selected = self.doc.selected.len() == 2
                            && ["t[1]", "t[2]"].iter().all(|name| {
                                self.doc.selected.iter().any(|id| {
                                    self.doc.objects().get(id - 1).is_some_and(|object| {
                                        matches!(&object.kind, Kind::Parameter(group) if group.name() == *name)
                                    })
                                })
                            });
                        let result =
                            if pair_selected {
                                self.doc.tabulate_default_pair((10, 71))
                            } else {
                                let source = self.doc.selected.iter().next().copied().unwrap_or(0);
                                let anchor = source
                                    .checked_sub(1)
                                    .and_then(|index| self.doc.objects().get(index))
                                    .and_then(|object| match &object.kind {
                                        Kind::Parameter(group) if group.name() != "t[1]" => {
                                            let bottom = group.bbox().1.1;
                                            bottom.checked_add(8).map(|y| (group.anchor().0, y))
                                        }
                                        _ => None,
                                    })
                                    .unwrap_or((10, 38));
                                self.doc.tabulate_default_parameter(source, anchor)
                            };
                        match result {
                            Ok(id) => self.status = format!("Created table {id}"),
                            Err(error) => self.status = error,
                        }
                        ui.close();
                    }
                    if ui.button(tr("Add Table Data")).clicked() {
                        let id = self.doc.selected.iter().next().copied().unwrap_or(0);
                        if let Err(error) = self.doc.change_table_rows(id, true) {
                            self.status = error;
                        }
                        ui.close();
                    }
                    if ui.button(tr("Remove Table Data")).clicked() {
                        let id = self.doc.selected.iter().next().copied().unwrap_or(0);
                        if let Err(error) = self.doc.change_table_rows(id, false) {
                            self.status = error;
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui.add(menu_btn(tr("New Function…"), "Ctrl+F")).clicked() {
                        self.begin_function_dialog(false, None);
                        ui.close();
                    }
                    ui.separator();
                    let selected_function = if self.doc.selected.len() == 1 {
                        self.doc.selected.iter().copied().next().filter(|&id| {
                            self.doc.objects().get(id - 1).is_some_and(|object| {
                                !object.deleted
                                    && matches!(
                                        object.kind,
                                        Kind::FunctionDefinition(_)
                                            | Kind::ReferencedFunction(_, _)
                                            | Kind::DerivativeFunction(_, _)
                                    )
                            })
                        })
                    } else {
                        None
                    };
                    if ui
                        .add_enabled(
                            selected_function.is_some(),
                            egui::Button::new(tr("Define Derivative Function")),
                        )
                        .clicked()
                    {
                        let source = selected_function.unwrap();
                        let uses_trigonometry = match &self.doc.objects()[source - 1].kind {
                            Kind::FunctionDefinition(expression)
                            | Kind::ReferencedFunction(_, expression)
                            | Kind::DerivativeFunction(_, expression) => {
                                expression.uses_trigonometry()
                            }
                            _ => false,
                        };
                        if uses_trigonometry && !self.doc.angle_unit_radians {
                            self.dialogs.derivative_angle_dialog = Some(source);
                        } else {
                            match self.doc.add_derivative_function(source) {
                                Ok(id) => {
                                    self.select_only(id);
                                    self.status = format!("Created derivative function {id}");
                                }
                                Err(error) => self.status = error,
                            }
                        }
                        ui.close();
                    }
                    let selected_picture = match self.selection_order.as_slice() {
                        [id]
                            if self.doc.objects().get(id - 1).is_some_and(|object| {
                                !object.deleted
                                    && object.page == self.doc.active_page
                                    && matches!(
                                        object.kind,
                                        Kind::Image {
                                            placement: ImagePlacement::Independent(_),
                                            ..
                                        }
                                    )
                            }) => Some(*id),
                        _ => None,
                    };
                    if ui
                        .add_enabled(
                            selected_picture.is_some(),
                            egui::Button::new(tr("Define Function from Picture")),
                        )
                        .clicked()
                    {
                        match self
                            .doc
                            .add_picture_function(selected_picture.unwrap(), self.center)
                        {
                            Ok(id) => {
                                self.select_only(id);
                                self.status = format!("Created picture function {id}");
                            }
                            Err(error) => self.status = error,
                        }
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(tr("Live Caption from Selection")).clicked() {
                        self.add_selected_referenced_caption();
                        ui.close();
                    }
                    if ui.button(tr("Attach Selected Value to Point")).clicked() {
                        self.attach_numeric_label_selected();
                        ui.close();
                    }
                });
                ui.menu_button(tr("Graph"), |ui| {
                    if ui.button(self.define_coordinate_system_label()).clicked() {
                        self.define_coordinate_system();
                        ui.close();
                    }
                    if ui.button(tr("Mark Coordinate System")).clicked() {
                        self.mark_coordinate_system();
                        ui.close();
                    }
                    ui.add_enabled_ui(self.doc.active_coordinate_system().is_some(), |ui| {
                        ui.menu_button(tr("Grid Form"), |ui| {
                            for (form, label) in [
                                (GridForm::Polar, "Polar"),
                                (GridForm::Square, "Square"),
                                (GridForm::Rectangular, "Rectangular"),
                            ] {
                                if ui
                                    .selectable_label(
                                        self.doc.grid_form[self.doc.active_page] == form,
                                        tr(label),
                                    )
                                    .clicked()
                                {
                                    if let Err(error) = self.doc.set_grid_form(form) {
                                        self.status = error;
                                    }
                                    ui.close();
                                }
                            }
                            ui.separator();
                            let trigonometric = self.doc.axis_trigonometric();
                            if ui
                                .selectable_label(trigonometric, tr("Trigonometric X Axis"))
                                .clicked()
                            {
                                if let Err(error) = self.doc.set_axis_trigonometric(!trigonometric)
                                {
                                    self.status = error;
                                }
                                ui.close();
                            }
                        });
                    });
                    ui.separator();
                    let mut visible = self.doc.grid_enabled();
                    if ui
                        .add_enabled(
                            self.doc.active_coordinate_system().is_some(),
                            egui::Checkbox::new(&mut visible, tr("Show Grid")),
                        )
                        .changed()
                    {
                        self.doc.set_grid_visible(visible);
                        ui.close();
                    }
                    let mut dotted = self.doc.grid_dotted[self.doc.active_page];
                    if ui
                        .add_enabled(
                            self.doc.active_coordinate_system().is_some(),
                            egui::Checkbox::new(&mut dotted, tr("Dotted Grid")),
                        )
                        .changed()
                    {
                        self.doc.set_grid_dotted(dotted);
                        ui.close();
                    }
                    let mut snap = self.doc.snap_points[self.doc.active_page];
                    if ui
                        .add_enabled(
                            self.doc.active_coordinate_system().is_some(),
                            egui::Checkbox::new(&mut snap, tr("Snap Points")),
                        )
                        .changed()
                    {
                        self.doc.set_snap_points(snap);
                        ui.close();
                    }
                    ui.separator();
                    let path = self.doc.selected.iter().copied()
                        .find(|&id| self.doc.can_plot_value_on_path(id));
                    if ui
                        .button(tr(if path.is_some() {
                            "Plot Value on Path"
                        } else {
                            "Plot Value on Axis"
                        }))
                        .clicked()
                    {
                        let source = self.doc.selected.iter().copied()
                            .find(|&id| self.doc.is_plot_value_source(id));
                        self.status = match source {
                            Some(source) => match self.doc.plot_parameter_on_path(source, path) {
                                Ok(id) => format!("Plotted path value {id}"),
                                Err(error) => error,
                            },
                            None => {
                                self.dialogs.plot_axis_dialog = Some(path);
                                self.dialogs.plot_axis_draft =
                                    match path.map(|id| &self.doc.objects()[id - 1].kind) {
                                        Some(Kind::Segment(_, _) | Kind::ThreePointArc(..) | Kind::ArcOnCircle(..) | Kind::CenterArc(..)) => "0.5",
                                        Some(kind) if super::is_circle_construction_host(kind) => "0.25",
                                        _ => "1",
                                    }
                                    .into();
                                String::new()
                            }
                        };
                        ui.close();
                    }
                    if ui.button(tr("Plot Points as (x, y)")).clicked() {
                        self.dialogs.plot_points_dialog = Some(PlotPointsMode::Cartesian);
                        self.dialogs.plot_points_first_draft = "1".into();
                        self.dialogs.plot_points_second_draft = "1".into();
                        ui.close();
                    }
                    if ui.button(tr("Plot Points as (r, θ)")).clicked() {
                        self.dialogs.plot_points_dialog = Some(PlotPointsMode::Polar);
                        self.dialogs.plot_points_first_draft = "1".into();
                        self.dialogs.plot_points_second_draft = "1".into();
                        ui.close();
                    }
                    if ui.button(tr("Plot Table Data")).clicked() {
                        let table = self.doc.selected.iter().next().copied().unwrap_or(0);
                        self.dialogs.plot_table_dialog = Some(table);
                        self.dialogs.plot_table_mode = PlotPointsMode::Cartesian;
                        ui.close();
                    }
                    ui.separator();
                    let selected_function = self.doc.selected.iter().copied().find(|&id| {
                        self.doc.objects().get(id - 1).is_some_and(|o| {
                            !o.deleted
                                && matches!(
                                    o.kind,
                                    Kind::FunctionDefinition(_) | Kind::ReferencedFunction(_, _) | Kind::DerivativeFunction(_, _)
                                )
                        })
                    });
                    if ui
                        .add(menu_btn(
                            tr(if selected_function.is_some() {
                                "Plot Function"
                            } else {
                                "Plot New Function…"
                            }),
                            "Ctrl+G",
                        ))
                        .clicked()
                    {
                        if let Some(definition) = selected_function {
                            match self.doc.plot_function(definition, self.center) {
                                Ok(id) => {
                                    self.select_only(id);
                                    self.status = format!("Plotted function {id}");
                                }
                                Err(error) => self.status = error,
                            }
                        } else {
                            self.begin_function_dialog(true, None);
                        }
                        ui.close();
                    }
                    if ui.button(tr("Plot Parametric Curve…")).clicked() {
                        let functions = self
                            .doc
                            .objects()
                            .iter()
                            .filter(|object| {
                                object.page == self.doc.active_page
                                    && !object.deleted
                                    && matches!(
                                        object.kind,
                                        Kind::FunctionDefinition(_) | Kind::ReferencedFunction(_, _) | Kind::DerivativeFunction(_, _)
                                    )
                            })
                            .map(|object| object.id)
                            .collect::<Vec<_>>();
                        if functions.len() < 2 {
                            self.status = "Define two functions before plotting a parametric curve".into();
                        } else {
                            let mut chosen = self
                                .selection_order
                                .iter()
                                .copied()
                                .filter(|id| functions.contains(id))
                                .collect::<Vec<_>>();
                            for id in functions {
                                if !chosen.contains(&id) {
                                    chosen.push(id);
                                }
                            }
                            self.dialogs.parametric_x = chosen[0];
                            self.dialogs.parametric_y = chosen[1];
                            self.dialogs.parametric_mode = PlotPointsMode::Cartesian;
                            self.dialogs.parametric_min_draft = "0".into();
                            self.dialogs.parametric_max_draft = "1".into();
                            self.dialogs.parametric_dialog = true;
                        }
                        ui.close();
                    }
                });
                self.window_menu_ui(ui);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, FullOutput, PointerButton, Pos2};
    use sketchpad_engine::document::Point;

    fn text_center(output: &FullOutput, label: &str) -> Pos2 {
        output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) if text.galley.text() == label => {
                    Some(text.galley.rect.translate(text.pos.to_vec2()).center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("Missing menu item: {label}"))
    }

    fn frame(editor: &mut Editor, ctx: &egui::Context, events: Vec<Event>) -> FullOutput {
        let mut output = ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| editor.menu_ui(ui),
        );
        // This test exercises input and layout without a renderer.
        output.textures_delta.clear();
        output
    }

    fn click(editor: &mut Editor, ctx: &egui::Context, pos: Pos2) -> FullOutput {
        for pressed in [true, false] {
            frame(
                editor,
                ctx,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        frame(editor, ctx, vec![])
    }

    #[test]
    fn edit_menu_opens_with_zero_one_or_multiple_selected_objects() {
        for count in 0..=3 {
            let mut editor = Editor::new(Document::new());
            for index in 0..count {
                let id = editor.doc.add(Kind::Free(Point {
                    x: index as f64,
                    y: 0.,
                }));
                editor.doc.selected.insert(id);
                editor.selection_order.push(id);
            }
            let ctx = egui::Context::default();
            let output = frame(&mut editor, &ctx, vec![]);
            let output = click(&mut editor, &ctx, text_center(&output, "Edit"));
            let merge = text_center(&output, "Merge Points");
            text_center(&output, "Preferences…");
            click(&mut editor, &ctx, merge);
            if count == 2 {
                assert!(editor.doc.objects()[0].deleted);
                assert_eq!(editor.selection_order, vec![2]);
            } else {
                assert_eq!(editor.doc.selected.len(), count);
                assert!(editor.doc.objects().iter().all(|object| !object.deleted));
            }
        }
    }
    #[test]
    fn menus_switch_language_without_editing_the_document() {
        let mut editor = Editor::new(Document::new());
        let ctx = egui::Context::default();
        let original = editor.doc.encode().unwrap();
        for (language, labels, open_label) in [
            (
                super::super::i18n::Language::English,
                [
                    "File",
                    "Edit",
                    "Display",
                    "Construct",
                    "Transform",
                    "Measure",
                    "Number",
                    "Graph",
                    "Window",
                    "Help",
                ],
                "Open…",
            ),
            (
                super::super::i18n::Language::Chinese,
                [
                    "文件", "编辑", "显示", "构造", "变换", "度量", "数值", "绘图", "窗口", "帮助",
                ],
                "打开…",
            ),
        ] {
            editor.language = language;
            let output = frame(&mut editor, &ctx, vec![]);
            let positions: Vec<_> = labels
                .iter()
                .map(|label| text_center(&output, label))
                .collect();
            assert!(positions.windows(2).all(|pair| pair[0].x < pair[1].x));
            let output = click(&mut editor, &ctx, positions[0]);
            text_center(&output, open_label);
            click(&mut editor, &ctx, egui::pos2(1000., 500.));
            assert_eq!(editor.doc.encode().unwrap(), original);
            assert!(!editor.doc.dirty);
        }
        super::super::i18n::Language::English.activate();
    }

    #[test]
    fn gsp5_tools_polygon_marker_ray_line_info_and_select_all_roundtrip() {
        let mut editor = Editor::new(Document::new());
        let vp = crate::render::Viewport {
            rect: egui::Rect::from_min_size(egui::pos2(0., 0.), egui::vec2(800., 600.)),
            scale: 1.,
            center: sketchpad_engine::document::Point { x: 400., y: 300. },
        };

        // Ray & Line tools
        editor.tool = super::super::Tool::Ray;
        editor.click(&vp, egui::pos2(100., 100.), false);
        editor.click(&vp, egui::pos2(200., 100.), false);
        assert!(
            editor
                .doc
                .objects()
                .iter()
                .any(|o| matches!(o.kind, Kind::Ray(..)))
        );

        editor.tool = super::super::Tool::Line;
        editor.click(&vp, egui::pos2(100., 160.), false);
        editor.click(&vp, egui::pos2(220., 160.), false);
        assert!(
            editor
                .doc
                .objects()
                .iter()
                .any(|o| matches!(o.kind, Kind::Line(..)))
        );

        // Polygon tool (interior + 3 edges)
        editor.tool = super::super::Tool::Polygon(super::super::PolygonToolMode::InteriorAndEdges);
        editor.click(&vp, egui::pos2(300., 220.), false);
        editor.click(&vp, egui::pos2(420., 220.), false);
        editor.click(&vp, egui::pos2(360., 320.), false);
        editor.click(&vp, egui::pos2(300., 220.), false); // close by clicking 1st vertex
        assert_eq!(
            editor
                .doc
                .objects()
                .iter()
                .filter(|o| matches!(o.kind, Kind::Polygon(_)))
                .count(),
            1
        );
        assert_eq!(
            editor
                .doc
                .objects()
                .iter()
                .filter(|o| matches!(o.kind, Kind::Segment(..)))
                .count(),
            3
        );

        // Marker tool: click edge midpoint to add tick mark, click again to cycle
        editor.tool = super::super::Tool::Marker;
        editor.click(&vp, egui::pos2(360., 220.), false);
        let tick_id = *editor.doc.selected.iter().next().unwrap();
        assert!(matches!(
            editor.doc.objects()[tick_id - 1].kind,
            Kind::SegmentMarker { count: 1, .. }
        ));
        editor.click(&vp, egui::pos2(360., 220.), false);
        assert!(matches!(
            editor.doc.objects()[tick_id - 1].kind,
            Kind::SegmentMarker { count: 2, .. }
        ));

        // Context-aware Select All for Segments
        editor.tool = super::super::Tool::Segment;
        editor.select_all_matching_tool();
        assert_eq!(editor.doc.selected.len(), 3);

        // Info tool opens inspector on clicked object
        editor.show_inspector = false;
        editor.tool = super::super::Tool::Info;
        editor.click(&vp, egui::pos2(300., 220.), false);
        assert!(editor.show_inspector);
        assert_eq!(editor.doc.selected.len(), 1);

        // Auto-label + reset sequence
        editor.auto_label_selected();
        assert_eq!(editor.next_label_index, 1);
        editor.reset_next_label();
        assert_eq!(editor.next_label_index, 0);

        editor.doc.verify_roundtrip().unwrap();
    }
}
