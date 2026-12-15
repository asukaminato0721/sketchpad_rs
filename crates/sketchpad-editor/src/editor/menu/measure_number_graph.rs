use super::menu_btn;
use crate::editor::i18n::tr;
use crate::editor::{Editor, ShapeMeasure};
use sketchpad_engine::coordinate_measure_records::CoordinateMeasureKind;
use sketchpad_engine::document::{ImagePlacement, Kind};
use sketchpad_engine::graph::GridForm;
use sketchpad_engine::plot_points_records::PlotPointsMode;

impl Editor {
    pub(super) fn measure_menu_ui(&mut self, ui: &mut egui::Ui) {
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
                            Ok(count) => {
                                self.status =
                                    format!("Updated precision for {count} numeric captions")
                            }
                            Err(error) => self.status = error,
                        }
                        ui.close();
                    }
                }
            });
        });
    }

    pub(super) fn number_menu_ui(&mut self, ui: &mut egui::Ui) {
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
    }

    pub(super) fn graph_menu_ui(&mut self, ui: &mut egui::Ui) {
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
                        if let Err(error) = self.doc.set_axis_trigonometric(!trigonometric) {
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
            let path = self
                .doc
                .selected
                .iter()
                .copied()
                .find(|&id| self.doc.can_plot_value_on_path(id));
            if ui
                .button(tr(if path.is_some() {
                    "Plot Value on Path"
                } else {
                    "Plot Value on Axis"
                }))
                .clicked()
            {
                let source = self
                    .doc
                    .selected
                    .iter()
                    .copied()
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
                                Some(
                                    Kind::Segment(_, _)
                                    | Kind::ThreePointArc(..)
                                    | Kind::ArcOnCircle(..)
                                    | Kind::CenterArc(..),
                                ) => "0.5",
                                Some(kind) if crate::editor::is_circle_construction_host(kind) => {
                                    "0.25"
                                }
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
                            Kind::FunctionDefinition(_)
                                | Kind::ReferencedFunction(_, _)
                                | Kind::DerivativeFunction(_, _)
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
                                Kind::FunctionDefinition(_)
                                    | Kind::ReferencedFunction(_, _)
                                    | Kind::DerivativeFunction(_, _)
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
    }
}
