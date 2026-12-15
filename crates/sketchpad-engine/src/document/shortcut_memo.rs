//! Content-addressed Shortcut Memoization inspired by Chordata (arXiv:2603.19560).
//!
//! Instead of rebuilding expensive derived geometry (loci, function plots,
//! parametric curves, fractal iterations) from scratch whenever a structural
//! edit invalidates the static dependency program, this table maps a 128-bit
//! canonical fingerprint of `(query, resolution, transitive dependency cone,
//! bit-exact input coordinates/values, document evaluation settings)` directly
//! to the immutable `Geometry` output plus its verified SAC input footprint.
//!
//! Safety-by-construction invariants:
//! - Only consulted in top-level views (never when transient seed/frozen
//!   overrides are active in an `EvaluationContext`).
//! - Key construction uses exclusively untracked object-store accessors so it
//!   never perturbs active SAC observation frames.
//! - On a cache miss, a result is inserted ONLY if the exact transitive SAC
//!   input footprint recorded during evaluation is completely covered by the
//!   hashed cone and environment (no out-of-cone `Input::Object`, no
//!   `Input::Objects`, and no `Input::Scope` cycle fallback).
//! - Uses `f64::to_bits()` for coordinates/values so `-0.0` and `+0.0` remain
//!   strictly distinct (matching `sac_evaluation::ExactEq`).
//! - Bounded by an LRU cache so memory stays strictly capped across long
//!   interactive editing sessions.

use super::geometry_cache::GeometryQuery;
use super::sac_evaluation::{Geometry, Input};
use super::{Document, Kind};
use lru::LruCache;
use rustc_hash::FxHasher;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};

const DEFAULT_SHORTCUT_CAPACITY: usize = 512;

/// 128-bit content-addressed shortcut key combining two independent 64-bit
/// hashers (`FxHasher` and FNV-1a-64) without heap allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ShortcutKey(u64, u64);

#[derive(Clone, Debug)]
pub(super) struct ShortcutEntry {
    pub value: Option<Geometry>,
    pub inputs: Arc<[Input]>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ShortcutStats {
    pub hits: u64,
    pub misses: u64,
}

struct TableInner {
    entries: LruCache<ShortcutKey, ShortcutEntry>,
    stats: ShortcutStats,
}

/// Thread-safe, bounded shortcut memoization table shared across evaluated
/// document views and structural edits.
#[derive(Clone)]
pub(super) struct ShortcutTable(Arc<Mutex<TableInner>>);

impl std::fmt::Debug for ShortcutTable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShortcutTable").finish_non_exhaustive()
    }
}

impl Default for ShortcutTable {
    fn default() -> Self {
        Self::with_capacity(DEFAULT_SHORTCUT_CAPACITY)
    }
}

impl ShortcutTable {
    pub(super) fn with_capacity(capacity: usize) -> Self {
        let cap = NonZeroUsize::new(capacity.max(1)).expect("non-zero capacity");
        Self(Arc::new(Mutex::new(TableInner {
            entries: LruCache::new(cap),
            stats: ShortcutStats::default(),
        })))
    }

    pub(super) fn get(&self, key: ShortcutKey) -> Option<ShortcutEntry> {
        let mut inner = self.0.lock().ok()?;
        let found = inner.entries.get(&key).cloned();
        if found.is_some() {
            inner.stats.hits += 1;
        } else {
            inner.stats.misses += 1;
        }
        found
    }

    pub(super) fn insert(&self, key: ShortcutKey, entry: ShortcutEntry) {
        if let Ok(mut inner) = self.0.lock() {
            inner.entries.put(key, entry);
        }
    }

    #[cfg(test)]
    pub(super) fn stats(&self) -> ShortcutStats {
        self.0.lock().map(|inner| inner.stats).unwrap_or_default()
    }
}

/// Zero-allocation dual 64-bit hasher (`FxHasher` + FNV-1a-64) that also
/// implements `fmt::Write` for hashing complex `Debug` definitions without
/// creating temporary `String`s.
struct DualHasher {
    fx: FxHasher,
    fnv: u64,
}

impl DualHasher {
    fn new() -> Self {
        Self {
            fx: FxHasher::default(),
            fnv: 0xcbf2_9ce4_8422_2325,
        }
    }

    fn write_bytes(&mut self, bytes: &[u8]) {
        self.fx.write(bytes);
        for &byte in bytes {
            self.fnv ^= u64::from(byte);
            self.fnv = self.fnv.wrapping_mul(0x0100_0000_01b3);
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.write_bytes(&value.to_le_bytes());
    }

    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }

    fn write_f64_bits(&mut self, value: f64) {
        self.write_u64(value.to_bits());
    }

    fn write_bool(&mut self, value: bool) {
        self.write_bytes(&[u8::from(value)]);
    }

    fn finish(self) -> ShortcutKey {
        ShortcutKey(self.fx.finish(), self.fnv)
    }
}

impl std::fmt::Write for DualHasher {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.write_bytes(s.as_bytes());
        Ok(())
    }
}

fn push_cone(doc: &Document, cone: &mut BTreeSet<usize>, seeds: impl IntoIterator<Item = usize>) {
    let mut stack: Vec<usize> = seeds.into_iter().collect();
    while let Some(id) = stack.pop() {
        if cone.insert(id)
            && let Some(slot) = id.checked_sub(1)
            && let Some(obj) = doc.objects.get_untracked(slot)
        {
            for dep in obj.kind.dependencies() {
                if !cone.contains(&dep) {
                    stack.push(dep);
                }
            }
            if let Some(host) = obj.midpoint_host
                && !cone.contains(&host)
            {
                stack.push(host);
            }
        }
    }
}

/// Collect the transitive dependency cone of `root_id` (plus coordinate
/// systems on the same page and batch dependents for `ColorizedPolygonBatch`)
/// and build its 128-bit `ShortcutKey`.
///
/// Uses exclusively untracked object-store reads so active SAC frames are
/// never polluted.
pub(super) fn geometry_shortcut_key(
    doc: &Document,
    root_id: usize,
    query: GeometryQuery,
    resolution: usize,
) -> Option<(ShortcutKey, BTreeSet<usize>)> {
    let root = doc.objects.get_untracked(root_id.checked_sub(1)?)?;
    let mut cone = BTreeSet::new();
    let mut initial = vec![root_id];

    if query == GeometryQuery::ColorizedPolygonBatch {
        for obj in doc.objects.untracked_iter() {
            if !obj.deleted && obj.page == root.page && obj.kind.dependencies().contains(&root_id) {
                initial.push(obj.id);
            }
        }
    }

    // Include every coordinate system registered on the page (and marked frame)
    // so plots/axes/calculated coordinates stay completely covered.
    if let Some(Some(frame_id)) = doc.marked_coordinate_system.get(root.page) {
        initial.push(*frame_id);
    }
    let coord_slots = doc.objects.coordinate_system_slots_untracked();
    for &slot in coord_slots.iter() {
        if let Some(obj) = doc.objects.get_untracked(slot)
            && obj.page == root.page
        {
            initial.push(obj.id);
        }
    }

    push_cone(doc, &mut cone, initial);

    let mut hasher = DualHasher::new();
    let mut query_hasher = FxHasher::default();
    query.hash(&mut query_hasher);
    hasher.write_u64(query_hasher.finish());
    hasher.write_usize(resolution);
    hasher.write_usize(root_id);
    hasher.write_usize(root.page);
    hasher.write_bool(doc.angle_unit_radians);
    hasher.write_usize(
        doc.marked_coordinate_system
            .get(root.page)
            .copied()
            .flatten()
            .unwrap_or(0),
    );
    hasher.write_usize(coord_slots.len());
    for &slot in coord_slots.iter() {
        hasher.write_usize(slot);
    }
    if let Some(form) = doc.grid_form.get(root.page) {
        let _ = write!(&mut hasher, "{form:?}");
    }
    if !doc.merge_aliases.is_empty() {
        let _ = write!(&mut hasher, "{:?}", doc.merge_aliases);
    }
    if !doc.custom_transform_definitions.is_empty() {
        let _ = write!(&mut hasher, "{:?}", doc.custom_transform_definitions);
    }

    hasher.write_usize(cone.len());
    for &id in &cone {
        hasher.write_usize(id);
        if let Some(obj) = id
            .checked_sub(1)
            .and_then(|slot| doc.objects.get_untracked(slot))
        {
            hasher.write_bool(true);
            hasher.write_usize(obj.page);
            hasher.write_bool(obj.visible);
            hasher.write_bool(obj.deleted);
            hasher.write_bool(obj.presentation_suppressed);
            if let Some(style) = obj.visual_style {
                hasher.write_bool(true);
                let _ = write!(&mut hasher, "{style:?}");
            } else {
                hasher.write_bool(false);
            }
            if let Some(pres) = obj.plot_presentation {
                let _ = write!(&mut hasher, "{pres:?}");
            }
            hasher.write_bool(obj.iteration_final_only);
            if let Some(order) = obj.interior_order {
                hasher.write_u64(order as u64);
            }
            if let Some(frame_style) = doc.frame_styles.get(&id) {
                let _ = write!(&mut hasher, "{frame_style:?}");
            }
            hash_kind_bit_exact(&mut hasher, &obj.kind);
        } else {
            hasher.write_bool(false);
        }
    }

    Some((hasher.finish(), cone))
}

/// Soundness check: verify that every SAC input observed during the query's
/// evaluation is completely covered by `cone` and the hashed document settings.
///
/// Slot/frozen inputs (`Point`, `Number`, `Straight`, ..., `Frozen`) are only
/// observed with empty slots because the shortcut table is never queried or
/// populated when `EvaluationContext::has_scoped_overrides()` is true.
pub(super) fn is_footprint_covered(cone: &BTreeSet<usize>, inputs: &[Input]) -> bool {
    inputs.iter().all(|input| match *input {
        Input::Object(slot) => cone.contains(&(slot + 1)),
        Input::MappedElementValidity(id)
        | Input::Frozen(id)
        | Input::Point(id)
        | Input::Number(id)
        | Input::Straight(id)
        | Input::Circle(id)
        | Input::Polygon(id)
        | Input::Arc(id)
        | Input::Frame(id) => cone.contains(&id),
        Input::CoordinateSystems | Input::Validation | Input::Length => true,
        Input::Objects | Input::Scope => false,
    })
}

fn hash_kind_bit_exact(hasher: &mut DualHasher, kind: &Kind) {
    match kind {
        Kind::Free(p) => {
            hasher.write_bytes(b"Free");
            hasher.write_f64_bits(p.x);
            hasher.write_f64_bits(p.y);
        }
        Kind::PointOnSegment(h, t) => {
            hasher.write_bytes(b"PosSeg");
            hasher.write_usize(*h);
            hasher.write_f64_bits(*t);
        }
        Kind::PointOnRay(h, t) => {
            hasher.write_bytes(b"PosRay");
            hasher.write_usize(*h);
            hasher.write_f64_bits(*t);
        }
        Kind::PointOnLine(h, t) => {
            hasher.write_bytes(b"PosLine");
            hasher.write_usize(*h);
            hasher.write_f64_bits(*t);
        }
        Kind::PointOnCircle(h, a, b) => {
            hasher.write_bytes(b"PosCirc");
            hasher.write_usize(*h);
            hasher.write_f64_bits(*a);
            hasher.write_f64_bits(*b);
        }
        Kind::PointOnArc(h, t) => {
            hasher.write_bytes(b"PosArc");
            hasher.write_usize(*h);
            hasher.write_f64_bits(*t);
        }
        Kind::PointOnPolygon(h, edge, t) => {
            hasher.write_bytes(b"PosPoly");
            hasher.write_usize(*h);
            hasher.write_usize(*edge);
            hasher.write_f64_bits(*t);
        }
        Kind::PointOnCurve(h, t) => {
            hasher.write_bytes(b"PosCurve");
            hasher.write_usize(*h);
            hasher.write_f64_bits(*t);
        }
        Kind::PointOnSector(h, t) => {
            hasher.write_bytes(b"PosSec");
            hasher.write_usize(*h);
            hasher.write_f64_bits(*t);
        }
        Kind::PointOnCircularSegment(h, t) => {
            hasher.write_bytes(b"PosCSeg");
            hasher.write_usize(*h);
            hasher.write_f64_bits(*t);
        }
        Kind::Parameter(group) => {
            hasher.write_bytes(b"Param");
            hasher.write_f64_bits(group.value());
            let _ = write!(hasher, "{group:?}");
        }
        other => {
            let _ = write!(hasher, "{other:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Document, EvaluationCache, Kind, Point};
    use crate::function_records::SimpleFunction;

    #[test]
    fn shortcut_memoization_reuses_locus_and_plot_across_structural_edits_and_undo() {
        let mut doc = Document::new();
        let a = doc.add(Kind::Free(Point { x: 100., y: 200. }));
        let b = doc.add(Kind::Free(Point { x: 300., y: 200. }));
        let seg = doc.add(Kind::Segment(a, b));
        let driver = doc.add(Kind::PointOnSegment(seg, 0.3));
        let top = doc.add(Kind::Free(Point { x: 200., y: 80. }));
        let mid = doc.add(Kind::Midpoint(driver, top));
        let locus = doc.add(Kind::Locus(vec![mid, seg, driver], 64));

        let expr = SimpleFunction::parse("x^2").unwrap();
        let _plot = doc
            .plot_new_function(expr, Point { x: 200., y: 200. })
            .unwrap();

        let mut cache = EvaluationCache::default();
        let view1 = cache.evaluate(&doc);
        let strokes1 = view1.locus_styled_strokes(locus, 32).unwrap();
        let after_first = cache.shortcut_stats();
        assert_eq!(after_first.hits, 0);
        assert!(after_first.misses >= 1);

        // Structural edit: add an unrelated point & segment (breaks topology_matches!).
        let p_extra = doc.add(Kind::Free(Point { x: 450., y: 450. }));
        let q_extra = doc.add(Kind::Free(Point { x: 500., y: 450. }));
        doc.add(Kind::Segment(p_extra, q_extra));

        let view2 = cache.evaluate(&doc);
        let strokes2 = view2.locus_styled_strokes(locus, 32).unwrap();
        assert_eq!(strokes1, strokes2);
        let after_structural = cache.shortcut_stats();
        assert!(
            after_structural.hits >= 1,
            "Expected ShortcutTable hit across structural edit, got {after_structural:?}"
        );

        // Now move `top` (inside the locus dependency cone): must recompute!
        doc.move_point_with_history(top, Point { x: 200., y: 20. });
        let view3 = cache.evaluate(&doc);
        let strokes3 = view3.locus_styled_strokes(locus, 32).unwrap();
        assert_ne!(strokes1, strokes3);

        // Undo back to original `top`: hits the previously memorized shortcut!
        doc.undo();
        let view4 = cache.evaluate(&doc);
        let strokes4 = view4.locus_styled_strokes(locus, 32).unwrap();
        assert_eq!(strokes1, strokes4);
        assert!(cache.shortcut_stats().hits > after_structural.hits);
    }
}
