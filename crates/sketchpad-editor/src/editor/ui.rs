use super::Editor;
use crate::render::Viewport;

impl Editor {
    pub(super) fn ui(&mut self, root: &mut egui::Ui) -> Viewport {
        self.language.activate();
        if self.pending_action.is_none() {
            if root.input_mut(|input| {
                input.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::S,
                )
            }) {
                self.save(true);
            } else if root
                .input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::S))
            {
                self.save(false);
            }
        }
        if !root.ctx().egui_wants_keyboard_input() && self.pending_action.is_none() {
            if root.input(|input| input.key_pressed(egui::Key::Escape)) {
                self.stop_all_sounds();
                self.pending = None;
                self.polygon_vertices.clear();
                self.marker_angle_points.clear();
                self.arrow_drag_anchor = None;
                self.toolbox.open_flyout = None;
                self.ink.cancel_active();
                if matches!(self.tool, super::Tool::Custom(_)) {
                    self.cancel_custom_tool();
                }
            }
            if root.input(|input| input.key_pressed(egui::Key::Enter))
                && matches!(self.tool, super::Tool::Polygon(_))
                && !self.polygon_vertices.is_empty()
            {
                self.finish_polygon_tool();
            }
            if root.input_mut(|input| {
                input.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::Z,
                ) || input.consume_key(egui::Modifiers::COMMAND, egui::Key::Y)
                    || input.consume_key(egui::Modifiers::COMMAND, egui::Key::R)
            }) {
                if self.doc.redo_len() > 0 {
                    self.apply_history(true);
                }
            } else if root
                .input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::Z))
                && self.doc.undo_len() > 0
            {
                self.apply_history(false);
            }
            if root.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::N)) {
                if self.doc.dirty {
                    self.pending_action = Some(super::PendingAction::New);
                } else {
                    self.replace_document(sketchpad_engine::document::Document::new());
                }
            }
            if root.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::Q)) {
                if self.doc.dirty {
                    self.pending_action = Some(super::PendingAction::Quit);
                } else {
                    self.exit_requested = true;
                }
            }
            if root.input_mut(|input| {
                input.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::D,
                )
            }) {
                self.document_options_page = self.doc.active_page;
                self.page_name_draft = self.doc.page_names[self.doc.active_page]
                    .clone()
                    .unwrap_or_default();
                self.document_options_dialog = true;
            }
            if root.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::A)) {
                self.select_all_matching_tool();
            }
            if root.input_mut(|input| {
                input.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::T,
                )
            }) {
                self.show_text_palette = !self.show_text_palette;
            }
            if root.input_mut(|input| {
                input.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::H,
                )
            }) {
                self.doc.show_all_hidden();
            } else if root
                .input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::H))
            {
                self.doc.set_selected_visibility(false);
                self.selection_order
                    .retain(|id| self.doc.selected.contains(id));
            }
            if root.input_mut(|input| {
                input.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::E,
                )
            }) {
                self.trace_marks.clear();
                self.status = "Erased traces".into();
            }
            if root.input_mut(|input| {
                input.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::I,
                )
            }) {
                self.intersection();
            }
            if root.input_mut(|input| {
                input.consume_key(
                    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                    egui::Key::P,
                )
            }) {
                self.dialogs.parameter_name_draft = "a".into();
                self.dialogs.parameter_value_draft = "1".into();
                self.dialogs.named_parameter_dialog = true;
            } else if root
                .input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::P))
            {
                self.polygon_interior();
            }
            if root.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
                self.begin_function_dialog(false, None);
            }
            if root.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::G)) {
                self.begin_function_dialog(true, None);
            }
            if root.input_mut(|input| input.consume_key(egui::Modifiers::ALT, egui::Key::Equals)) {
                self.dialogs.calculation_edit_id = None;
                self.dialogs.numeric_dialog_error = None;
                self.dialogs.calculation_dialog = true;
            }
            if root.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::L)) {
                self.pair(0);
            }
            if root.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::M)) {
                self.pair(2);
            }
            if root.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::C)) {
                self.copy_selected();
            }
            if root.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::X)) {
                self.cut_selected();
            }
            if root.input_mut(|input| input.consume_key(egui::Modifiers::COMMAND, egui::Key::V)) {
                self.paste();
            }
            let adjustment = root.input(|input| {
                if input.key_pressed(egui::Key::Plus) {
                    Some(1)
                } else if input.key_pressed(egui::Key::Minus) {
                    Some(-1)
                } else {
                    None
                }
            });
            if let Some(direction) = adjustment {
                let parameter = self.doc.selected.iter().find_map(|&id| {
                    let object = self.doc.objects().get(id.checked_sub(1)?)?;
                    let sketchpad_engine::document::Kind::Parameter(group) = &object.kind else {
                        return None;
                    };
                    Some((id, group.value(), group.animation_settings().keyboard_step))
                });
                if let Some((id, value, step)) = parameter {
                    match self
                        .doc
                        .set_parameter_value(id, value + f64::from(direction) * step)
                    {
                        Ok(()) => self.status = format!("Adjusted parameter {id}"),
                        Err(error) => self.status = error,
                    }
                } else if let Ok(count) = self.doc.adjust_selected_iteration_depth(direction) {
                    self.status = format!("Adjusted depth on {count} iteration(s)");
                } else if let Ok(count) = self.doc.adjust_selected_resolution(direction > 0) {
                    self.status = format!("Adjusted resolution on {count} object(s)");
                }
            }
        }
        if root.input(|input| {
            input.key_pressed(egui::Key::Delete) || input.key_pressed(egui::Key::Backspace)
        }) && !root.ctx().egui_wants_keyboard_input()
            && self.pending_action.is_none()
        {
            self.clear_selected();
        }
        self.menu_ui(root);
        // Bottom docked bars (status -> text palette -> symbol bar) span full
        // window width beneath the left toolbox, matching GSP5's CFormatBar layout.
        self.status_ui(root);
        self.text_palette_ui(root);
        self.symbol_palette_ui(root);
        self.tool_strip_ui(root);
        self.page_tabs_ui(root);
        self.motion_controller_ui(root);
        self.script_view_ui(root);
        self.tools_ui(root);
        self.about_ui(root);
        let rect = self.canvas_ui(root);
        self.document_dialogs_ui(root);
        self.preferences_dialog_ui(root);
        self.action_dialogs_ui(root);
        self.calculation_dialogs_ui(root);
        self.properties_dialog_ui(root);
        self.function_dialogs_ui(root);
        self.plot_dialogs_ui(root);
        self.transform_dialogs_ui(root);
        self.custom_transform_dialogs_ui(root);
        self.custom_tool_dialog_ui(root);
        let viewport = Viewport {
            rect,
            scale: self.scale,
            center: self.center,
        };
        self.print_dialogs_ui(root, &viewport);
        if let Some(action) = self.pending_output.take() {
            self.output_page(&viewport, action);
        }
        viewport
    }
}
