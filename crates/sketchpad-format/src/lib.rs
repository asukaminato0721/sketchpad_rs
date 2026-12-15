//! Low-level GSP4 record framing, without document or geometry dependencies.
//! Payload bytes and odd-length alignment remain owned by the caller.

use std::fmt;

/// Named GSP4/GSP5 binary stream record tags, grouped by Sketchpad's internal
/// numeric ranges (900s document/page shell, 1000s canvas framing, 1100s–1300s
/// tables & resources, 2000s `GObj` object group records, 2200s–2400s typed
/// geometry/text/descriptor payloads, 8000s–10000s document metadata & prefs).
pub mod record_kind {
    // 0x0384..0x0387 (900..903): Document & section shell
    pub const DOC_HEADER: u32 = 0x0384;
    pub const DOC_END: u32 = 0x0385;
    pub const PAGE_SHELL_START: u32 = 0x0386;
    pub const TOOL_SHELL_END: u32 = 0x0387;

    // 0x03e8..0x03ef (1000..1007): Canvas & resource section framing
    pub const PAGE_START: u32 = 0x03e8;
    pub const PAGE_END: u32 = 0x03e9;
    pub const TOOL_CANVAS_START: u32 = 0x03ea;
    pub const TOOL_CANVAS_END: u32 = 0x03eb;
    pub const RESOURCE_SECTION_END: u32 = 0x03ef;

    // 0x044c..0x0514 (1100..1300): Titles, font/style tables, tool givens, resources
    pub const SECTION_TITLE: u32 = 0x044c;
    pub const FONT_FAMILY: u32 = 0x04b1;
    pub const TEXT_STYLE: u32 = 0x04b3;
    pub const TOOL_GIVENS: u32 = 0x04b4;
    pub const PICTURE_RESOURCE: u32 = 0x0514;

    // 0x07d0..0x07d8 (2000..2008): GObj object group records
    pub const GOBJ_HEADER: u32 = 0x07d0;
    pub const GOBJ_TOOL_PLACEHOLDER: u32 = 0x07d1;
    pub const GOBJ_PARENTS: u32 = 0x07d2;
    pub const GOBJ_CONSTRAINT: u32 = 0x07d3;
    pub const GOBJ_LABEL: u32 = 0x07d5;
    pub const GOBJ_END: u32 = 0x07d7;
    pub const GOBJ_LABEL_STYLE: u32 = 0x07d8;

    // 0x0898..0x08a8 (2200..2216): Spatial coordinates & boxes
    pub const TEXT_RECT: u32 = 0x0898;
    pub const POINT_COORDS: u32 = 0x0899;
    pub const ACTION_BUTTON_ANCHOR: u32 = 0x08a2;
    pub const NUMBER_BOX: u32 = 0x08a3;
    pub const PICTURE_TRANSFORM: u32 = 0x08a8;

    // 0x08fc..0x0967 (2300..2407): Typed object payloads & page counters
    pub const RICH_TEXT: u32 = 0x08fc;
    pub const PLOT_RANGE: u32 = 0x0902;
    pub const AXIS_FORMAT: u32 = 0x0903;
    pub const GRID_STYLE: u32 = 0x0904;
    pub const GRAPH_UNIT: u32 = 0x0905;
    pub const ACTION_PAYLOAD: u32 = 0x0906;
    pub const CALCULATION_PAYLOAD: u32 = 0x0907;
    pub const ITERATION_DISPLAY: u32 = 0x090a;
    pub const PICTURE_SIZE: u32 = 0x090c;
    pub const TABLE_LAYOUT: u32 = 0x090d;
    pub const ANGLE_MARKER: u32 = 0x090e;
    pub const SEGMENT_MARKER: u32 = 0x090f;
    pub const PARAMETER_COUNTER: u32 = 0x0960;
    pub const MEASUREMENT_COUNTER: u32 = 0x0967;

    // 0x1f44..0x273c (8004..10044): Links, selection, preferences & custom transforms
    pub const PICTURE_LINK: u32 = 0x1f44;
    pub const LAST_MOVED_OBJECT: u32 = 0x2328;
    pub const MARKED_COORD_SYSTEM: u32 = 0x232d;
    pub const GOBJ_AUX_FLAG: u32 = 0x232e;
    pub const TOOL_AUX_METADATA: u32 = 0x232f;
    pub const CUSTOM_TRANSFORM: u32 = 0x2331;
    pub const ANGLE_UNIT_PREF: u32 = 0x273a;
    pub const DEFAULT_TEXT_STYLE: u32 = 0x273c;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatError {
    InvalidHeader,
    StartOutOfBounds,
    TruncatedHeader { offset: usize },
    LengthOverflow,
    TruncatedPayload { offset: usize },
    MissingPadding,
    MissingPageTrailer,
    PayloadOutOfBounds,
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidHeader => f.write_str("Expected a GSP4 document"),
            Self::StartOutOfBounds => f.write_str("Record start is outside the input"),
            Self::TruncatedHeader { offset } => write!(f, "Truncated record at {offset:#x}"),
            Self::LengthOverflow => f.write_str("Record length overflow"),
            Self::TruncatedPayload { offset } => write!(f, "Truncated payload at {offset:#x}"),
            Self::MissingPadding => f.write_str("Missing record padding"),
            Self::MissingPageTrailer => f.write_str("Missing page trailer"),
            Self::PayloadOutOfBounds => f.write_str("Record payload is outside the input"),
        }
    }
}

impl std::error::Error for FormatError {}

impl From<FormatError> for String {
    fn from(error: FormatError) -> Self {
        error.to_string()
    }
}

/// Bounds-checked cursor for reading little-endian values from binary record payloads.
#[derive(Clone, Copy, Debug)]
pub struct ByteReader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> ByteReader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.offset)
    }

    pub fn read_bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.offset.checked_add(len)?;
        let slice = self.bytes.get(self.offset..end)?;
        self.offset = end;
        Some(slice)
    }

    pub fn read_u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.read_bytes(2)?.try_into().ok()?))
    }

    pub fn read_u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.read_bytes(4)?.try_into().ok()?))
    }

    pub fn read_f64(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.read_bytes(8)?.try_into().ok()?))
    }
}

#[derive(Clone, Debug)]
pub struct Record {
    pub kind: u32,
    pub start: usize,
    pub data: std::ops::Range<usize>,
    /// End of the record, including its optional alignment byte.
    pub end: usize,
}

impl Record {
    #[inline]
    pub fn payload<'a>(&self, bytes: &'a [u8]) -> &'a [u8] {
        &bytes[self.data.clone()]
    }

    #[inline]
    pub fn raw<'a>(&self, bytes: &'a [u8]) -> &'a [u8] {
        &bytes[self.start..self.end]
    }

    #[inline]
    pub fn payload_len(&self) -> usize {
        self.data.len()
    }

    #[inline]
    pub fn padding_byte(&self, bytes: &[u8]) -> Option<u8> {
        (self.end > self.data.end).then(|| bytes[self.data.end])
    }
}

pub type PageTitleSlot = (Option<usize>, usize, Option<String>);
pub fn try_u16_at(b: &[u8], i: usize) -> Option<u16> {
    let end = i.checked_add(2)?;
    Some(u16::from_le_bytes(b.get(i..end)?.try_into().ok()?))
}
pub fn try_i16_at(b: &[u8], i: usize) -> Option<i16> {
    let end = i.checked_add(2)?;
    Some(i16::from_le_bytes(b.get(i..end)?.try_into().ok()?))
}
pub fn try_u32_at(b: &[u8], i: usize) -> Option<u32> {
    let end = i.checked_add(4)?;
    Some(u32::from_le_bytes(b.get(i..end)?.try_into().ok()?))
}
pub fn try_f64_at(b: &[u8], i: usize) -> Option<f64> {
    let end = i.checked_add(8)?;
    Some(f64::from_le_bytes(b.get(i..end)?.try_into().ok()?))
}
pub fn u16_at(b: &[u8], i: usize) -> u16 {
    try_u16_at(b, i).expect("u16_at out of bounds")
}
pub fn i16_at(b: &[u8], i: usize) -> i16 {
    try_i16_at(b, i).expect("i16_at out of bounds")
}
pub fn u32_at(b: &[u8], i: usize) -> u32 {
    try_u32_at(b, i).expect("u32_at out of bounds")
}
pub fn f64_at(b: &[u8], i: usize) -> f64 {
    try_f64_at(b, i).expect("f64_at out of bounds")
}
pub fn records_typed(b: &[u8]) -> Result<Vec<Record>, FormatError> {
    if b.len() < 12 || &b[..4] != b"GSP4" {
        return Err(FormatError::InvalidHeader);
    }
    records_from_typed(b, 4)
}
pub fn records(b: &[u8]) -> Result<Vec<Record>, String> {
    records_typed(b).map_err(Into::into)
}

/// Read records from a document or a headerless object group. Offsets remain
/// relative to `b`. An empty group is valid. Payload ranges exclude alignment.
pub fn records_from_typed(b: &[u8], start: usize) -> Result<Vec<Record>, FormatError> {
    if start > b.len() {
        return Err(FormatError::StartOutOfBounds);
    }
    let mut out = Vec::new();
    let mut i = start;
    while i < b.len() {
        if b.len() - i < 8 {
            return Err(FormatError::TruncatedHeader { offset: i });
        }
        let n = u32_at(b, i) as usize;
        let end = (i + 8).checked_add(n).ok_or(FormatError::LengthOverflow)?;
        if end > b.len() {
            return Err(FormatError::TruncatedPayload { offset: i });
        }
        let aligned_end = end.checked_add(n % 2).ok_or(FormatError::LengthOverflow)?;
        if aligned_end > b.len() {
            return Err(FormatError::MissingPadding);
        }
        out.push(Record {
            kind: u32_at(b, i + 4),
            start: i,
            data: i + 8..end,
            end: aligned_end,
        });
        i = aligned_end;
    }
    Ok(out)
}
pub fn records_from(b: &[u8], start: usize) -> Result<Vec<Record>, String> {
    records_from_typed(b, start).map_err(Into::into)
}
pub fn page_title_slots(b: &[u8], rs: &[Record]) -> Result<Vec<PageTitleSlot>, String> {
    let mut slots = Vec::new();
    for (start, _) in rs
        .iter()
        .enumerate()
        .filter(|(_, r)| r.kind == record_kind::PAGE_START)
    {
        let trailer = (start + 1..rs.len())
            .find(|&index| {
                matches!(
                    rs[index].kind,
                    record_kind::PAGE_START | record_kind::PAGE_END
                )
            })
            .filter(|&index| rs[index].kind == record_kind::PAGE_END)
            .ok_or(FormatError::MissingPageTrailer)?;
        let title =
            (start + 1..trailer).find(|&index| rs[index].kind == record_kind::SECTION_TITLE);
        let name = match title {
            Some(index) => {
                let payload = b
                    .get(rs[index].data.clone())
                    .ok_or(FormatError::PayloadOutOfBounds)?;
                let end = payload
                    .iter()
                    .position(|byte| *byte == 0)
                    .unwrap_or(payload.len());
                Some(String::from_utf8_lossy(&payload[..end]).into_owned())
            }
            None => None,
        };
        slots.push((title, trailer, name));
    }
    Ok(slots)
}
pub fn put_record(out: &mut Vec<u8>, kind: u32, data: &[u8]) {
    let len = u32::try_from(data.len()).expect("GSP4 record payload exceeds u32::MAX");
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(data);
    if !data.len().is_multiple_of(2) {
        out.push(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headerless_groups_use_document_framing_and_preserve_padding() {
        let mut bytes = Vec::new();
        put_record(&mut bytes, 0x1234, &[1, 2, 3]);
        *bytes.last_mut().unwrap() = 0xa5;
        put_record(&mut bytes, 0x5678, &[4, 5]);
        let parsed = records_from(&bytes, 0).unwrap();
        assert_eq!(parsed[0].data, 8..11);
        assert_eq!(parsed[0].end, 12);
        assert_eq!(bytes[parsed[0].end - 1], 0xa5);
        assert_eq!(parsed[1].start, 12);
        assert_eq!(parsed[1].end, bytes.len());
        assert_eq!(records_from(&bytes, 12).unwrap()[0].data, 20..22);
        assert!(records_from(&[], 0).unwrap().is_empty());
        assert!(records_from(&bytes, bytes.len() + 1).is_err());
        assert!(records_from(&bytes[..11], 0).is_err());
        assert!(records_from(&bytes[..10], 0).is_err());
        assert!(records_from(&bytes[..7], 0).is_err());
    }

    fn document() -> Vec<u8> {
        let mut bytes = b"GSP4".to_vec();
        put_record(&mut bytes, record_kind::PAGE_START, &[]);
        bytes
    }

    #[test]
    fn record_offsets_exclude_padding_and_preserve_unknown_payloads() {
        let mut bytes = document();
        put_record(&mut bytes, 0xdead_beef, &[0x11, 0x22, 0x33]);
        // Imported alignment is opaque and need not be zero.
        bytes[23] = 0xa5;
        put_record(&mut bytes, record_kind::GOBJ_END, &[]);
        let parsed = records(&bytes).unwrap();
        assert_eq!(parsed.len(), 3);
        assert_eq!(
            (parsed[0].kind, parsed[0].start, parsed[0].data.clone()),
            (record_kind::PAGE_START, 4, 12..12)
        );
        assert_eq!(
            (parsed[1].kind, parsed[1].start, parsed[1].data.clone()),
            (0xdead_beef, 12, 20..23)
        );
        assert_eq!(&bytes[parsed[1].data.clone()], &[0x11, 0x22, 0x33]);
        assert_eq!(
            (parsed[2].kind, parsed[2].start, parsed[2].data.clone()),
            (record_kind::GOBJ_END, 24, 32..32)
        );
    }

    #[test]
    fn writer_uses_little_endian_lengths_and_zero_alignment() {
        let mut bytes = b"GSP4".to_vec();
        put_record(&mut bytes, 0x1234_5678, &[9]);
        assert_eq!(&bytes[4..], &[1, 0, 0, 0, 0x78, 0x56, 0x34, 0x12, 9, 0]);
        assert_eq!(records(&bytes).unwrap()[0].data, 12..13);
        let mut even = document();
        put_record(&mut even, 2, &[8, 7]);
        assert_eq!(even.len(), 22);
        assert_eq!(records(&even).unwrap()[1].data, 20..22);
    }

    #[test]
    fn invalid_signature_or_short_document_is_rejected() {
        for length in 0..12 {
            let mut bytes = vec![0; length];
            if length >= 4 {
                bytes[..4].copy_from_slice(b"GSP4");
            }
            assert_eq!(records(&bytes).unwrap_err(), "Expected a GSP4 document");
        }
        let mut bytes = document();
        bytes[..4].copy_from_slice(b"GSP5");
        assert_eq!(records(&bytes).unwrap_err(), "Expected a GSP4 document");
    }

    #[test]
    fn truncated_record_header_reports_its_offset() {
        for tail in 1..8 {
            let mut bytes = document();
            bytes.extend(vec![0; tail]);
            assert_eq!(records(&bytes).unwrap_err(), "Truncated record at 0xc");
        }
    }

    #[test]
    fn truncated_or_oversized_payload_is_rejected_without_reading_past_end() {
        for length in [4, u32::MAX] {
            let mut bytes = document();
            bytes.extend(length.to_le_bytes());
            bytes.extend(record_kind::GOBJ_CONSTRAINT.to_le_bytes());
            bytes.extend([1, 2]);
            assert_eq!(records(&bytes).unwrap_err(), "Truncated payload at 0xc");
        }
    }

    #[test]
    fn missing_odd_alignment_is_distinct_from_truncated_payload() {
        let mut bytes = document();
        put_record(&mut bytes, record_kind::GOBJ_CONSTRAINT, &[1]);
        bytes.pop();
        assert_eq!(records(&bytes).unwrap_err(), "Missing record padding");
        bytes.pop();
        assert_eq!(records(&bytes).unwrap_err(), "Truncated payload at 0xc");
    }

    #[test]
    fn page_titles_stop_at_nul_and_require_each_page_trailer() {
        let mut bytes = document();
        put_record(&mut bytes, record_kind::SECTION_TITLE, b"first\0opaque");
        put_record(&mut bytes, record_kind::PAGE_END, &[]);
        put_record(&mut bytes, record_kind::PAGE_START, &[]);
        put_record(&mut bytes, record_kind::PAGE_END, &[]);
        let rs = records(&bytes).unwrap();
        assert_eq!(
            page_title_slots(&bytes, &rs).unwrap(),
            vec![(Some(1), 2, Some("first".into())), (None, 4, None)]
        );
        bytes.truncate(rs[4].start);
        assert_eq!(
            page_title_slots(&bytes, &records(&bytes).unwrap()).unwrap_err(),
            "Missing page trailer"
        );
        let mut nested = document();
        put_record(&mut nested, record_kind::PAGE_START, &[]);
        put_record(&mut nested, record_kind::PAGE_END, &[]);
        assert_eq!(
            page_title_slots(&nested, &records(&nested).unwrap()).unwrap_err(),
            "Missing page trailer"
        );
    }

    #[test]
    fn scalar_reads_preserve_little_endian_bits_and_signed_zero() {
        let mut bytes = vec![0xaa; 3];
        bytes.extend(0x1234_5678u32.to_le_bytes());
        bytes.extend((-0.0f64).to_le_bytes());
        assert_eq!(u32_at(&bytes, 3), 0x1234_5678);
        assert_eq!(f64_at(&bytes, 7).to_bits(), (-0.0f64).to_bits());
        assert_eq!(try_u32_at(&bytes, bytes.len()), None);
        assert_eq!(try_f64_at(&bytes, bytes.len().saturating_sub(4)), None);
        assert_eq!(try_u32_at(&bytes, usize::MAX), None);
        let mut reader = ByteReader::new(&bytes[3..]);
        assert_eq!(reader.read_u32(), Some(0x1234_5678));
        assert_eq!(
            reader.read_f64().map(f64::to_bits),
            Some((-0.0f64).to_bits())
        );
        assert_eq!(reader.remaining(), 0);
        assert_eq!(reader.read_u16(), None);
    }

    #[test]
    fn page_title_slots_rejects_out_of_bounds_record() {
        let fake_records = vec![
            Record {
                kind: 0x03e8,
                start: 4,
                data: 12..12,
                end: 12,
            },
            Record {
                kind: 0x044c,
                start: 12,
                data: 20..999,
                end: 1000,
            },
            Record {
                kind: 0x03e9,
                start: 1000,
                data: 1008..1008,
                end: 1008,
            },
        ];
        assert!(page_title_slots(b"GSP412345678", &fake_records).is_err());
    }
}
