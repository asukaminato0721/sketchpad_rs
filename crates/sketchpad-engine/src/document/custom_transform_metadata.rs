use super::Document;
use super::embedded_tools::document_records;
use super::records::{put_record, records, u32_at};
use sketchpad_format::record_kind;

/// A custom-transform definition stored by Native at document level.
///
/// The construction itself is the ordinary object graph between `seed` and
/// `output`; record `0x2331` supplies the name and the two endpoint IDs.
#[derive(Clone, Debug)]
pub struct CustomTransformDefinition {
    name: String,
    seed: usize,
    output: usize,
    suffix: [u8; 3],
}

impl PartialEq for CustomTransformDefinition {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.seed == other.seed && self.output == other.output
    }
}

impl Eq for CustomTransformDefinition {}

impl CustomTransformDefinition {
    pub(super) fn from_remapped(name: &str, seed: usize, output: usize) -> Self {
        Self {
            name: name.to_owned(),
            seed,
            output,
            suffix: [0; 3],
        }
    }

    pub(super) fn with_remapped_ids(&self, seed: usize, output: usize) -> Self {
        Self {
            name: self.name.clone(),
            seed,
            output,
            suffix: self.suffix,
        }
    }

    pub(super) fn parse(payload: &[u8]) -> Option<Self> {
        if payload.len() < 19 || u32_at(payload, 8) != 0 {
            return None;
        }
        let name_len = u32_at(payload, 12) as usize;
        if payload.len() != 19usize.checked_add(name_len)? {
            return None;
        }
        let name = std::str::from_utf8(&payload[16..16 + name_len])
            .ok()?
            .to_owned();
        let seed = u32_at(payload, 0) as usize;
        let output = u32_at(payload, 4) as usize;
        if name.is_empty() || seed == 0 || output == 0 {
            return None;
        }
        let suffix: [u8; 3] = payload[16 + name_len..19 + name_len].try_into().ok()?;
        Some(Self {
            name,
            seed,
            output,
            suffix,
        })
    }

    pub(super) fn encode_payload(&self) -> Vec<u8> {
        let name_bytes = self.name.as_bytes();
        let mut payload = Vec::with_capacity(19 + name_bytes.len());
        payload.extend_from_slice(&(self.seed as u32).to_le_bytes());
        payload.extend_from_slice(&(self.output as u32).to_le_bytes());
        payload.extend_from_slice(&0u32.to_le_bytes());
        payload.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
        payload.extend_from_slice(name_bytes);
        payload.extend_from_slice(&self.suffix);
        payload
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn seed(&self) -> usize {
        self.seed
    }

    pub fn output(&self) -> usize {
        self.output
    }
}

fn validate_transform_name(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.chars().any(char::is_control) {
        return Err("Enter a custom transform name without control characters".into());
    }
    Ok(trimmed.to_owned())
}

impl Document {
    /// Define a persistent custom transform (`0x2331`) mapping `seed` to `output`.
    pub fn define_custom_transform(
        &mut self,
        name: &str,
        seed: usize,
        output: usize,
    ) -> Result<usize, String> {
        if self.page_count != 1 {
            return Err("Custom transform persistence requires a single-page sketch".into());
        }
        let name = validate_transform_name(name)?;
        self.custom_transform_carried(seed, output)?;
        if seed >= output {
            return Err("Custom transform output must be constructed after its seed".into());
        }
        self.checkpoint();
        self.custom_transform_definitions
            .push(CustomTransformDefinition {
                name,
                seed,
                output,
                suffix: [0; 3],
            });
        self.dirty = true;
        Ok(self.custom_transform_definitions.len() - 1)
    }

    /// Rename an existing custom transform definition.
    pub fn rename_custom_transform(&mut self, index: usize, name: &str) -> Result<(), String> {
        let name = validate_transform_name(name)?;
        let current = self
            .custom_transform_definitions
            .get(index)
            .ok_or("Unknown custom transform")?;
        if current.name == name {
            return Ok(());
        }
        self.checkpoint();
        self.custom_transform_definitions[index].name = name;
        self.dirty = true;
        Ok(())
    }

    /// Reorder two custom transform definitions.
    pub fn swap_custom_transforms(&mut self, first: usize, second: usize) -> Result<(), String> {
        let len = self.custom_transform_definitions.len();
        if first >= len || second >= len {
            return Err("Unknown custom transform".into());
        }
        if first == second {
            return Ok(());
        }
        self.checkpoint();
        self.custom_transform_definitions.swap(first, second);
        self.dirty = true;
        Ok(())
    }

    /// Remove a custom transform definition by index.
    pub fn remove_custom_transform(
        &mut self,
        index: usize,
    ) -> Result<CustomTransformDefinition, String> {
        if index >= self.custom_transform_definitions.len() {
            return Err("Unknown custom transform".into());
        }
        self.checkpoint();
        let removed = self.custom_transform_definitions.remove(index);
        self.dirty = true;
        Ok(removed)
    }

    /// Synchronize document-level `0x2331` records with `self.custom_transform_definitions`
    /// after deletion compaction. Leaves untouched files byte-identical.
    pub(super) fn patch_custom_transform_definitions(
        &self,
        bytes: Vec<u8>,
    ) -> Result<Vec<u8>, String> {
        if self.page_count != 1 {
            return Ok(bytes);
        }
        let mut ids = vec![0usize; self.objects.len() + 1];
        let mut next = 0usize;
        for object in &self.objects {
            if !object.deleted {
                next += 1;
                ids[object.id] = next;
            }
        }
        let expected: Vec<CustomTransformDefinition> = self
            .custom_transform_definitions
            .iter()
            .filter_map(|def| {
                let seed = ids.get(def.seed()).copied().unwrap_or(0);
                let output = ids.get(def.output()).copied().unwrap_or(0);
                (seed != 0 && output != 0 && seed < output)
                    .then(|| def.with_remapped_ids(seed, output))
            })
            .collect();

        let rs = records(&bytes)?;
        let existing: Vec<CustomTransformDefinition> = document_records(&rs)
            .filter(|r| r.kind == record_kind::CUSTOM_TRANSFORM)
            .filter_map(|r| CustomTransformDefinition::parse(&bytes[r.data.clone()]))
            .collect();
        let existing_count = document_records(&rs)
            .filter(|r| r.kind == record_kind::CUSTOM_TRANSFORM)
            .count();
        if existing.len() == existing_count && existing == expected {
            return Ok(bytes);
        }

        let mut out = Vec::with_capacity(bytes.len() + expected.len() * 48);
        out.extend_from_slice(&bytes[..4]);
        let mut depth = 0usize;
        let mut inserted = false;
        for (index, record) in rs.iter().enumerate() {
            let end = rs.get(index + 1).map_or(bytes.len(), |r| r.start);
            let is_top_level = depth == 0;
            if record.kind == record_kind::TOOL_CANVAS_START {
                depth += 1;
            } else if record.kind == record_kind::TOOL_CANVAS_END && depth > 0 {
                depth -= 1;
            }
            if is_top_level && record.kind == record_kind::PAGE_END && !inserted {
                for def in &expected {
                    put_record(
                        &mut out,
                        record_kind::CUSTOM_TRANSFORM,
                        &def.encode_payload(),
                    );
                }
                inserted = true;
            }
            if !(is_top_level && record.kind == record_kind::CUSTOM_TRANSFORM) {
                out.extend_from_slice(&bytes[record.start..end]);
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Document, Kind, Point};

    #[test]
    fn custom_transform_definitions_persist_rename_reorder_remove_and_undo() {
        let mut doc = Document::new();
        let seed = doc.add(Kind::Free(Point { x: 100., y: 100. }));
        let anchor = doc.add(Kind::Free(Point { x: 200., y: 100. }));
        let seg1 = doc.add(Kind::Segment(seed, anchor));
        let mid1 = doc.add(Kind::SegmentMidpoint(seg1));
        let seg2 = doc.add(Kind::Segment(seed, mid1));
        let mid2 = doc.add(Kind::SegmentMidpoint(seg2));

        let idx0 = doc.define_custom_transform("Halfway", seed, mid1).unwrap();
        let idx1 = doc.define_custom_transform("Quarter", seed, mid2).unwrap();
        assert_eq!((idx0, idx1), (0, 1));
        doc.rename_custom_transform(0, "Half Step").unwrap();
        doc.swap_custom_transforms(0, 1).unwrap();

        let temp = std::env::temp_dir().join(format!(
            "sketchpad-custom-transform-persist-{}.gsp",
            std::process::id()
        ));
        doc.save_to(&temp).unwrap();
        let mut reopened = Document::open(&temp).unwrap();
        let _ = std::fs::remove_file(&temp);

        assert!(!reopened.partial_view);
        assert_eq!(reopened.custom_transform_definitions().len(), 2);
        assert_eq!(reopened.custom_transform_definitions()[0].name(), "Quarter");
        assert_eq!(
            reopened.custom_transform_definitions()[1].name(),
            "Half Step"
        );

        reopened.remove_custom_transform(0).unwrap();
        assert_eq!(reopened.custom_transform_definitions().len(), 1);
        reopened.undo();
        assert_eq!(reopened.custom_transform_definitions().len(), 2);
        reopened.redo();
        assert_eq!(reopened.custom_transform_definitions().len(), 1);
        assert_eq!(
            reopened.custom_transform_definitions()[0].name(),
            "Half Step"
        );
    }
}
