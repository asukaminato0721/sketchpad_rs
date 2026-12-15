use super::{Document, DocumentSnapshot, Object, ObjectStore};
use std::sync::Arc;

const MAX_UNDO_HISTORY: usize = 256;

impl Document {
    fn push_undo_snapshot(undo: &mut Vec<DocumentSnapshot>, snapshot: DocumentSnapshot) {
        if undo.len() >= MAX_UNDO_HISTORY {
            let excess = undo.len() + 1 - MAX_UNDO_HISTORY;
            undo.drain(..excess);
        }
        undo.push(snapshot);
    }
    pub fn objects(&self) -> &ObjectStore {
        &self.objects
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// Apply one operation to an isolated candidate. Failure leaves this document
    /// unchanged. Nested operations share the outer operation's undo record.
    pub fn transaction<T>(
        &mut self,
        edit: impl FnOnce(&mut Document) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut candidate = self.clone_for_evaluation();
        candidate.refresh_measurement_names();
        candidate.history_suspended = true;
        candidate.dirty = true;
        let result = edit(&mut candidate)?;
        candidate.history_suspended = self.history_suspended;
        if !self.history_suspended {
            let mut snapshot = self.snapshot();
            if (!Arc::ptr_eq(&candidate.original, &self.original)
                && candidate.original != self.original)
                || candidate.source_count != self.source_count
                || candidate.image_read_only != self.image_read_only
            {
                snapshot.source = Some((
                    Arc::clone(&self.original),
                    self.source_count,
                    self.image_read_only,
                ));
            }
            candidate.undo = std::mem::take(&mut self.undo);
            Self::push_undo_snapshot(&mut candidate.undo, snapshot);
            candidate.redo.clear();
        } else {
            candidate.undo = std::mem::take(&mut self.undo);
            candidate.redo = std::mem::take(&mut self.redo);
        }
        candidate.dirty = true;
        *self = candidate;
        Ok(result)
    }

    /// Edit one object by its positive ID. Object identity cannot change.
    /// Native save validation still determines which constructions can be saved.
    pub fn edit_object(&mut self, id: usize, edit: impl FnOnce(&mut Object)) -> Result<(), String> {
        let slot = id.checked_sub(1).ok_or("Invalid object ID")?;
        let mut object = self
            .objects
            .get(slot)
            .ok_or("Object does not exist")?
            .clone();
        edit(&mut object);
        if object.id != id {
            return Err("An object edit cannot change its ID".into());
        }
        if object == self.objects[slot] {
            return Ok(());
        }
        self.checkpoint();
        *self.objects.edit(slot) = object;
        self.dirty = true;
        Ok(())
    }

    fn snapshot(&self) -> DocumentSnapshot {
        DocumentSnapshot {
            objects: self.objects.clone(),
            merge_aliases: self.merge_aliases.clone(),
            measurement_names: self.measurement_names.clone(),
            snap_points: self.snap_points.clone(),
            grid_dotted: self.grid_dotted.clone(),
            grid_form: self.grid_form.clone(),
            page_names: self.page_names.clone(),
            angle_unit_radians: self.angle_unit_radians,
            marked_coordinate_system: self.marked_coordinate_system.clone(),
            frame_styles: self.frame_styles.clone(),
            run_font_families: self.run_font_families.clone(),
            last_moved_object: self.last_moved_object,
            custom_transform_definitions: self.custom_transform_definitions.clone(),
            page_count: self.page_count,
            active_page: self.active_page,
            safe_structure: self.safe_structure,
            partial_view: self.partial_view,
            source: None,
        }
    }
    fn restore_snapshot(&mut self, snapshot: DocumentSnapshot) -> DocumentSnapshot {
        let mut previous = self.snapshot();
        let page_count_changed = self.page_count != snapshot.page_count;
        self.objects = snapshot.objects;
        self.merge_aliases = snapshot.merge_aliases;
        self.measurement_names = snapshot.measurement_names;
        self.snap_points = snapshot.snap_points;
        self.grid_dotted = snapshot.grid_dotted;
        self.grid_form = snapshot.grid_form;
        self.page_names = snapshot.page_names;
        self.angle_unit_radians = snapshot.angle_unit_radians;
        self.marked_coordinate_system = snapshot.marked_coordinate_system;
        self.frame_styles = snapshot.frame_styles;
        self.run_font_families = snapshot.run_font_families;
        self.last_moved_object = snapshot.last_moved_object;
        self.custom_transform_definitions = snapshot.custom_transform_definitions;
        self.page_count = snapshot.page_count;
        self.active_page = snapshot.active_page;
        self.safe_structure = snapshot.safe_structure;
        self.partial_view = snapshot.partial_view;
        if let Some((source, count, read_only)) = snapshot.source {
            previous.source = Some((
                std::mem::replace(&mut self.original, source),
                std::mem::replace(&mut self.source_count, count),
                std::mem::replace(&mut self.image_read_only, read_only),
            ));
        }
        if page_count_changed {
            self.selected.clear();
        }
        self.dirty = true;
        previous
    }
    pub fn checkpoint(&mut self) {
        self.refresh_measurement_names();
        self.dirty = true;
        if self.history_suspended {
            return;
        }
        let snapshot = self.snapshot();
        Self::push_undo_snapshot(&mut self.undo, snapshot);
        self.redo.clear();
    }
    pub(super) fn checkpoint_structure(&mut self) {
        self.refresh_measurement_names();
        self.dirty = true;
        if self.history_suspended {
            return;
        }
        let mut snapshot = self.snapshot();
        snapshot.source = Some((
            Arc::clone(&self.original),
            self.source_count,
            self.image_read_only,
        ));
        Self::push_undo_snapshot(&mut self.undo, snapshot);
        self.redo.clear();
    }
    pub fn undo(&mut self) {
        if let Some(snapshot) = self.undo.pop() {
            let previous = self.restore_snapshot(snapshot);
            self.redo.push(previous);
        }
    }
    pub fn redo(&mut self) {
        if let Some(snapshot) = self.redo.pop() {
            let previous = self.restore_snapshot(snapshot);
            self.undo.push(previous);
        }
    }
}
