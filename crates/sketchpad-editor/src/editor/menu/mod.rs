mod construct_transform;
mod display;
mod file_edit;
mod measure_number_graph;

use super::Editor;

pub(super) fn menu_btn(
    label: impl Into<egui::WidgetText>,
    shortcut: &str,
) -> egui::Button<'static> {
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
                self.file_menu_ui(ui);
                self.edit_menu_ui(ui);
                self.display_menu_ui(ui);
                self.construct_menu_ui(ui);
                self.transform_menu_ui(ui);
                self.measure_menu_ui(ui);
                self.number_menu_ui(ui);
                self.graph_menu_ui(ui);
                self.window_menu_ui(ui);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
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
