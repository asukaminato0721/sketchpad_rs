use super::menu_btn;
use crate::editor::Editor;
use crate::editor::i18n::tr;

impl Editor {
    pub(super) fn construct_menu_ui(&mut self, ui: &mut egui::Ui) {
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
            if ui
                .button(tr("Circle by Center and Radius Segment"))
                .clicked()
            {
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
    }

    pub(super) fn transform_menu_ui(&mut self, ui: &mut egui::Ui) {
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
    }
}
