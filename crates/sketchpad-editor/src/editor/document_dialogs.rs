use super::Editor;
use super::i18n::tr;
use sketchpad_engine::document::Kind;

impl Editor {
    pub(super) fn document_dialogs_ui(&mut self, root: &mut egui::Ui) {
        if self.document_options_dialog {
            let mut add_page = false;
            let mut copy_page = false;
            let mut rename_page = false;
            let mut remove_page = false;
            let mut move_up = false;
            let mut move_down = false;
            let mut close = false;
            let mut selected_page = self.document_options_page;
            egui::Modal::new(egui::Id::unique("document_options")).show(root.ctx(), |ui| {
                ui.set_min_width(360.);
                ui.heading(tr("Document Options"));
                ui.add_space(4.);
                ui.horizontal_top(|ui| {
                    // Left column: Page Name + scrollable page list (matching gsp5_doc_opts.png).
                    ui.vertical(|ui| {
                        ui.set_min_width(210.);
                        ui.label(tr("Name"));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.page_name_draft)
                                .desired_width(200.),
                        );
                        ui.add_space(4.);
                        egui::Frame::NONE
                            .fill(egui::Color32::WHITE)
                            .stroke(egui::Stroke::new(1., egui::Color32::from_gray(165)))
                            .inner_margin(egui::Margin::same(4))
                            .show(ui, |ui| {
                                ui.set_min_width(196.);
                                ui.set_min_height(140.);
                                egui::ScrollArea::vertical()
                                    .max_height(160.)
                                    .show(ui, |ui| {
                                        for (page, page_name) in self
                                            .doc
                                            .page_names
                                            .iter()
                                            .enumerate()
                                            .take(self.doc.page_count)
                                        {
                                            let label = page_name.as_ref().map_or_else(
                                                || format!("Page {}", page + 1),
                                                |name| format!("Page {}: {name}", page + 1),
                                            );
                                            ui.selectable_value(
                                                &mut selected_page,
                                                page,
                                                tr(label),
                                            );
                                        }
                                    });
                            });
                        ui.weak(tr("Leave the name empty to use the page number."));
                    });
                    ui.add_space(8.);
                    // Right column: Page action buttons + OK/Close.
                    ui.vertical(|ui| {
                        let bw = egui::vec2(126., 24.);
                        rename_page = ui
                            .add_sized(bw, egui::Button::new(tr("Rename Page")))
                            .clicked();
                        add_page = ui
                            .add_sized(bw, egui::Button::new(tr("Add Blank Page")))
                            .clicked();
                        copy_page = ui
                            .add_sized(bw, egui::Button::new(tr("Copy Selected Page")))
                            .clicked();
                        remove_page = ui
                            .add_enabled(
                                self.doc.page_count > 1,
                                egui::Button::new(tr("Remove Page…")).min_size(bw),
                            )
                            .clicked();
                        ui.add_space(4.);
                        move_up = ui
                            .add_enabled(
                                selected_page > 0,
                                egui::Button::new(tr("Move Up")).min_size(bw),
                            )
                            .clicked();
                        move_down = ui
                            .add_enabled(
                                selected_page + 1 < self.doc.page_count,
                                egui::Button::new(tr("Move Down")).min_size(bw),
                            )
                            .clicked();
                        ui.add_space(10.);
                        close = ui.add_sized(bw, egui::Button::new(tr("OK"))).clicked()
                            || ui.input(|i| i.key_pressed(egui::Key::Escape));
                    });
                });
            });
            if selected_page != self.document_options_page {
                self.document_options_page = selected_page;
                self.page_name_draft = self.doc.page_names[selected_page]
                    .clone()
                    .unwrap_or_default();
            }
            if rename_page {
                match self
                    .doc
                    .set_page_name(self.document_options_page, &self.page_name_draft)
                {
                    Ok(()) => {
                        self.status = format!("Renamed page {}", self.document_options_page + 1)
                    }
                    Err(error) => self.status = error,
                }
            }
            if add_page {
                match self.doc.add_blank_page() {
                    Ok(page) => {
                        self.document_options_page = page - 1;
                        self.page_name_draft.clear();
                        self.selection_order.clear();
                        self.pending = None;
                        self.fit();
                        self.status = format!("Added page {page}");
                    }
                    Err(error) => self.status = error,
                }
            }
            if copy_page {
                match self.doc.copy_page(self.document_options_page) {
                    Ok(page) => {
                        self.document_options_page = page - 1;
                        self.page_name_draft =
                            self.doc.page_names[page - 1].clone().unwrap_or_default();
                        self.selection_order.clear();
                        self.pending = None;
                        self.fit();
                        self.status = format!("Copied page to page {page}");
                    }
                    Err(error) => self.status = error,
                }
            }
            if remove_page {
                self.remove_page_confirmation = Some(self.document_options_page);
            }
            if move_up || move_down {
                let from = self.document_options_page;
                let to = if move_up { from - 1 } else { from + 1 };
                match self.doc.move_page(from, to) {
                    Ok(()) => {
                        self.document_options_page = to;
                        self.page_name_draft = self.doc.page_names[to].clone().unwrap_or_default();
                        self.selection_order.clear();
                        self.pending = None;
                        self.fit();
                        self.status = format!("Moved page {} to position {}", from + 1, to + 1);
                    }
                    Err(error) => self.status = error,
                }
            }
            if close {
                self.document_options_dialog = false;
            }
        }
        if let Some(page) = self.remove_page_confirmation {
            let mut confirm = false;
            let mut cancel = false;
            let affected_links = self
                .doc
                .objects()
                .iter()
                .filter(|object| {
                    object.page != page
                        && matches!(object.kind, Kind::LinkPageButton { target_page, .. } if target_page == page)
                })
                .count();
            egui::Modal::new(egui::Id::unique("remove_page_confirmation")).show(root.ctx(), |ui| {
                ui.heading(tr(format!("Remove page {}?", page + 1)));
                ui.label(tr(
                    "The page and its objects will be removed from this sketch.",
                ));
                if affected_links > 0 {
                    ui.label(tr(format!(
                        "{affected_links} Page Link(s) to this page will lose their destination."
                    )));
                }
                ui.horizontal(|ui| {
                    confirm = ui.button(tr("Remove Page")).clicked();
                    cancel = ui.button(tr("Cancel")).clicked();
                });
            });
            if confirm {
                match self.doc.remove_page(page) {
                    Ok(()) => {
                        self.document_options_page = page.min(self.doc.page_count - 1);
                        self.page_name_draft = self.doc.page_names[self.document_options_page]
                            .clone()
                            .unwrap_or_default();
                        self.selection_order.clear();
                        self.pending = None;
                        self.fit();
                        self.status = format!("Removed page {}", page + 1);
                    }
                    Err(error) => self.status = error,
                }
                self.remove_page_confirmation = None;
            }
            if cancel {
                self.remove_page_confirmation = None;
            }
        }
        if self.pending_action.is_some() {
            enum Decision {
                Save,
                Discard,
                Cancel,
            }
            let mut decision = None;
            egui::Modal::new(egui::Id::unique("unsaved_changes")).show(root.ctx(), |ui| {
                ui.heading(tr("Unsaved changes"));
                ui.label(tr("Save this sketch before continuing?"));
                ui.horizontal(|ui| {
                    if ui.button(tr("Save")).clicked() {
                        decision = Some(Decision::Save);
                    }
                    if ui.button(tr("Discard")).clicked() {
                        decision = Some(Decision::Discard);
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        decision = Some(Decision::Cancel);
                    }
                });
            });
            match decision {
                Some(Decision::Save) if self.save(false) => self.finish_pending_action(),
                Some(Decision::Discard) => self.finish_pending_action(),
                Some(Decision::Cancel) => self.pending_action = None,
                _ => {}
            }
        }
    }
}
