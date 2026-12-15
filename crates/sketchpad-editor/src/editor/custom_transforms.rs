use super::Editor;
use super::i18n::tr;

impl Editor {
    pub(super) fn can_define_custom_transform(&self) -> bool {
        let [seed, output] = self.selection_order.as_slice() else {
            return false;
        };
        self.doc.custom_transform_carried(*seed, *output).is_ok()
    }

    pub(super) fn begin_define_custom_transform(&mut self) {
        let [seed, output] = self.selection_order.as_slice() else {
            self.status = "Select a pre-image point followed by its dependent image point".into();
            return;
        };
        if let Err(error) = self.doc.custom_transform_carried(*seed, *output) {
            self.status = error;
            return;
        }
        self.define_custom_transform_dialog = Some((*seed, *output));
        self.custom_transform_name_draft = format!(
            "Custom Transform {}",
            self.doc.custom_transform_definitions().len() + 1
        );
    }

    pub(super) fn apply_custom_transform(&mut self, index: usize) {
        let Some(definition) = self.doc.custom_transform_definitions().get(index).cloned() else {
            self.status = "Custom transform is unavailable".into();
            return;
        };
        let [replacement] = self.selection_order.as_slice() else {
            self.status = "Select one point to transform".into();
            return;
        };
        let replacement = *replacement;
        if self.doc.position(replacement).is_none()
            || self
                .doc
                .objects()
                .get(replacement.saturating_sub(1))
                .is_none_or(|object| object.deleted || object.page != self.doc.active_page)
        {
            self.status = "Select one point to transform".into();
            return;
        }
        let carried = match self
            .doc
            .custom_transform_carried(definition.seed(), definition.output())
        {
            Ok(carried) => carried,
            Err(error) => {
                self.status = format!("{} is unavailable: {error}", definition.name());
                return;
            }
        };
        match self.doc.add_mapped_element(
            definition.output(),
            definition.seed(),
            replacement,
            &carried,
        ) {
            Ok(id) => {
                self.select_only(id);
                self.status = format!("Applied {} to point {replacement}", definition.name());
            }
            Err(error) => self.status = error,
        }
    }

    pub(super) fn custom_transform_dialogs_ui(&mut self, root: &mut egui::Ui) {
        if let Some((seed, output)) = self.define_custom_transform_dialog {
            let mut create = false;
            let mut cancel = false;
            egui::Modal::new(egui::Id::unique("define_custom_transform")).show(root.ctx(), |ui| {
                ui.heading(tr("Define Custom Transform"));
                ui.label(tr(format!("Point {seed} maps to point {output}")));
                ui.horizontal(|ui| {
                    ui.label(tr("Name"));
                    ui.text_edit_singleline(&mut self.custom_transform_name_draft);
                });
                ui.horizontal(|ui| {
                    create = ui
                        .add_enabled(
                            !self.custom_transform_name_draft.trim().is_empty(),
                            egui::Button::new(tr("Define")),
                        )
                        .clicked();
                    cancel = ui.button(tr("Cancel")).clicked();
                });
            });
            if create {
                let name = self.custom_transform_name_draft.trim().to_owned();
                match self.doc.define_custom_transform(&name, seed, output) {
                    Ok(_) => {
                        self.define_custom_transform_dialog = None;
                        self.status = format!("Defined {name}");
                    }
                    Err(error) => self.status = error,
                }
            } else if cancel {
                self.define_custom_transform_dialog = None;
            }
        }

        if self.edit_custom_transforms_dialog {
            let mut close = false;
            let mut move_up = false;
            let mut move_down = false;
            let mut remove = false;
            let mut rename = None;
            let definitions = self.doc.custom_transform_definitions().to_vec();
            let count = definitions.len();
            self.custom_transform_edit_selected = self
                .custom_transform_edit_selected
                .min(count.saturating_sub(1));
            let selected = self.custom_transform_edit_selected;
            egui::Modal::new(egui::Id::unique("edit_custom_transforms")).show(root.ctx(), |ui| {
                ui.heading(tr("Edit Custom Transforms"));
                if count == 0 {
                    ui.label(tr("No custom transforms are defined."));
                } else {
                    for (index, definition) in definitions.iter().enumerate() {
                        let valid = self
                            .doc
                            .custom_transform_carried(definition.seed(), definition.output())
                            .is_ok();
                        let label = if valid {
                            definition.name().to_owned()
                        } else {
                            format!("{} (unavailable)", definition.name())
                        };
                        if ui.selectable_label(index == selected, label).clicked() {
                            self.custom_transform_edit_selected = index;
                        }
                    }
                    let selected = self.custom_transform_edit_selected;
                    let definition = &definitions[selected];
                    ui.separator();
                    ui.label(tr(format!(
                        "Point {} maps to point {}",
                        definition.seed(),
                        definition.output()
                    )));
                    let mut name = definition.name().to_owned();
                    if ui.text_edit_singleline(&mut name).changed() && !name.trim().is_empty() {
                        rename = Some(name);
                    }
                    ui.horizontal(|ui| {
                        move_up = ui
                            .add_enabled(selected > 0, egui::Button::new(tr("Move Up")))
                            .clicked();
                        move_down = ui
                            .add_enabled(selected + 1 < count, egui::Button::new(tr("Move Down")))
                            .clicked();
                        remove = ui.button(tr("Remove")).clicked();
                    });
                }
                close = ui.button(tr("Close")).clicked();
            });
            let selected = self.custom_transform_edit_selected;
            if let Some(name) = rename
                && let Err(error) = self.doc.rename_custom_transform(selected, &name)
            {
                self.status = error;
            }
            if move_up {
                match self.doc.swap_custom_transforms(selected, selected - 1) {
                    Ok(()) => self.custom_transform_edit_selected -= 1,
                    Err(error) => self.status = error,
                }
            } else if move_down {
                match self.doc.swap_custom_transforms(selected, selected + 1) {
                    Ok(()) => self.custom_transform_edit_selected += 1,
                    Err(error) => self.status = error,
                }
            } else if remove {
                match self.doc.remove_custom_transform(selected) {
                    Ok(removed) => {
                        let remaining = self.doc.custom_transform_definitions().len();
                        self.custom_transform_edit_selected =
                            selected.min(remaining.saturating_sub(1));
                        self.status = format!("Removed {}", removed.name());
                    }
                    Err(error) => self.status = error,
                }
            }
            if close {
                self.edit_custom_transforms_dialog = false;
            }
        }
    }
}
