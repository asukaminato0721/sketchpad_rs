use super::i18n::tr;
use super::{Editor, MarkedAngle, Tool};
use sketchpad_engine::document::{EditRestriction, Kind, TextStyleCommand};
use sketchpad_engine::style_records::RgbColor;
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SymbolGroup {
    Greek,
    Geometry,
    Operators,
}

impl SymbolGroup {
    const ALL: [Self; 3] = [Self::Greek, Self::Geometry, Self::Operators];

    fn title(self) -> &'static str {
        match self {
            Self::Greek => "Greek",
            Self::Geometry => "Geometry",
            Self::Operators => "Operators",
        }
    }

    fn symbols(self) -> &'static [&'static str] {
        match self {
            Self::Greek => &[
                "α", "β", "γ", "δ", "ε", "ζ", "η", "θ", "λ", "μ", "π", "ρ", "σ", "τ", "φ", "ω",
                "Γ", "Δ", "Θ", "Λ", "Π", "Σ", "Φ", "Ψ", "Ω",
            ],
            Self::Geometry => &[
                "∠", "∟", "°", "′", "″", "∥", "⊥", "△", "○", "⊙", "≅", "∼", "⌒", "→", "⇒", "⇔",
            ],
            Self::Operators => &[
                "±", "×", "÷", "·", "≠", "≡", "≈", "≤", "≥", "∞", "√", "²", "³", "⁻¹", "½", "⅓",
                "¼", "∈", "∉", "⊂", "∪", "∩", "∅",
            ],
        }
    }
}

impl Editor {
    pub(super) fn motion_controller_ui(&mut self, root: &mut egui::Ui) {
        if self.show_motion_controller {
            let mut open = true;
            egui::Window::new(tr("Motion Controller"))
                .id(egui::Id::unique("Motion Controller"))
                .default_pos(egui::pos2(220., 45.))
                .open(&mut open)
                .show(root.ctx(), |ui| {
                    ui.label(tr(format!("{} point(s)", self.animations.len())));
                    ui.horizontal(|ui| {
                        if ui
                            .button(tr(if self.animation_paused {
                                "Resume"
                            } else {
                                "Pause"
                            }))
                            .clicked()
                            && !self.animations.is_empty()
                        {
                            self.animation_paused = !self.animation_paused;
                            self.animation_last_tick = Instant::now();
                        }
                        if ui.button(tr("Stop")).clicked() {
                            self.stop_animation();
                        }
                    });
                    ui.add(
                        egui::Slider::new(&mut self.animation_speed, 0.125..=8.).text(tr("Speed")),
                    );
                });
            self.show_motion_controller = open;
        }
    }
}

impl Editor {
    pub(super) fn apply_selected_text_style(&mut self, command: TextStyleCommand) {
        self.status = match self.doc.toggle_selected_text_style(command) {
            Ok(count) => format!("Formatted {count} text object(s)"),
            Err(error) => error,
        };
    }

    pub(super) fn apply_selected_text_family(&mut self) {
        self.status = match self
            .doc
            .set_selected_text_family(self.text_font_input.trim())
        {
            Ok(count) => format!("Changed font on {count} text object(s)"),
            Err(error) => error,
        };
    }

    pub(super) fn text_palette_ui(&mut self, root: &mut egui::Ui) {
        if !self.show_text_palette {
            return;
        }
        let active_style = self
            .doc
            .selected
            .iter()
            .find_map(|id| self.doc.text_font_state(*id));
        let size_label = active_style
            .as_ref()
            .map_or_else(|| "16".to_owned(), |style| style.size_code.to_string());

        egui::Panel::bottom("text_palette")
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(egui::Color32::from_gray(236))
                    .inner_margin(egui::Margin::symmetric(8, 4))
                    .stroke(egui::Stroke::new(1., egui::Color32::from_gray(185))),
            )
            .show(root, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.text_font_input)
                            .desired_width(130.)
                            .hint_text(tr("Font family")),
                    );
                    if ui.button(tr("Apply Font")).clicked() {
                        self.apply_selected_text_family();
                    }
                    ui.separator();
                    if ui
                        .add_sized(egui::vec2(24., 22.), egui::Button::new("−"))
                        .on_hover_text(tr("Smaller"))
                        .clicked()
                    {
                        self.apply_selected_text_style(TextStyleCommand::DecreaseSize);
                    }
                    ui.label(format!("{size_label} pt"));
                    if ui
                        .add_sized(egui::vec2(24., 22.), egui::Button::new("+"))
                        .on_hover_text(tr("Larger"))
                        .clicked()
                    {
                        self.apply_selected_text_style(TextStyleCommand::IncreaseSize);
                    }
                    ui.separator();
                    for (label, color) in [
                        (
                            "Black",
                            RgbColor {
                                red: 0,
                                green: 0,
                                blue: 0,
                            },
                        ),
                        (
                            "Red",
                            RgbColor {
                                red: 210,
                                green: 30,
                                blue: 30,
                            },
                        ),
                        (
                            "Blue",
                            RgbColor {
                                red: 25,
                                green: 80,
                                blue: 195,
                            },
                        ),
                        (
                            "Green",
                            RgbColor {
                                red: 20,
                                green: 140,
                                blue: 60,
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
                    ] {
                        let swatch = egui::Color32::from_rgb(color.red, color.green, color.blue);
                        if ui
                            .add_sized(
                                egui::vec2(22., 22.),
                                egui::Button::new(egui::RichText::new("■").color(swatch))
                                    .fill(egui::Color32::from_gray(244)),
                            )
                            .on_hover_text(tr(label))
                            .clicked()
                        {
                            self.apply_selected_color(color, false);
                        }
                    }
                    ui.separator();
                    let is_bold = active_style.as_ref().is_some_and(|s| s.bold);
                    let is_italic = active_style.as_ref().is_some_and(|s| s.italic);
                    let is_underline = active_style.as_ref().is_some_and(|s| s.underline);
                    if ui
                        .add_sized(
                            egui::vec2(26., 22.),
                            egui::Button::new(egui::RichText::new("B").strong()).selected(is_bold),
                        )
                        .on_hover_text(tr("Bold"))
                        .clicked()
                    {
                        self.apply_selected_text_style(TextStyleCommand::Bold);
                    }
                    if ui
                        .add_sized(
                            egui::vec2(26., 22.),
                            egui::Button::new(egui::RichText::new("I").italics())
                                .selected(is_italic),
                        )
                        .on_hover_text(tr("Italic"))
                        .clicked()
                    {
                        self.apply_selected_text_style(TextStyleCommand::Italic);
                    }
                    if ui
                        .add_sized(
                            egui::vec2(26., 22.),
                            egui::Button::new(egui::RichText::new("U").underline())
                                .selected(is_underline),
                        )
                        .on_hover_text(tr("Underline"))
                        .clicked()
                    {
                        self.apply_selected_text_style(TextStyleCommand::Underline);
                    }
                    ui.separator();
                    if ui
                        .add_sized(
                            egui::vec2(42., 22.),
                            egui::Button::new("π/2").selected(self.show_symbol_palette),
                        )
                        .on_hover_text(tr("Symbol Palette"))
                        .clicked()
                    {
                        self.show_symbol_palette = !self.show_symbol_palette;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("×").clicked() {
                            self.show_text_palette = false;
                        }
                    });
                });
            });
    }

    pub(super) fn insert_math_symbol(&mut self, symbol: &str) {
        if self.inline_text_edit.is_some() {
            self.edit_buffer.push_str(symbol);
            self.status = format!("Inserted symbol {symbol}");
            return;
        }
        let selected_text = self.doc.selected.iter().copied().find(|&id| {
            self.doc
                .objects()
                .get(id.saturating_sub(1))
                .is_some_and(|obj| matches!(obj.kind, Kind::PlainText { .. }))
        });
        if self.tool == Tool::Text && selected_text.is_none() {
            self.text_draft.push_str(symbol);
            self.status = format!("Inserted symbol {symbol} into new text");
            return;
        }
        if let Some(id) = selected_text {
            let next_text = if self.inspected == Some(id) {
                self.edit_buffer.push_str(symbol);
                self.edit_buffer.clone()
            } else if let Kind::PlainText { text, .. } = &self.doc.objects()[id - 1].kind {
                format!("{text}{symbol}")
            } else {
                symbol.to_owned()
            };
            self.status = match self.doc.edit_text(id, &next_text) {
                Ok(()) => format!("Inserted symbol {symbol} into text {id}"),
                Err(error) => error,
            };
            return;
        }
        if let Some(id) = self.inspected
            && self.show_inspector
            && self.doc.can_edit_geometry_label(id)
        {
            self.edit_buffer.push_str(symbol);
            self.status = format!("Inserted symbol {symbol} into label draft");
            return;
        }
        self.text_draft.push_str(symbol);
        self.status = format!("Inserted symbol {symbol} into text draft");
    }

    pub(super) fn symbol_palette_ui(&mut self, root: &mut egui::Ui) {
        if !self.show_symbol_palette {
            return;
        }
        egui::Panel::bottom("symbol_palette")
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(egui::Color32::from_gray(242))
                    .inner_margin(egui::Margin::symmetric(8, 3))
                    .stroke(egui::Stroke::new(1., egui::Color32::from_gray(195))),
            )
            .show(root, |ui| {
                ui.horizontal(|ui| {
                    for group in SymbolGroup::ALL {
                        if ui
                            .selectable_label(self.symbol_palette_group == group, tr(group.title()))
                            .clicked()
                        {
                            self.symbol_palette_group = group;
                        }
                    }
                    ui.separator();
                    egui::ScrollArea::horizontal().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for &sym in self.symbol_palette_group.symbols() {
                                if ui
                                    .add_sized(egui::vec2(24., 22.), egui::Button::new(sym))
                                    .clicked()
                                {
                                    self.insert_math_symbol(sym);
                                }
                            }
                        });
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("×").clicked() {
                            self.show_symbol_palette = false;
                        }
                    });
                });
            });
    }
}

impl Editor {
    pub(super) fn tools_ui(&mut self, root: &mut egui::Ui) {
        if !self.show_inspector {
            return;
        }
        let mut open = true;
        egui::Window::new(tr("Object Information"))
            .id(egui::Id::unique("object_information"))
            .default_width(380.)
            .default_height(620.)
            .open(&mut open)
            .vscroll(true)
            .show(root.ctx(), |ui| {
                self.dependency_inspector_ui(ui);
                ui.separator();
                if self.tool == Tool::Text {
                    ui.label(tr("New text"));
                    ui.text_edit_multiline(&mut self.text_draft);
                    ui.label(tr("Click the sketch to place it."));
                }
                if self.marked_center.is_some()
                    || self.marked_mirror.is_some()
                    || self.marked_vector.is_some()
                    || self.marked_distance.is_some()
                    || self.marked_rectangular_distances.is_some()
                    || self.marked_angle.is_some()
                    || self.marked_ratio.is_some()
                    || self.marked_ratio_value.is_some()
                {
                    ui.separator();
                    if let Some(id) = self.marked_center {
                        ui.label(tr(format!("Marked center: {id}")));
                    }
                    if let Some(id) = self.marked_mirror {
                        ui.label(tr(format!("Marked mirror: {id}")));
                    }
                    if let Some((start, end)) = self.marked_vector {
                        ui.label(tr(format!("Marked vector: {start} → {end}")));
                    }
                    if let Some(id) = self.marked_distance {
                        ui.label(tr(format!("Marked distance: {id}")));
                    }
                    if let Some((horizontal, vertical)) = self.marked_rectangular_distances {
                        ui.label(tr(format!(
                            "Marked distances: horizontal {horizontal}, vertical {vertical}"
                        )));
                    }
                    if let Some(MarkedAngle::Points([first, vertex, last])) = self.marked_angle {
                        ui.label(tr(format!("Marked angle: {first}–{vertex}–{last}")));
                    }
                    if let Some(MarkedAngle::Value(id)) = self.marked_angle {
                        ui.label(tr(format!("Marked angle value: {id}")));
                    }
                    if let Some(id) = self.marked_ratio_value {
                        ui.label(tr(format!("Marked ratio value: {id}")));
                    }
                    if let Some([origin, base, target]) = self.marked_ratio {
                        ui.label(tr(format!("Marked ratio: {origin}–{base}–{target}")));
                    }
                }
                if let Some(id) = self.doc.selected.iter().next().copied() {
                    let iteration_id = match self.doc.objects()[id - 1].kind {
                        Kind::MappedPointIteration { .. } => Some(id),
                        Kind::IterationBinding(_, parent) => Some(parent),
                        _ => None,
                    };
                    if let Some(iteration_id) = iteration_id
                        && let Some(object) = self.doc.objects().get(iteration_id - 1)
                        && let Kind::MappedPointIteration { mut final_only, .. } = object.kind
                    {
                        ui.separator();
                        if ui
                            .checkbox(&mut final_only, tr("Show only final iteration"))
                            .changed()
                        {
                            self.status = match self
                                .doc
                                .set_mapped_iteration_final_only(iteration_id, final_only)
                            {
                                Ok(()) => "Updated iteration images".into(),
                                Err(error) => error,
                            };
                        }
                    }
                    if self.inspected != Some(id) {
                        self.inspected = Some(id);
                        self.edit_buffer = match &self.doc.objects()[id - 1].kind {
                            Kind::PlainText { text, .. } => text.clone(),
                            _ => self.doc.objects()[id - 1]
                                .label
                                .as_ref()
                                .and_then(|label| label.name_utf8().ok())
                                .map(str::to_owned)
                                .unwrap_or_else(|| format!("P{id}")),
                        };
                    }
                    if matches!(self.doc.objects()[id - 1].kind, Kind::PlainText { .. }) {
                        ui.separator();
                        ui.label(tr("Edit selected text"));
                        let edit = egui::TextEdit::multiline(&mut self.edit_buffer).show(ui);
                        if let Some(range) = edit.cursor_range {
                            if !range.is_empty() {
                                let chars = range.as_sorted_char_range();
                                self.text_selected_range = Some((id, chars.start.0, chars.end.0));
                            } else if edit.response.has_focus() {
                                self.text_selected_range = None;
                            }
                        }
                        let selected_range =
                            self.text_selected_range.and_then(|(target, start, end)| {
                                (target == id).then_some((start, end))
                            });
                        if ui.button(tr("Apply text")).clicked()
                            && let Err(error) = self.doc.edit_text(id, &self.edit_buffer)
                        {
                            self.status = error;
                        }
                        ui.horizontal(|ui| {
                            for (label, command) in [
                                ("Bold", TextStyleCommand::Bold),
                                ("Italic", TextStyleCommand::Italic),
                                ("Underline", TextStyleCommand::Underline),
                            ] {
                                if ui.button(tr(label)).clicked() {
                                    let current = match &self.doc.objects()[id - 1].kind {
                                        Kind::PlainText { text, .. } => text.as_str(),
                                        _ => "",
                                    };
                                    self.status = if self.edit_buffer != current {
                                        "Apply the text edit before formatting a selection".into()
                                    } else if let Some((start, end)) = selected_range {
                                        match self.doc.format_text_range(id, start, end, command) {
                                            Ok(()) => format!("Formatted characters {start}–{end}"),
                                            Err(error) => error,
                                        }
                                    } else {
                                        "Select characters in the text field first".into()
                                    };
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            for (label, command) in [
                                ("Larger", TextStyleCommand::IncreaseSize),
                                ("Smaller", TextStyleCommand::DecreaseSize),
                            ] {
                                if ui.button(tr(label)).clicked() {
                                    let current = match &self.doc.objects()[id - 1].kind {
                                        Kind::PlainText { text, .. } => text.as_str(),
                                        _ => "",
                                    };
                                    self.status = if self.edit_buffer != current {
                                        "Apply the text edit before formatting a selection".into()
                                    } else if let Some((start, end)) = selected_range {
                                        match self.doc.format_text_range(id, start, end, command) {
                                            Ok(()) => format!("Formatted characters {start}–{end}"),
                                            Err(error) => error,
                                        }
                                    } else {
                                        "Select characters in the text field first".into()
                                    };
                                }
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.text_font_input)
                                    .hint_text(tr("Font family")),
                            );
                            if ui.button(tr("Font for selection")).clicked() {
                                let current = match &self.doc.objects()[id - 1].kind {
                                    Kind::PlainText { text, .. } => text.as_str(),
                                    _ => "",
                                };
                                self.status = if self.edit_buffer != current {
                                    "Apply the text edit before formatting a selection".into()
                                } else if let Some((start, end)) = selected_range {
                                    match self.doc.format_text_range_family(
                                        id,
                                        start,
                                        end,
                                        self.text_font_input.trim(),
                                    ) {
                                        Ok(()) => {
                                            format!("Changed font on characters {start}–{end}")
                                        }
                                        Err(error) => error,
                                    }
                                } else {
                                    "Select characters in the text field first".into()
                                };
                            }
                        });
                    } else if self.doc.can_edit_geometry_label(id) {
                        ui.separator();
                        ui.label(tr("Object label"));
                        ui.text_edit_singleline(&mut self.edit_buffer);
                        let visible = self.doc.objects()[id - 1]
                            .label
                            .as_ref()
                            .is_some_and(|label| label.visible());
                        if ui
                            .button(tr(if visible { "Hide label" } else { "Show label" }))
                            .clicked()
                        {
                            self.status =
                                match self.doc.set_object_label(id, &self.edit_buffer, !visible) {
                                    Ok(true) => "Updated object label".into(),
                                    Ok(false) => "Object label is unchanged".into(),
                                    Err(error) => error,
                                };
                        }
                        if ui.button(tr("Rename label")).clicked() {
                            self.status =
                                match self.doc.set_object_label(id, &self.edit_buffer, visible) {
                                    Ok(true) => "Renamed object label".into(),
                                    Ok(false) => "Object label is unchanged".into(),
                                    Err(error) => error,
                                };
                        }
                    }
                } else {
                    self.inspected = None;
                }
                ui.separator();
                if let Some(restriction) = self.doc.edit_restriction() {
                    if restriction == EditRestriction::UnsupportedObjects {
                        ui.colored_label(egui::Color32::DARK_RED, tr("Unsupported objects:"));
                        for object in self.doc.objects().iter().filter(|object| !object.deleted) {
                            let Kind::Unsupported(code) = object.kind else {
                                continue;
                            };
                            let mut description = tr(format!(
                                "Page {page}: object #{id} (type code {code})",
                                page = object.page + 1,
                                id = object.id,
                            ));
                            if let Some(name) = object
                                .label
                                .as_ref()
                                .and_then(|label| label.name_utf8().ok())
                                .filter(|name| !name.is_empty())
                            {
                                description.push_str(" · ");
                                description
                                    .push_str(&super::inspector_description::single_line(name));
                            }
                            ui.colored_label(egui::Color32::DARK_RED, description);
                        }
                    } else {
                        let reason = match restriction {
                            EditRestriction::ReadOnlyImages => "Editing imported images is limited",
                            EditRestriction::MultiPageStructure => "Multi-page editing is limited",
                            EditRestriction::UnrecognizedRecords => {
                                "Editing is limited to preserve unfamiliar records"
                            }
                            EditRestriction::UnsupportedObjects => unreachable!(),
                        };
                        ui.colored_label(egui::Color32::DARK_RED, tr(reason));
                    }
                }
                if self.doc.dirty {
                    ui.label(tr("Unsaved changes"));
                }
            });
        self.show_inspector = open;
    }
}
impl Editor {
    pub(super) fn status_ui(&mut self, root: &mut egui::Ui) {
        egui::Panel::bottom("status").show(root, |ui| {
            ui.label(tr(if self.status.is_empty() {
                "Drag points. Scroll to zoom. Select two points to construct."
            } else {
                &self.status
            }));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sketchpad_engine::document::{Document, Point};

    #[test]
    fn symbol_palette_inserts_into_draft_and_selected_plain_text() {
        let mut editor = Editor::new(Document::new());
        editor.tool = Tool::Text;
        editor.text_draft = "Area = ".into();
        editor.insert_math_symbol("π");
        editor.insert_math_symbol("²");
        assert_eq!(editor.text_draft, "Area = π²");

        let id = editor
            .doc
            .add_text("Angle ", Point { x: 120.0, y: 120.0 })
            .unwrap();
        editor.select_only(id);
        editor.tool = Tool::Select;
        editor.insert_math_symbol("∠");
        editor.insert_math_symbol("α");
        let (text, _) = editor.doc.text_content(id).unwrap();
        assert_eq!(text, "Angle ∠α");
    }
}
