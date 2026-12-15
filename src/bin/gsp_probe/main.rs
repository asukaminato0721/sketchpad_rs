//! Headless probes for comparing original Sketchpad files with port output.

mod replay;

use sketchpad_rs::document::{Document, EditRestriction, Kind, Record, records};
#[cfg(feature = "desktop")]
use sketchpad_rs::document::Point;
#[cfg(feature = "desktop")]
use sketchpad_rs::render::{Viewport, svg_page};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

fn usage() -> String {
    format!(
        "Usage: gsp_probe inspect FILE | diff BEFORE AFTER | verify FILE... | coverage FILE_OR_DIRECTORY... | demo OUTPUT.gsp [1..{}] | replay SCRIPT | svg INPUT.gsp OUTPUT.svg",
        sketchpad_rs::demo::GEOMETRY_STEPS
    )
}

fn read(path: &str) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("{path}: {error}"))
}

fn inspect(path: &str) -> Result<(), String> {
    let bytes = read(path)?;
    let entries = records(&bytes)?;
    println!("{path}: {} bytes, {} records", bytes.len(), entries.len());
    for (index, entry) in entries.iter().enumerate() {
        println!(
            "{index:4} {:#08x} kind={:#06x} payload={}",
            entry.start,
            entry.kind,
            entry.data.len()
        );
    }
    let document = Document::from_bytes(&bytes, None)?;
    println!(
        "{} page(s), {} object(s), partial_view={}, edit_restriction={:?}",
        document.page_count,
        document.objects().len(),
        document.partial_view,
        document.edit_restriction()
    );
    for definition in document.custom_transform_definitions() {
        println!(
            "custom transform {:?}: point {} -> point {}",
            definition.name(),
            definition.seed(),
            definition.output()
        );
    }
    for object in document.objects() {
        let label = object.label.as_ref().and_then(|label| {
            label
                .name_utf8()
                .ok()
                .map(|name| (name, label.visible(), label.offset()))
        });
        println!(
            "object {:4} page {:2} visible={} label={label:?} {:?}",
            object.id,
            object.page + 1,
            object.visible,
            object.kind
        );
    }
    for tool in document.embedded_tools()? {
        println!(
            "embedded tool {:?}: {} prototype object(s), inputs={:?}, complete={}",
            tool.name,
            tool.object_codes.len(),
            tool.input_ids,
            tool.complete
        );
    }

    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    let mut out = bytes
        .iter()
        .take(24)
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ");
    if bytes.len() > 24 {
        out.push_str(" ...");
    }
    out
}

fn compare_payload(before: &[u8], after: &[u8], offset: usize) {
    if before.len() != after.len() {
        println!("    length {} -> {}", before.len(), after.len());
        println!("    before: {}", hex(before));
        println!("    after:  {}", hex(after));
        return;
    }
    let mut i = 0;
    let mut ranges = 0;
    while i < before.len() {
        if before[i] == after[i] {
            i += 1;
            continue;
        }
        let start = i;
        while i < before.len() && before[i] != after[i] {
            i += 1;
        }
        println!(
            "    payload +{start:#x} (file {:#x}), {} byte(s): {} -> {}",
            offset + start,
            i - start,
            hex(&before[start..i]),
            hex(&after[start..i])
        );
        ranges += 1;
        if ranges == 32 {
            println!("    ... further byte ranges omitted");
            break;
        }
    }
}

fn record_payload<'a>(bytes: &'a [u8], record: &Record) -> &'a [u8] {
    &bytes[record.data.clone()]
}

fn diff(before_path: &str, after_path: &str) -> Result<(), String> {
    let before = read(before_path)?;
    let after = read(after_path)?;
    let left = records(&before)?;
    let right = records(&after)?;
    println!(
        "{before_path} ({}, {} records) -> {after_path} ({}, {} records)",
        before.len(),
        left.len(),
        after.len(),
        right.len()
    );
    let mut changed = 0;
    for index in 0..left.len().max(right.len()) {
        match (left.get(index), right.get(index)) {
            (Some(a), Some(b)) => {
                let old = record_payload(&before, a);
                let new = record_payload(&after, b);
                if a.kind == b.kind && old == new {
                    continue;
                }
                println!(
                    "record {index}: {:#06x} at {:#x} -> {:#06x} at {:#x}",
                    a.kind, a.start, b.kind, b.start
                );
                if a.kind == b.kind {
                    compare_payload(old, new, a.data.start);
                } else {
                    println!("    before: {}", hex(old));
                    println!("    after:  {}", hex(new));
                }
                changed += 1;
            }
            (Some(a), None) => {
                println!("record {index}: removed {:#06x} at {:#x}", a.kind, a.start);
                changed += 1;
            }
            (None, Some(b)) => {
                println!("record {index}: added {:#06x} at {:#x}", b.kind, b.start);
                changed += 1;
            }
            (None, None) => unreachable!(),
        }
    }
    println!("{changed} changed record slot(s)");
    Ok(())
}

fn verify(paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Err(usage());
    }
    let mut failures = 0;
    for path in paths {
        let result = (|| -> Result<(usize, bool), String> {
            let bytes = read(path)?;
            let document = Document::from_bytes(&bytes, None)?;
            if document.encode()? != bytes {
                return Err("round trip changed source bytes".into());
            }
            Ok((document.objects().len(), document.partial_view))
        })();
        match result {
            Ok((count, partial)) => println!("PASS {path}: {count} objects, partial={partial}"),
            Err(error) => {
                eprintln!("FAIL {path}: {error}");
                failures += 1;
            }
        }
    }
    if failures == 0 {
        Ok(())
    } else {
        Err(format!("{failures} document(s) failed"))
    }
}

// Byte retention and object decoding are separate gates. This report makes
// unsupported payload families visible even when every untouched file saves.
fn coverage(paths: &[String]) -> Result<(), String> {
    fn collect(path: &Path, files: &mut BTreeSet<PathBuf>) -> Result<(), String> {
        if path.is_dir() {
            for entry in
                fs::read_dir(path).map_err(|error| format!("{}: {error}", path.display()))?
            {
                let entry = entry.map_err(|error| error.to_string())?;
                let kind = entry.file_type().map_err(|error| error.to_string())?;
                if kind.is_dir() {
                    collect(&entry.path(), files)?;
                } else if kind.is_file()
                    && entry
                        .path()
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("gsp"))
                {
                    files.insert(entry.path());
                }
            }
        } else {
            files.insert(path.to_path_buf());
        }
        Ok(())
    }
    if paths.is_empty() {
        return Err(usage());
    }
    let mut files = BTreeSet::new();
    for path in paths {
        collect(Path::new(path), &mut files)?;
    }
    if files.is_empty() {
        return Err("No .gsp files found".into());
    }
    let mut unsupported: BTreeMap<u16, (usize, BTreeSet<PathBuf>)> = BTreeMap::new();
    let mut prototype_unsupported: BTreeMap<u16, (usize, BTreeSet<PathBuf>)> = BTreeMap::new();
    let (mut full, mut partial, mut objects, mut preserved, mut failures, mut partial_views) =
        (0, 0, 0, 0, 0, 0);
    let mut restrictions: BTreeMap<&'static str, (usize, PathBuf)> = BTreeMap::new();
    let (mut tool_definitions, mut tool_documents, mut tool_slots, mut scene_full) = (0, 0, 0, 0);
    let (mut tool_known, mut tool_complete, mut tool_partial, mut tool_failed) = (0, 0, 0, 0);
    for path in &files {
        let result = (|| -> Result<Document, String> {
            let bytes = fs::read(path).map_err(|error| error.to_string())?;
            let document = Document::from_bytes(&bytes, None)?;
            if document.encode()? == bytes {
                preserved += 1;
            } else {
                return Err("round trip changed source bytes".into());
            }
            Ok(document)
        })();
        match result {
            Ok(document) => {
                partial_views += usize::from(document.partial_view);
                if let Some(restriction) = document.edit_restriction() {
                    let name = match restriction {
                        EditRestriction::UnsupportedObjects => "unsupported objects",
                        EditRestriction::ReadOnlyImages => "read-only image resources",
                        EditRestriction::MultiPageStructure => "multi-page structure",
                        EditRestriction::UnrecognizedRecords => "unrecognized records",
                    };
                    let (count, _) = restrictions
                        .entry(name)
                        .or_insert_with(|| (0, path.clone()));
                    *count += 1;
                }
                let tools = document.embedded_tools()?;
                let prototype_slots: usize = tools.iter().map(|tool| tool.object_codes.len()).sum();
                tool_definitions += tools.len();
                tool_documents += usize::from(!tools.is_empty());
                tool_slots += prototype_slots;
                let mut has_unsupported_tools = false;
                for (index, summary) in tools.iter().enumerate() {
                    let unknown_codes = match document.embedded_tool_document(index) {
                        Ok(prototype) => {
                            let codes: Vec<_> = prototype
                                .objects()
                                .iter()
                                .filter_map(|object| {
                                    if let Kind::Unsupported(code) = object.kind {
                                        Some(code)
                                    } else {
                                        None
                                    }
                                })
                                .collect();
                            tool_known += prototype.objects().len() - codes.len();
                            if prototype.partial_view || !codes.is_empty() {
                                tool_partial += 1;
                            } else {
                                tool_complete += 1;
                            }
                            codes
                        }
                        Err(_) => {
                            // A failed prototype decode does not invalidate the
                            // independently preserved drawing document.
                            tool_failed += 1;
                            summary.object_codes.clone()
                        }
                    };
                    has_unsupported_tools |= !unknown_codes.is_empty();
                    for code in unknown_codes {
                        let (count, examples) = prototype_unsupported.entry(code).or_default();
                        *count += 1;
                        examples.insert(path.clone());
                    }
                }
                let has_unsupported_scene = document
                    .objects()
                    .iter()
                    .any(|object| matches!(object.kind, Kind::Unsupported(_)));
                scene_full += usize::from(!has_unsupported_scene);
                if has_unsupported_scene || has_unsupported_tools {
                    partial += 1;
                } else {
                    full += 1;
                }
                objects += document.objects().len() + prototype_slots;
                for object in document.objects() {
                    if let Kind::Unsupported(code) = object.kind {
                        let (count, examples) = unsupported.entry(code).or_default();
                        *count += 1;
                        examples.insert(path.clone());
                    }
                }
            }
            Err(error) => {
                eprintln!("FAIL {}: {error}", path.display());
                failures += 1;
            }
        }
    }
    println!(
        "Documents: {} total, {full} with all object kinds decoded, {partial} with unsupported objects, {failures} failed",
        files.len()
    );
    println!(
        "Byte-preserving round trips: {preserved}/{}; object slots: {objects}",
        files.len()
    );
    println!(
        "Partial views: {partial_views}/{} (includes multi-page structural edit restrictions)",
        files.len()
    );
    for (reason, (count, example)) in restrictions {
        println!("  {reason}: {count}; first example: {}", example.display());
    }
    println!(
        "Drawing objects: {} slots; {scene_full} documents with all drawing kinds decoded",
        objects - tool_slots
    );
    let tool_unknown = tool_slots - tool_known;
    println!(
        "Embedded tool prototypes: {tool_definitions} definitions in {tool_documents} documents; {tool_slots} slots, {tool_known} decoded, {tool_unknown} undecoded"
    );
    println!(
        "Isolated tool views: {tool_complete} complete, {tool_partial} partial, {tool_failed} failed (separate object and font namespaces)"
    );
    let scene_unsupported: usize = unsupported.values().map(|(count, _)| count).sum();
    println!(
        "Unsupported object slots including tool prototypes: {}",
        scene_unsupported + tool_unknown
    );
    for (heading, counts) in [
        ("Unsupported drawing object codes", unsupported),
        ("Unsupported tool prototype codes", prototype_unsupported),
    ] {
        println!("{heading} (code, objects, documents, first example):");
        let mut families: Vec<_> = counts.into_iter().collect();
        families.sort_by_key(|(code, (count, _))| (std::cmp::Reverse(*count), *code));
        for (code, (count, examples)) in families {
            println!(
                "{code:5} {count:7} {:5} {}",
                examples.len(),
                examples.first().unwrap().display()
            );
        }
    }
    println!("Object decoding does not establish editing or command parity.");
    if failures == 0 {
        Ok(())
    } else {
        Err(format!("{failures} document(s) failed"))
    }
}

fn demo(path: &str, steps: usize) -> Result<(), String> {
    let mut document = sketchpad_rs::demo::geometry_document(steps)?;
    document.save_to(Path::new(path))?;
    println!("{path}: wrote {} objects", document.objects().len());
    Ok(())
}


#[cfg(feature = "desktop")]
fn svg(input: &str, output: &str) -> Result<(), String> {
    let document = Document::open(Path::new(input))?;
    let mut bounds = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for object in document
        .objects()
        .iter()
        .filter(|object| object.visible && object.page == document.active_page)
    {
        if let Kind::PlainText { rect, .. } = &object.kind {
            bounds.0 = bounds.0.min(rect.left.into());
            bounds.1 = bounds.1.min(rect.top.into());
            bounds.2 = bounds.2.max(rect.right.into());
            bounds.3 = bounds.3.max(rect.bottom.into());
        }
        if let Some(point) = document.position(object.id) {
            bounds.0 = bounds.0.min(point.x);
            bounds.1 = bounds.1.min(point.y);
            bounds.2 = bounds.2.max(point.x);
            bounds.3 = bounds.3.max(point.y);
        }
        if let Some((center, radius)) = document.circle_points(object.id) {
            bounds.0 = bounds.0.min(center.x - radius);
            bounds.1 = bounds.1.min(center.y - radius);
            bounds.2 = bounds.2.max(center.x + radius);
            bounds.3 = bounds.3.max(center.y + radius);
        }
        if let Some(points) = document.arc_points(object.id, 128) {
            for point in points {
                bounds.0 = bounds.0.min(point.x);
                bounds.1 = bounds.1.min(point.y);
                bounds.2 = bounds.2.max(point.x);
                bounds.3 = bounds.3.max(point.y);
            }
        }
        if let Some(segments) = document.locus_segments(object.id, 128) {
            for (start, end) in segments {
                for point in [start, end] {
                    bounds.0 = bounds.0.min(point.x);
                    bounds.1 = bounds.1.min(point.y);
                    bounds.2 = bounds.2.max(point.x);
                    bounds.3 = bounds.3.max(point.y);
                }
            }
        }
        if let Some(surfaces) = document
            .mapped_collection_surfaces(object.id, 32)
            .or_else(|| document.locus_surfaces(object.id, 32))
        {
            for point in surfaces.into_iter().flat_map(|surface| surface.points) {
                bounds.0 = bounds.0.min(point.x);
                bounds.1 = bounds.1.min(point.y);
                bounds.2 = bounds.2.max(point.x);
                bounds.3 = bounds.3.max(point.y);
            }
        }
    }
    if !bounds.0.is_finite() {
        bounds = (0., 0., 800., 600.);
    }
    let center = Point {
        x: (bounds.0 + bounds.2) / 2.,
        y: (bounds.1 + bounds.3) / 2.,
    };
    let scale = (900. / (bounds.2 - bounds.0).max(1.))
        .min(660. / (bounds.3 - bounds.1).max(1.))
        .min(8.) as f32;
    let viewport = Viewport {
        rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024., 768.)),
        scale,
        center,
    };
    let content = svg_page(&document, &viewport)?;
    fs::write(output, content).map_err(|error| error.to_string())?;
    println!("exported {output}");
    Ok(())
}

#[cfg(not(feature = "desktop"))]
fn svg(_input: &str, _output: &str) -> Result<(), String> {
    Err("SVG export requires the desktop feature; rebuild without --no-default-features".into())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.as_slice() {
        [command, path] if command == "inspect" => inspect(path),
        [command, before, after] if command == "diff" => diff(before, after),
        [command, paths @ ..] if command == "verify" => verify(paths),
        [command, paths @ ..] if command == "coverage" => coverage(paths),
        [command, path] if command == "demo" => demo(path, sketchpad_rs::demo::GEOMETRY_STEPS),
        [command, path, steps] if command == "demo" => demo(
            path,
            steps.parse().map_err(|_| "demo steps must be an integer")?,
        ),
        [command, path] if command == "replay" => replay::replay(path),
        [command, input, output] if command == "svg" => svg(input, output),
        _ => Err(usage()),
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_and_verify_roundtrip() {
        let dir = std::env::temp_dir().join(format!("gsp_probe_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("demo.gsp");
        let path_str = path.to_string_lossy().into_owned();
        demo(&path_str, sketchpad_rs::demo::GEOMETRY_STEPS).unwrap();
        verify(&[path_str]).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
