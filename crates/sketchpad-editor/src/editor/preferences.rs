use super::custom_tools::ToolFolder;
use super::i18n::tr;
use super::{Editor, Preferences, SelectionMagnetism};
use serde::{Deserialize, Serialize};
use sketchpad_engine::document::{MeasurementPrecisionDefaults, ObjectClass, ObjectColorDefaults};
use sketchpad_engine::style_records::{LinePattern, LineWidth, PointStyle, RgbColor};
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PreferencesTab {
    Units,
    Color,
    Text,
    Tools,
}

impl PreferencesTab {
    const ALL: [Self; 4] = [Self::Units, Self::Color, Self::Text, Self::Tools];

    fn title(self) -> &'static str {
        match self {
            Self::Units => "Units",
            Self::Color => "Color",
            Self::Text => "Text",
            Self::Tools => "Tools",
        }
    }
}

fn precision_label(places: u16) -> &'static str {
    match places {
        0 => "units",
        1 => "tenths",
        2 => "hundredths",
        3 => "thousandths",
        4 => "ten-thousandths",
        _ => "hundred-thousandths",
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct PersistedPreferences {
    double_click_deselection: bool,
    selection_magnetism: SelectionMagnetism,
    update_colors_automatically: bool,
    randomize_interior_colors: bool,
    background_color: [u8; 3],
    selection_color: [u8; 3],
    point_color: [u8; 3],
    straight_color: [u8; 3],
    round_color: [u8; 3],
    interior_color: [u8; 3],
    point_locus_color: [u8; 3],
    plot_color: [u8; 3],
    fade_traces: bool,
    trace_fade_seconds: f32,
    new_polygon_opacity: u16,
    angle_precision: u16,
    distance_precision: u16,
    other_precision: u16,
    show_text_palette_for_new_captions: bool,
    show_toolbox: bool,
    tool_folder: Option<PathBuf>,
}

impl Default for PersistedPreferences {
    fn default() -> Self {
        Self::from_editor(&Preferences::default(), true, None)
    }
}

impl PersistedPreferences {
    fn from_editor(prefs: &Preferences, show_toolbox: bool, tool_folder: Option<PathBuf>) -> Self {
        Self {
            double_click_deselection: prefs.double_click_deselection,
            selection_magnetism: prefs.selection_magnetism,
            update_colors_automatically: prefs.update_colors_automatically,
            randomize_interior_colors: prefs.randomize_interior_colors,
            background_color: prefs.background_color,
            selection_color: prefs.selection_color,
            point_color: prefs.point_color,
            straight_color: prefs.straight_color,
            round_color: prefs.round_color,
            interior_color: prefs.interior_color,
            point_locus_color: prefs.point_locus_color,
            plot_color: prefs.plot_color,
            fade_traces: prefs.fade_traces,
            trace_fade_seconds: prefs.trace_fade_seconds,
            new_polygon_opacity: prefs.new_polygon_opacity,
            angle_precision: prefs.angle_precision,
            distance_precision: prefs.distance_precision,
            other_precision: prefs.other_precision,
            show_text_palette_for_new_captions: prefs.show_text_palette_for_new_captions,
            show_toolbox,
            tool_folder,
        }
    }

    fn into_preferences(self) -> (Preferences, bool, Option<PathBuf>) {
        let trace_fade = if self.trace_fade_seconds.is_finite() {
            self.trace_fade_seconds.clamp(0.5, 20.0)
        } else {
            5.0
        };
        let prefs = Preferences {
            double_click_deselection: self.double_click_deselection,
            selection_magnetism: self.selection_magnetism,
            update_colors_automatically: self.update_colors_automatically,
            randomize_interior_colors: self.randomize_interior_colors,
            background_color: self.background_color,
            selection_color: self.selection_color,
            point_color: self.point_color,
            straight_color: self.straight_color,
            round_color: self.round_color,
            interior_color: self.interior_color,
            point_locus_color: self.point_locus_color,
            plot_color: self.plot_color,
            fade_traces: self.fade_traces,
            trace_fade_seconds: trace_fade,
            object_style_defaults: Default::default(),
            new_polygon_opacity: self.new_polygon_opacity,
            angle_precision: self.angle_precision.min(5),
            distance_precision: self.distance_precision.min(5),
            other_precision: self.other_precision.min(5),
            show_text_palette_for_new_captions: self.show_text_palette_for_new_captions,
        };
        (prefs, self.show_toolbox, self.tool_folder)
    }

    fn config_path() -> Option<PathBuf> {
        directories::ProjectDirs::from("", "", "sketchpad_rs")
            .map(|dirs| dirs.config_dir().join("preferences.json"))
    }

    fn load_from(path: &Path) -> Self {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                log::warn!("Could not parse preferences {}: {error}", path.display());
                Self::default()
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(error) => {
                log::warn!("Could not read preferences {}: {error}", path.display());
                Self::default()
            }
        }
    }

    fn save_to(&self, path: &Path) -> io::Result<()> {
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("No configuration directory"))?;
        std::fs::create_dir_all(parent)?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(temporary.as_file_mut(), self).map_err(io::Error::other)?;
        temporary.as_file().sync_all()?;
        temporary.persist(path).map_err(|error| error.error)?;
        Ok(())
    }
}

impl Editor {
    pub(super) fn load_persisted_preferences(&mut self) {
        if let Some(path) = PersistedPreferences::config_path() {
            self.apply_persisted_preferences(PersistedPreferences::load_from(&path));
        }
    }

    fn apply_persisted_preferences(&mut self, persisted: PersistedPreferences) {
        let (prefs, show_toolbox, tool_folder_path) = persisted.into_preferences();
        self.preferences = prefs;
        self.preferences_draft = prefs;
        self.show_toolbox = show_toolbox;
        if let Some(folder_path) = tool_folder_path {
            match ToolFolder::load(&folder_path) {
                Ok(folder) => self.tool_folder = Some(folder),
                Err(error) => log::warn!(
                    "Could not restore saved tool folder {}: {error}",
                    folder_path.display()
                ),
            }
        }
        self.sync_document_preferences();
    }

    pub(super) fn save_persisted_preferences(&self) -> Result<(), String> {
        let path =
            PersistedPreferences::config_path().ok_or("No configuration directory is available")?;
        let persisted = PersistedPreferences::from_editor(
            &self.preferences,
            self.show_toolbox,
            self.tool_folder.as_ref().map(|f| f.path().to_path_buf()),
        );
        persisted
            .save_to(&path)
            .map_err(|error| format!("{}: {error}", path.display()))
    }
    fn rgb(color: [u8; 3]) -> sketchpad_engine::style_records::RgbColor {
        sketchpad_engine::style_records::RgbColor {
            red: color[0],
            green: color[1],
            blue: color[2],
        }
    }

    pub(super) fn sync_document_preferences(&mut self) {
        self.doc.set_object_color_defaults(ObjectColorDefaults {
            point: Self::rgb(self.preferences.point_color),
            straight: Self::rgb(self.preferences.straight_color),
            round: Self::rgb(self.preferences.round_color),
            interior: Self::rgb(self.preferences.interior_color),
            point_locus: Self::rgb(self.preferences.point_locus_color),
            plot: Self::rgb(self.preferences.plot_color),
        });
        self.doc
            .set_randomize_interior_colors(self.preferences.randomize_interior_colors);
        self.doc
            .set_object_style_defaults(self.preferences.object_style_defaults);
        self.doc
            .set_new_polygon_opacity(self.preferences.new_polygon_opacity);
        self.doc.set_measurement_precision_defaults(
            MeasurementPrecisionDefaults::new(
                self.preferences.angle_precision,
                self.preferences.distance_precision,
                self.preferences.other_precision,
            )
            .expect("preference precision is constrained to the native range"),
        );
    }

    fn selected_object_classes(&self) -> std::collections::BTreeSet<ObjectClass> {
        self.doc
            .selected
            .iter()
            .filter_map(|id| self.doc.object_class(*id))
            .collect()
    }

    pub(super) fn apply_selected_color(&mut self, color: RgbColor, update_defaults: bool) {
        let classes = self.selected_object_classes();
        self.status = match self.doc.set_selected_color(color) {
            Ok(0) => "Select a styled geometry object".into(),
            Ok(count) => format!("Changed color on {count} object(s)"),
            Err(error) => return self.status = error,
        };
        if !update_defaults || !self.preferences.update_colors_automatically || classes.is_empty() {
            return;
        }
        let value = [color.red, color.green, color.blue];
        let mut defaults = self.doc.object_color_defaults();
        for class in classes {
            defaults.set_color(class, color);
            match class {
                ObjectClass::Point => self.preferences.point_color = value,
                ObjectClass::Straight => self.preferences.straight_color = value,
                ObjectClass::Round => self.preferences.round_color = value,
                ObjectClass::Interior => self.preferences.interior_color = value,
                ObjectClass::PointLocus => self.preferences.point_locus_color = value,
                ObjectClass::Plot => self.preferences.plot_color = value,
            }
        }
        self.preferences_draft = self.preferences;
        self.doc.set_object_color_defaults(defaults);
    }

    pub(super) fn apply_selected_point_style(&mut self, style: PointStyle, update_defaults: bool) {
        let has_points = self.selected_object_classes().contains(&ObjectClass::Point);
        self.status = match self.doc.set_selected_point_style(style) {
            Ok(0) => "Select at least one point".into(),
            Ok(count) => format!("Changed point style on {count} object(s)"),
            Err(error) => return self.status = error,
        };
        if update_defaults && has_points {
            self.preferences
                .object_style_defaults
                .set_point_style(style);
            self.preferences_draft = self.preferences;
            self.doc
                .set_object_style_defaults(self.preferences.object_style_defaults);
        }
    }

    pub(super) fn apply_selected_line_width(&mut self, width: LineWidth, update_defaults: bool) {
        let classes = self.selected_object_classes();
        self.status = match self.doc.set_selected_line_width(width) {
            Ok(0) => "Select at least one line or circle".into(),
            Ok(count) => format!("Changed line width on {count} object(s)"),
            Err(error) => return self.status = error,
        };
        if update_defaults {
            let mut changed = false;
            for class in classes {
                changed |= self
                    .preferences
                    .object_style_defaults
                    .set_line_width(class, width);
            }
            if changed {
                self.preferences_draft = self.preferences;
                self.doc
                    .set_object_style_defaults(self.preferences.object_style_defaults);
            }
        }
    }

    pub(super) fn apply_selected_line_pattern(
        &mut self,
        pattern: LinePattern,
        update_defaults: bool,
    ) {
        let classes = self.selected_object_classes();
        self.status = match self.doc.set_selected_line_pattern(pattern) {
            Ok(0) => "Select at least one line or circle".into(),
            Ok(count) => format!("Changed line pattern on {count} object(s)"),
            Err(error) => return self.status = error,
        };
        if update_defaults {
            let mut changed = false;
            for class in classes {
                changed |= self
                    .preferences
                    .object_style_defaults
                    .set_line_pattern(class, pattern);
            }
            if changed {
                self.preferences_draft = self.preferences;
                self.doc
                    .set_object_style_defaults(self.preferences.object_style_defaults);
            }
        }
    }

    pub(super) fn selection_color(&self) -> egui::Color32 {
        egui::Color32::from_rgb(
            self.preferences.selection_color[0],
            self.preferences.selection_color[1],
            self.preferences.selection_color[2],
        )
    }

    pub(super) fn preferences_dialog_ui(&mut self, root: &mut egui::Ui) {
        if !self.preferences_dialog {
            return;
        }
        let mut apply = false;
        let mut cancel = false;
        egui::Modal::new(egui::Id::unique("preferences")).show(root.ctx(), |ui| {
            ui.set_width(380.);
            ui.heading(tr("Preferences"));
            ui.add_space(4.);
            // 4-tab property sheet matching GSP5's CPrefDlg (Units | Color | Text | Tools).
            ui.horizontal(|ui| {
                for tab in PreferencesTab::ALL {
                    if ui
                        .selectable_label(self.preferences_tab == tab, tr(tab.title()))
                        .clicked()
                    {
                        self.preferences_tab = tab;
                    }
                }
            });
            ui.separator();
            egui::Frame::NONE
                .fill(egui::Color32::from_gray(246))
                .stroke(egui::Stroke::new(1., egui::Color32::from_gray(195)))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.set_min_height(210.);
                    match self.preferences_tab {
                        PreferencesTab::Units => {
                            egui::Grid::new("preference_precision")
                                .num_columns(2)
                                .spacing([16., 8.])
                                .show(ui, |ui| {
                                    ui.strong(tr("Quantity"));
                                    ui.strong(tr("Precision"));
                                    ui.end_row();
                                    for (id_salt, label, precision) in [
                                        (
                                            "pref_prec_angle",
                                            "Angle precision",
                                            &mut self.preferences_draft.angle_precision,
                                        ),
                                        (
                                            "pref_prec_dist",
                                            "Distance precision",
                                            &mut self.preferences_draft.distance_precision,
                                        ),
                                        (
                                            "pref_prec_other",
                                            "Other precision",
                                            &mut self.preferences_draft.other_precision,
                                        ),
                                    ] {
                                        ui.label(tr(label));
                                        egui::ComboBox::from_id_salt(id_salt)
                                            .selected_text(tr(precision_label(*precision)))
                                            .show_ui(ui, |ui| {
                                                for places in 0..=5u16 {
                                                    ui.selectable_value(
                                                        precision,
                                                        places,
                                                        tr(precision_label(places)),
                                                    );
                                                }
                                            });
                                        ui.end_row();
                                    }
                                });
                        }
                        PreferencesTab::Color => {
                            ui.checkbox(
                                &mut self.preferences_draft.update_colors_automatically,
                                tr("Update defaults when applying colors"),
                            );
                            ui.checkbox(
                                &mut self.preferences_draft.randomize_interior_colors,
                                tr("Randomly color new interiors"),
                            );
                            ui.add_space(4.);
                            egui::Grid::new("preference_colors")
                                .num_columns(2)
                                .spacing([12., 5.])
                                .show(ui, |ui| {
                                    ui.label(tr("Sketch background"));
                                    ui.color_edit_button_srgb(
                                        &mut self.preferences_draft.background_color,
                                    );
                                    ui.end_row();
                                    ui.label(tr("Selection markers"));
                                    ui.color_edit_button_srgb(
                                        &mut self.preferences_draft.selection_color,
                                    );
                                    ui.end_row();
                                    ui.label(tr("New points"));
                                    ui.color_edit_button_srgb(
                                        &mut self.preferences_draft.point_color,
                                    );
                                    ui.end_row();
                                    ui.label(tr("New lines, rays, and segments"));
                                    ui.color_edit_button_srgb(
                                        &mut self.preferences_draft.straight_color,
                                    );
                                    ui.end_row();
                                    ui.label(tr("New circles and arcs"));
                                    ui.color_edit_button_srgb(
                                        &mut self.preferences_draft.round_color,
                                    );
                                    ui.end_row();
                                    ui.label(tr("New interiors"));
                                    ui.color_edit_button_srgb(
                                        &mut self.preferences_draft.interior_color,
                                    );
                                    ui.end_row();
                                    ui.label(tr("New point loci"));
                                    ui.color_edit_button_srgb(
                                        &mut self.preferences_draft.point_locus_color,
                                    );
                                    ui.end_row();
                                    ui.label(tr("New plots"));
                                    ui.color_edit_button_srgb(
                                        &mut self.preferences_draft.plot_color,
                                    );
                                    ui.end_row();
                                });
                            ui.add_space(4.);
                            ui.checkbox(
                                &mut self.preferences_draft.fade_traces,
                                tr("Fade traces over time"),
                            );
                            ui.add_enabled(
                                self.preferences_draft.fade_traces,
                                egui::Slider::new(
                                    &mut self.preferences_draft.trace_fade_seconds,
                                    0.5..=20.,
                                )
                                .logarithmic(true)
                                .suffix(" s")
                                .text(tr("Trace lifetime")),
                            );
                        }
                        PreferencesTab::Text => {
                            ui.checkbox(
                                &mut self.preferences_draft.show_text_palette_for_new_captions,
                                tr("Show the Text Palette when creating a caption"),
                            );
                        }
                        PreferencesTab::Tools => {
                            ui.checkbox(
                                &mut self.preferences_draft.double_click_deselection,
                                tr("Require a double-click in empty space to deselect"),
                            );
                            ui.add_space(8.);
                            ui.label(tr("Selection magnetism"));
                            ui.horizontal(|ui| {
                                ui.selectable_value(
                                    &mut self.preferences_draft.selection_magnetism,
                                    SelectionMagnetism::Low,
                                    tr("Low"),
                                );
                                ui.selectable_value(
                                    &mut self.preferences_draft.selection_magnetism,
                                    SelectionMagnetism::Medium,
                                    tr("Medium"),
                                );
                                ui.selectable_value(
                                    &mut self.preferences_draft.selection_magnetism,
                                    SelectionMagnetism::High,
                                    tr("High"),
                                );
                            });
                            ui.add_space(8.);
                            ui.add(
                                egui::Slider::new(
                                    &mut self.preferences_draft.new_polygon_opacity,
                                    0..=u16::MAX,
                                )
                                .text(tr("New polygon opacity"))
                                .custom_formatter(|value, _| {
                                    format!("{:.0}%", value * 100. / 65535.)
                                }),
                            );
                        }
                    }
                });
            ui.add_space(6.);
            ui.horizontal(|ui| {
                ui.weak(tr("Preferences are saved automatically."));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    apply = ui.button(tr("OK")).clicked();
                    cancel = ui.button(tr("Cancel")).clicked()
                        || ui.input(|i| i.key_pressed(egui::Key::Escape));
                });
            });
        });
        if apply {
            self.preferences = self.preferences_draft;
            self.sync_document_preferences();
            self.preferences_dialog = false;
            self.status = match self.save_persisted_preferences() {
                Ok(()) => "Saved preferences".into(),
                Err(error) => format!("Updated preferences (could not save: {error})"),
            };
        } else if cancel {
            self.preferences_dialog = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sketchpad_engine::document::Document;

    #[test]
    fn preferences_roundtrip_and_clamp_out_of_range_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("preferences.json");

        let prefs = Preferences {
            double_click_deselection: true,
            selection_magnetism: SelectionMagnetism::High,
            angle_precision: 4,
            background_color: [245, 245, 240],
            ..Default::default()
        };
        let saved =
            PersistedPreferences::from_editor(&prefs, false, Some(dir.path().to_path_buf()));
        saved.save_to(&path).unwrap();

        let loaded = PersistedPreferences::load_from(&path);
        let mut editor = Editor::new(Document::new());
        editor.apply_persisted_preferences(loaded);
        assert!(editor.preferences.double_click_deselection);
        assert_eq!(
            editor.preferences.selection_magnetism,
            SelectionMagnetism::High
        );
        assert_eq!(editor.preferences.angle_precision, 4);
        assert_eq!(editor.preferences.background_color, [245, 245, 240]);
        assert!(!editor.show_toolbox);
        assert!(editor.tool_folder.is_some());

        // Out-of-range precision and non-finite fade seconds clamp safely.
        std::fs::write(
            &path,
            r#"{"angle_precision": 99, "trace_fade_seconds": -5.0}"#,
        )
        .unwrap();
        let (clamped, _, _) = PersistedPreferences::load_from(&path).into_preferences();
        assert_eq!(clamped.angle_precision, 5);
        assert_eq!(clamped.trace_fade_seconds, 0.5);
    }
}
