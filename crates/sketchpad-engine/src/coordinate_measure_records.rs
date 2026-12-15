//! Record support for the point-coordinate measurements observed in Sketchpad 5.
//! Unknown layouts are rejected rather than rewritten.

use sketchpad_format::record_kind;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoordinateMeasureKind {
    Coordinates,
    Abscissa,
    Ordinate,
    /// Legacy code 125: radial coordinate, independent of the displayed grid form.
    GraphCoordinateX,
    /// Legacy code 124: polar angle, displayed in the document's angle unit.
    GraphCoordinateY,
    CoordinateDistance,
}

impl CoordinateMeasureKind {
    pub fn code(self) -> u16 {
        match self {
            Self::Coordinates => 49,
            Self::Abscissa => 65,
            Self::Ordinate => 66,
            Self::GraphCoordinateX => 125,
            Self::GraphCoordinateY => 124,
            Self::CoordinateDistance => 86,
        }
    }
    fn from_code(code: u16) -> Option<Self> {
        match code {
            49 => Some(Self::Coordinates),
            65 => Some(Self::Abscissa),
            66 => Some(Self::Ordinate),
            125 => Some(Self::GraphCoordinateX),
            124 => Some(Self::GraphCoordinateY),
            86 => Some(Self::CoordinateDistance),
            _ => None,
        }
    }
    pub fn reference_count(self) -> usize {
        if self == Self::CoordinateDistance {
            3
        } else {
            2
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenPoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoordinateBasis {
    pub origin: ScreenPoint,
    pub x_unit: ScreenPoint,
    pub y_unit: ScreenPoint,
}

impl CoordinateBasis {
    pub fn coordinates(self, point: ScreenPoint) -> Option<ScreenPoint> {
        let xx = self.x_unit.x - self.origin.x;
        let xy = self.x_unit.y - self.origin.y;
        let yx = self.y_unit.x - self.origin.x;
        let yy = self.y_unit.y - self.origin.y;
        let dx = point.x - self.origin.x;
        let dy = point.y - self.origin.y;
        let determinant = xx.mul_add(yy, -xy * yx);
        let norm = xx.hypot(xy) * yx.hypot(yy);
        if norm == 0.0
            || !norm.is_finite()
            || !determinant.is_finite()
            || determinant.abs() <= 1e-12 * norm
        {
            return None;
        }
        let x = dx.mul_add(yy, -dy * yx) / determinant;
        let y = xx.mul_add(dy, -xy * dx) / determinant;
        (x.is_finite() && y.is_finite()).then_some(ScreenPoint { x, y })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CoordinateMeasureValue {
    Pair(ScreenPoint),
    Scalar(f64),
}

pub fn evaluate(
    kind: CoordinateMeasureKind,
    frame: CoordinateBasis,
    first: ScreenPoint,
    second: Option<ScreenPoint>,
) -> Option<CoordinateMeasureValue> {
    let a = frame.coordinates(first)?;
    match kind {
        CoordinateMeasureKind::Coordinates => Some(CoordinateMeasureValue::Pair(a)),
        CoordinateMeasureKind::Abscissa => Some(CoordinateMeasureValue::Scalar(a.x)),
        CoordinateMeasureKind::Ordinate => Some(CoordinateMeasureValue::Scalar(a.y)),
        CoordinateMeasureKind::GraphCoordinateX => Some(CoordinateMeasureValue::Scalar(a.x)),
        CoordinateMeasureKind::GraphCoordinateY => Some(CoordinateMeasureValue::Scalar(a.y)),
        CoordinateMeasureKind::CoordinateDistance => {
            let b = frame.coordinates(second?)?;
            let distance = (a.x - b.x).hypot(a.y - b.y);
            distance
                .is_finite()
                .then_some(CoordinateMeasureValue::Scalar(distance))
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoordinateMeasurement {
    pub kind: CoordinateMeasureKind,
    /// Point, frame for scalar/pair measurements; point A, point B, frame for distance.
    pub references: Vec<u32>,
    pub visible: bool,
}

use sketchpad_format::{records_from as records, u32_at};

pub fn decode_group(group: &[u8]) -> Result<CoordinateMeasurement, String> {
    let rs = records(group, 0)?;
    if rs.len() < 4
        || rs[0].kind != record_kind::GOBJ_HEADER
        || rs.last().unwrap().kind != record_kind::GOBJ_END
        || rs.last().unwrap().end != group.len()
        || rs[0].data.len() != 28
    {
        return Err("Invalid coordinate measurement group".into());
    }
    let header = &group[rs[0].data.clone()];
    let kind =
        CoordinateMeasureKind::from_code(u16::from_le_bytes(header[..2].try_into().unwrap()))
            .ok_or("Unsupported coordinate measurement code")?;
    let labeled = rs.get(3).is_some_and(|r| r.kind == record_kind::GOBJ_LABEL);
    let style_index = if labeled { 4 } else { 3 };
    let marker_index = rs.len().checked_sub(2).filter(|&index| {
        matches!(
            kind,
            CoordinateMeasureKind::Abscissa
                | CoordinateMeasureKind::Ordinate
                | CoordinateMeasureKind::GraphCoordinateX
                | CoordinateMeasureKind::GraphCoordinateY
        ) && labeled
            && header[6..10] == [7, 0, 51, 0]
            && rs[index].kind == record_kind::GOBJ_AUX_FLAG
            && rs[index].data.is_empty()
    });
    let expected: &[u32] = match kind {
        CoordinateMeasureKind::Coordinates => &[
            record_kind::GOBJ_HEADER,
            record_kind::GOBJ_PARENTS,
            record_kind::RICH_TEXT,
            record_kind::GOBJ_LABEL_STYLE,
            record_kind::GOBJ_END,
        ],
        _ => &[
            record_kind::GOBJ_HEADER,
            record_kind::GOBJ_PARENTS,
            record_kind::AXIS_FORMAT,
            record_kind::GOBJ_LABEL_STYLE,
            record_kind::GOBJ_END,
        ],
    };
    if rs
        .iter()
        .enumerate()
        .filter(|(index, _)| (!labeled || *index != 3) && Some(*index) != marker_index)
        .map(|(_, record)| record.kind)
        .collect::<Vec<_>>()
        != expected
    {
        return Err("Unsupported coordinate measurement record layout".into());
    }
    let refs = &group[rs[1].data.clone()];
    if refs.len() != 4 + kind.reference_count() * 4
        || u32_at(refs, 0) as usize != kind.reference_count()
    {
        return Err("Invalid coordinate measurement references".into());
    }
    let references = (0..kind.reference_count())
        .map(|i| u32_at(refs, 4 + i * 4))
        .collect::<Vec<_>>();
    if references.contains(&0)
        || references[..kind.reference_count() - 1].contains(references.last().unwrap())
    {
        return Err("Invalid coordinate measurement dependency".into());
    }
    let aux = &group[rs[2].data.clone()];
    if kind == CoordinateMeasureKind::Coordinates {
        if aux.len() < 20
            || u32_at(aux, 0) != record_kind::RICH_TEXT
            // Older Native writers exclude a preserved two-byte cache tail
            // from the inner size, as they also do for equation readouts.
            || !matches!(aux.len().checked_sub(u32_at(aux, 4) as usize), Some(0 | 2))
            || u32_at(aux, 8) != 4
        {
            return Err("Unsupported coordinate readout text".into());
        }
    } else if aux.len() != 32
        || aux[..12] != [0xfc, 0x08, 0, 0, 0x16, 0, 0, 0, 4, 0, 0, 0]
        || aux[18..22] != [0x3c, 0x30, 0x3e, 0]
        || u16::from_le_bytes(aux[24..26].try_into().unwrap()) != 6
        || !matches!(
            u16::from_le_bytes(aux[26..28].try_into().unwrap()),
            0 | 1 | 3
        )
        || u16::from_le_bytes(aux[28..30].try_into().unwrap()) > 5
    {
        return Err("Unsupported coordinate measurement format".into());
    }
    // The final presentation word varies in native coordinate records, as in
    // ordinary measurements. Preserve it without using it as geometry data.
    if labeled {
        crate::text_records::LabelAux::parse(&group[rs[3].data.clone()])?;
    }
    let style = &group[rs[style_index].data.clone()];
    if style.len() != 2 {
        return Err("Unsupported coordinate measurement style".into());
    }
    Ok(CoordinateMeasurement {
        kind,
        references,
        visible: u32_at(header, 0) & 0x10000 == 0,
    })
}

fn source(kind: CoordinateMeasureKind) -> &'static [u8] {
    match kind {
        CoordinateMeasureKind::Coordinates => {
            include_bytes!("../../../assets/native_templates/coordinate_measure_menu257.gsp")
        }
        CoordinateMeasureKind::Abscissa => {
            include_bytes!("../../../assets/native_templates/coordinate_measure_menu274.gsp")
        }
        CoordinateMeasureKind::Ordinate => {
            include_bytes!("../../../assets/native_templates/coordinate_measure_menu291.gsp")
        }
        CoordinateMeasureKind::GraphCoordinateX => {
            include_bytes!("../../../assets/native_templates/coordinate_measure_menu274.gsp")
        }
        CoordinateMeasureKind::GraphCoordinateY => {
            include_bytes!("../../../assets/native_templates/coordinate_measure_menu291.gsp")
        }
        CoordinateMeasureKind::CoordinateDistance => {
            include_bytes!("../../../assets/native_templates/coordinate_measure_menu308.gsp")
        }
    }
}

fn last_group(bytes: &[u8]) -> Result<Range<usize>, String> {
    if !bytes.starts_with(b"GSP4") {
        return Err("Expected a GSP4 document".into());
    }
    let rs = records(bytes, 4)?;
    let end = rs
        .iter()
        .rposition(|r| r.kind == record_kind::GOBJ_END)
        .ok_or("No object group")?;
    let start = rs[..end]
        .iter()
        .rposition(|r| r.kind == record_kind::GOBJ_HEADER)
        .ok_or("No object header")?;
    Ok(rs[start].start..rs[end].end)
}

/// Encode the observed default label/layout, patching only object references.
/// IDs are page-local GSP IDs; callers must validate their object kinds.
pub fn encode_group(kind: CoordinateMeasureKind, references: &[u32]) -> Result<Vec<u8>, String> {
    if references.len() != kind.reference_count() || references.contains(&0) {
        return Err("Invalid coordinate measurement references".into());
    }
    let template = source(kind);
    let group = last_group(template)?;
    let mut output = template[group].to_vec();
    let rs = records(&output, 0)?;
    output[rs[0].data.start..rs[0].data.start + 2].copy_from_slice(&kind.code().to_le_bytes());
    let payload = rs[1].data.clone();
    for (i, reference) in references.iter().enumerate() {
        output[payload.start + 4 + i * 4..payload.start + 8 + i * 4]
            .copy_from_slice(&reference.to_le_bytes());
    }
    decode_group(&output)?;
    Ok(output)
}

/// The observed pair readout stores one literal ASCII point name in its rich text.
/// Keep the record lengths fixed; reject names outside that layout.
pub fn set_coordinates_name(group: &mut [u8], name: &str) -> Result<(), String> {
    if decode_group(group)?.kind != CoordinateMeasureKind::Coordinates {
        return Err("Expected a Coordinates readout".into());
    }
    let [letter] = name.as_bytes() else {
        return Err("Coordinates readout requires a one-letter ASCII point name".into());
    };
    if !letter.is_ascii_alphabetic() {
        return Err("Coordinates readout requires a one-letter ASCII point name".into());
    }
    let marker = b"<T1xA>";
    let positions = group
        .windows(marker.len())
        .enumerate()
        .filter(|(_, window)| *window == marker)
        .map(|(at, _)| at)
        .collect::<Vec<_>>();
    if positions.len() != 1 {
        return Err("Coordinates readout name template changed".into());
    }
    group[positions[0] + 4] = *letter;
    decode_group(group)?;
    Ok(())
}

/// A reproducible writer proof against the original nine-object frame fixture.
pub fn encode_on_original_base(
    kind: CoordinateMeasureKind,
    references: &[u32],
) -> Result<Vec<u8>, String> {
    let mut bytes =
        include_bytes!("../../../assets/native_templates/coordinate_measure_base.gsp").to_vec();
    if !bytes.starts_with(b"GSP4") {
        return Err("Invalid base document".into());
    }
    let rs = records(&bytes, 4)?;
    let page = rs
        .iter()
        .find(|r| r.kind == record_kind::PAGE_START)
        .ok_or("No page record")?;
    if u32_at(&bytes, page.data.start + 24) != 9 {
        return Err("Unexpected base object count".into());
    }
    let page_count_offset = page.data.start + 24;
    let link = rs
        .iter()
        .find(|r| r.kind == record_kind::MARKED_COORD_SYSTEM)
        .ok_or("No coordinate-system link")?;
    if u32_at(&bytes, link.data.start) != 9 {
        return Err("Unexpected coordinate-system link".into());
    }
    if references.last() != Some(&9)
        || references[..references.len() - 1]
            .iter()
            .any(|id| !matches!(id, 1 | 2 | 4))
    {
        return Err("References do not belong to the base sketch".into());
    }
    bytes[page_count_offset..page_count_offset + 4].copy_from_slice(&10u32.to_le_bytes());
    let mut inserted = encode_group(kind, references)?;
    inserted.extend_from_slice(&4u32.to_le_bytes());
    inserted.extend_from_slice(&0x2328u32.to_le_bytes());
    inserted.extend_from_slice(&10u32.to_le_bytes());
    bytes.splice(link.start..link.start, inserted);
    Ok(bytes)
}
