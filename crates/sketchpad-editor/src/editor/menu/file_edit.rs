use super::menu_btn;
use crate::editor::i18n::tr;
use crate::editor::{
    Editor, LinkButtonDraft, MovementButtonDraft, OutputAction, PendingAction,
    PresentationButtonDraft, ScrollButtonDraft,
};
use sketchpad_engine::action_records::{MovementSpeed, PresentationMode, ScrollPlacement};
use sketchpad_engine::document::{Document, ImagePlacement, Kind};

impl Editor {
    pub(super) fn file_menu_ui(&mut self, ui: &mut egui::Ui) {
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
    }

    pub(super) fn edit_menu_ui(&mut self, ui: &mut egui::Ui) {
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
                        self.doc
                            .can_add_hide_show_button_for_targets(&targets)
                            .is_ok(),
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
                    .add_enabled(animation_ready, egui::Button::new(tr("Animation")))
                    .clicked()
                {
                    self.animation_button_dialog = animation_draft;
                    ui.close();
                }
                let movement_pairs = self
                    .selection_order
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| (pair[0], pair[1]))
                    .collect::<Vec<_>>();
                let movement_enabled = self.selection_order.len().is_multiple_of(2)
                    && self
                        .doc
                        .can_add_movement_button_for_pairs(&movement_pairs)
                        .is_ok();
                if ui
                    .add_enabled(movement_enabled, egui::Button::new(tr("Movement")))
                    .clicked()
                {
                    self.movement_button_dialog = Some(MovementButtonDraft {
                        pairs: movement_pairs,
                        speed: MovementSpeed::Medium,
                        follow: true,
                    });
                    ui.close();
                }
                let presentation_targets = self
                    .selection_order
                    .iter()
                    .copied()
                    .filter(|id| {
                        self.doc.objects().get(id - 1).is_some_and(|object| {
                            object.visible
                                && !object.deleted
                                && object.page == self.doc.active_page
                                && object.kind.is_action_button()
                        })
                    })
                    .collect::<Vec<_>>();
                if ui
                    .add_enabled(
                        presentation_targets.len() == self.selection_order.len()
                            && self
                                .doc
                                .can_add_presentation_button_for_targets(&presentation_targets)
                                .is_ok(),
                        egui::Button::new(tr("Presentation")),
                    )
                    .clicked()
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
                if ui
                    .add_enabled(
                        (!self.doc.partial_view && self.doc.page_count == 1)
                            || (self.doc.page_count > 1
                                && !self
                                    .doc
                                    .objects()
                                    .iter()
                                    .any(|object| matches!(object.kind, Kind::Unsupported(_)))),
                        egui::Button::new(tr("Link…")),
                    )
                    .clicked()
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
                if ui
                    .add_enabled(scroll_target.is_some(), egui::Button::new(tr("Scroll")))
                    .clicked()
                {
                    self.scroll_button_dialog = Some(ScrollButtonDraft {
                        target: scroll_target.unwrap(),
                        placement: ScrollPlacement::UpperLeft,
                    });
                    ui.close();
                }
            });
            let select_all_label = match self.tool {
                crate::editor::Tool::Point => "Select All Points",
                crate::editor::Tool::Segment => "Select All Segments",
                crate::editor::Tool::Ray => "Select All Rays",
                crate::editor::Tool::Line => "Select All Lines",
                crate::editor::Tool::Circle => "Select All Circles",
                crate::editor::Tool::Polygon(_) => "Select All Polygons",
                crate::editor::Tool::Text => "Select All Text",
                crate::editor::Tool::Marker => "Select All Markers",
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
                .add_enabled(
                    merge_points.is_some(),
                    egui::Button::new(tr("Merge Points")),
                )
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
                        self.status = format!("Merged point {point_id} onto path {host_id}");
                    }
                    Err(error) => self.status = error,
                }
                ui.close();
            }
            let edit_definition = if self.doc.selected.len() == 1 {
                let id = *self.doc.selected.iter().next().unwrap();
                self.doc
                    .objects()
                    .get(id - 1)
                    .and_then(|object| {
                        (object.page == self.doc.active_page && !object.deleted)
                            .then_some(&object.kind)
                    })
                    .and_then(|kind| match kind {
                        Kind::FunctionDefinition(_) | Kind::ReferencedFunction(_, _) => {
                            Some((id, "Edit Function"))
                        }
                        Kind::Parameter(_) => Some((id, "Edit Parameter")),
                        Kind::Calculation(_)
                        | Kind::ParameterCalculation(..)
                        | Kind::MeasuredCalculation(..)
                        | Kind::LengthPairCalculation(..) => Some((id, "Edit Calculation")),
                        _ => None,
                    })
            } else {
                None
            };
            if ui
                .add_enabled(
                    edit_definition.is_some(),
                    menu_btn(
                        tr(edit_definition.map_or("Edit Definition", |(_, label)| label)),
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
                .add_enabled(
                    properties_id.is_some(),
                    egui::Button::new(tr("Properties…")),
                )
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
    }
}
