//! Byte-oriented editing. Formatting and row widths never affect the payload.

use std::ops::Range;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HexNibble {
    #[default]
    High,
    Low,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HexCursor {
    pub byte_index: usize,
    pub nibble: HexNibble,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HexSelection {
    pub anchor: usize,
    pub end: usize,
}

impl HexSelection {
    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.end)..self.anchor.max(self.end)
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct HexDocument {
    bytes: Vec<u8>,
    cursor: HexCursor,
    selection: Option<HexSelection>,
    pending_nibble: Option<u8>,
}

/// An editing operation whose affected byte range is known before mutation.
pub enum HexEdit<'a> {
    Set(Vec<u8>),
    Insert(&'a [u8]),
    Nibble(u8),
    Delete { backwards: bool },
    Cut,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct HexEditState {
    cursor: HexCursor,
    selection: Option<HexSelection>,
    pending_nibble: Option<u8>,
}

/// Owns only the changed bytes, including state-only half-byte edits.
/// Records must be replayed in order against the document that produced them.
pub struct HexEditRecord {
    start: usize,
    removed: Vec<u8>,
    inserted: Vec<u8>,
    before: HexEditState,
    after: HexEditState,
}

impl HexEditRecord {
    pub fn retained_bytes(&self) -> usize {
        self.removed.capacity() + self.inserted.capacity()
    }

    pub fn undo(&mut self, document: &mut HexDocument) {
        // Navigation after an edit belongs to the state restored by redo.
        self.after = document.edit_state();
        document.bytes.splice(
            self.start..self.start + self.inserted.len(),
            self.removed.iter().copied(),
        );
        document.restore_edit_state(self.before);
    }

    pub fn redo(&mut self, document: &mut HexDocument) {
        self.before = document.edit_state();
        document.bytes.splice(
            self.start..self.start + self.removed.len(),
            self.inserted.iter().copied(),
        );
        document.restore_edit_state(self.after);
    }
}

impl HexDocument {
    fn edit_state(&self) -> HexEditState {
        HexEditState {
            cursor: self.cursor,
            selection: self.selection,
            pending_nibble: self.pending_nibble,
        }
    }

    fn restore_edit_state(&mut self, state: HexEditState) {
        self.cursor = state.cursor;
        self.selection = state.selection;
        self.pending_nibble = state.pending_nibble;
    }

    pub fn edit(&mut self, edit: HexEdit<'_>) -> Option<HexEditRecord> {
        let index = self.cursor.byte_index;
        let range = match &edit {
            HexEdit::Set(_) => 0..self.bytes.len(),
            HexEdit::Cut => self.selection().unwrap_or(0..self.bytes.len()),
            HexEdit::Insert([]) => return None,
            HexEdit::Nibble(nibble) if *nibble > 15 => return None,
            HexEdit::Insert(_) => self.selection().unwrap_or(index..index),
            HexEdit::Nibble(_) => self.selection().unwrap_or_else(|| {
                if self.cursor.nibble == HexNibble::Low && index < self.bytes.len() {
                    index..index + 1
                } else {
                    index..index
                }
            }),
            HexEdit::Delete { backwards } => {
                if self.pending_nibble.is_some() {
                    index..index
                } else if let Some(selection) = self.selection() {
                    selection
                } else if *backwards && index > 0 {
                    index - 1..index
                } else if !backwards && index < self.bytes.len() {
                    index..index + 1
                } else {
                    index..index
                }
            }
        };
        let before = self.edit_state();
        let old_len = self.bytes.len();
        let removed = self.bytes[range.clone()].to_vec();
        match edit {
            HexEdit::Set(bytes) => self.set_bytes(bytes),
            HexEdit::Insert(bytes) => self.insert_bytes(bytes),
            HexEdit::Nibble(nibble) => self.type_nibble(nibble),
            HexEdit::Delete { backwards } => self.delete(backwards),
            HexEdit::Cut => {
                if self.selection().is_none() {
                    self.select_all();
                }
                self.delete(false);
            }
        }
        let inserted_len = self.bytes.len() - (old_len - range.len());
        let inserted = &self.bytes[range.start..range.start + inserted_len];
        let after = self.edit_state();
        if before == after && removed == inserted {
            return None;
        }
        Some(HexEditRecord {
            start: range.start,
            removed,
            inserted: inserted.to_vec(),
            before,
            after,
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn cursor(&self) -> HexCursor {
        self.cursor
    }

    pub fn selection(&self) -> Option<Range<usize>> {
        self.selection
            .map(HexSelection::range)
            .filter(|r| !r.is_empty())
    }

    pub fn pending_nibble(&self) -> Option<u8> {
        self.pending_nibble
    }

    pub fn selection_anchor(&self) -> usize {
        self.selection
            .map_or(self.cursor.byte_index, |selection| selection.anchor)
    }

    pub fn set_bytes(&mut self, bytes: Vec<u8>) {
        *self = Self {
            bytes,
            ..Self::default()
        };
    }

    pub fn move_cursor(&mut self, cursor: HexCursor, extend: bool) {
        let index = cursor.byte_index.min(self.bytes.len());
        if extend {
            let anchor = self.selection.map_or(self.cursor.byte_index, |s| s.anchor);
            self.selection = Some(HexSelection { anchor, end: index });
        } else {
            self.selection = None;
        }
        self.cursor = HexCursor {
            byte_index: index,
            nibble: if index == self.bytes.len() {
                HexNibble::High
            } else {
                cursor.nibble
            },
        };
        self.pending_nibble = None;
    }

    pub fn select_all(&mut self) {
        self.pending_nibble = None;
        self.selection = Some(HexSelection {
            anchor: 0,
            end: self.bytes.len(),
        });
        self.cursor = HexCursor {
            byte_index: self.bytes.len(),
            nibble: HexNibble::High,
        };
    }

    pub fn cancel_selection(&mut self) {
        self.selection = None;
        self.pending_nibble = None;
        self.cursor.nibble = HexNibble::High;
    }

    fn delete_selection(&mut self) -> bool {
        let Some(range) = self.selection() else {
            return false;
        };
        self.bytes.drain(range.clone());
        self.cursor = HexCursor {
            byte_index: range.start,
            nibble: HexNibble::High,
        };
        self.selection = None;
        self.pending_nibble = None;
        true
    }

    pub fn type_nibble(&mut self, nibble: u8) {
        if nibble > 15 {
            return;
        }
        self.delete_selection();
        let index = self.cursor.byte_index;
        match self.cursor.nibble {
            HexNibble::High => {
                // A first nibble is an edit in progress, never a fabricated byte.
                self.pending_nibble = Some(nibble);
                self.cursor.nibble = HexNibble::Low;
            }
            HexNibble::Low => {
                let high = self
                    .pending_nibble
                    .take()
                    .unwrap_or_else(|| self.bytes[index] >> 4);
                let byte = (high << 4) | nibble;
                if index == self.bytes.len() {
                    self.bytes.push(byte);
                } else {
                    self.bytes[index] = byte;
                }
                self.cursor = HexCursor {
                    byte_index: index + 1,
                    nibble: HexNibble::High,
                };
            }
        }
    }

    pub fn insert_bytes(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        self.delete_selection();
        let index = self.cursor.byte_index;
        self.bytes.splice(index..index, bytes.iter().copied());
        self.cursor = HexCursor {
            byte_index: index + bytes.len(),
            nibble: HexNibble::High,
        };
        self.pending_nibble = None;
    }

    pub fn delete(&mut self, backwards: bool) {
        if self.pending_nibble.take().is_some() {
            self.cursor.nibble = HexNibble::High;
            return;
        }
        if self.delete_selection() {
            return;
        }
        let index = self.cursor.byte_index;
        if backwards && index > 0 {
            self.bytes.remove(index - 1);
            self.cursor.byte_index -= 1;
        } else if !backwards && index < self.bytes.len() {
            self.bytes.remove(index);
        }
        self.cursor.nibble = HexNibble::High;
    }

    pub fn selected_bytes(&self) -> &[u8] {
        self.selection()
            .map_or(&self.bytes, |range| &self.bytes[range])
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HexPasteError {
    InvalidFormat,
    IncompleteByte,
}

/// Accept plain pairs, comma/whitespace-separated pairs, 0x pairs and escaped
/// pairs. Validate the entire input before an editor mutates its document.
pub fn parse_hex_paste(text: &str) -> Result<Vec<u8>, HexPasteError> {
    let input = text.as_bytes();
    let mut digits = Vec::new();
    let mut i = 0;
    while i < input.len() {
        let ch = input[i];
        if ch.is_ascii_whitespace() || ch == b',' {
            if !digits.len().is_multiple_of(2) {
                return Err(HexPasteError::IncompleteByte);
            }
            i += 1;
            continue;
        }
        let prefixed = input[i..].starts_with(b"0x")
            || input[i..].starts_with(b"0X")
            || input[i..].starts_with(b"\\x")
            || input[i..].starts_with(b"\\X");
        if prefixed {
            if !digits.len().is_multiple_of(2) {
                return Err(HexPasteError::IncompleteByte);
            }
            i += 2;
            let pair = input.get(i..i + 2).ok_or(HexPasteError::IncompleteByte)?;
            for &digit in pair {
                digits.push(hex_digit(digit).ok_or(HexPasteError::InvalidFormat)?);
            }
            i += 2;
            if i < input.len()
                && input[i].is_ascii_hexdigit()
                && !input[i..].starts_with(b"0x")
                && !input[i..].starts_with(b"0X")
            {
                return Err(HexPasteError::InvalidFormat);
            }
        } else {
            digits.push(hex_digit(ch).ok_or(HexPasteError::InvalidFormat)?);
            i += 1;
        }
    }
    if !digits.len().is_multiple_of(2) {
        return Err(HexPasteError::IncompleteByte);
    }
    Ok(digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| pair[0] << 4 | pair[1])
        .collect())
}

fn hex_digit(ch: u8) -> Option<u8> {
    match ch {
        b'0'..=b'9' => Some(ch - b'0'),
        b'a'..=b'f' => Some(ch - b'a' + 10),
        b'A'..=b'F' => Some(ch - b'A' + 10),
        _ => None,
    }
}

#[derive(Clone, Copy)]
pub enum HexCopyFormat {
    Hex,
    Compact,
    CArray,
    Escaped,
    Ascii,
}

pub fn format_hex(bytes: &[u8], format: HexCopyFormat) -> String {
    if matches!(format, HexCopyFormat::Ascii) {
        return bytes
            .iter()
            .map(|&b| {
                if (0x20..=0x7e).contains(&b) {
                    char::from(b)
                } else {
                    '·'
                }
            })
            .collect();
    }
    let (prefix, separator) = match format {
        HexCopyFormat::Hex => ("", " "),
        HexCopyFormat::Compact => ("", ""),
        HexCopyFormat::CArray => ("0x", ", "),
        HexCopyFormat::Escaped => ("\\x", ""),
        HexCopyFormat::Ascii => unreachable!(),
    };
    bytes
        .iter()
        .map(|b| format!("{prefix}{b:02X}"))
        .collect::<Vec<_>>()
        .join(separator)
}

#[cfg(test)]
mod tests {
    use super::{HexCopyFormat, HexCursor, HexDocument, HexNibble, format_hex, parse_hex_paste};

    #[test]
    fn incremental_history_restores_bytes_selection_and_pending_nibbles() {
        use super::HexEdit;
        let mut doc = HexDocument::default();
        doc.set_bytes(b"Hello".to_vec());
        doc.select_all();
        let initial = doc.clone();
        let mut records = Vec::new();
        for edit in [
            HexEdit::Nibble(4),
            HexEdit::Nibble(8),
            HexEdit::Insert(b"i"),
            HexEdit::Delete { backwards: true },
            HexEdit::Cut,
            HexEdit::Set(vec![1, 2]),
        ] {
            let before = doc.clone();
            let mut record = doc.edit(edit).expect("changed");
            let after = doc.clone();
            record.undo(&mut doc);
            assert!(doc == before);
            record.redo(&mut doc);
            assert!(doc == after);
            records.push(record);
        }
        for record in records.iter_mut().rev() {
            record.undo(&mut doc);
        }
        assert!(doc == initial);
    }

    #[test]
    fn history_preserves_navigation_between_edit_undo_and_redo() {
        let mut doc = HexDocument::default();
        doc.set_bytes(vec![1, 2, 3]);
        let before = doc.clone();
        let mut record = doc.edit(super::HexEdit::Insert(&[4])).unwrap();
        doc.select_all();
        let after_navigation = doc.clone();
        record.undo(&mut doc);
        assert!(doc == before);
        doc.move_cursor(
            HexCursor {
                byte_index: 2,
                nibble: HexNibble::High,
            },
            true,
        );
        let before_redo = doc.clone();
        record.redo(&mut doc);
        assert!(doc == after_navigation);
        record.undo(&mut doc);
        assert!(doc == before_redo);
    }

    #[test]
    fn large_document_nibble_history_only_retains_changed_bytes() {
        use super::HexEdit;
        let mut doc = HexDocument::default();
        doc.set_bytes(vec![0; 8 * 1024 * 1024]);
        let mut records = Vec::new();
        for _ in 0..100 {
            records.push(doc.edit(HexEdit::Nibble(15)).unwrap());
        }
        assert_eq!(
            records
                .iter()
                .map(super::HexEditRecord::retained_bytes)
                .sum::<usize>(),
            100
        );
        for record in records.iter_mut().rev() {
            record.undo(&mut doc);
        }
        assert!(doc.bytes().iter().all(|byte| *byte == 0));
        assert_eq!(doc.cursor().byte_index, 0);
    }

    #[test]
    fn paste_formats_decode_identically_and_reject_invalid_input() {
        for value in [
            "48656C6C6F",
            "48 65 6C 6C 6F",
            "48,65,6C,6C,6F",
            "0x48 0x65 0x6c 0x6c 0x6f",
            "\\x48\\x65\\x6c\\x6c\\x6f",
        ] {
            assert_eq!(parse_hex_paste(value).unwrap(), b"Hello");
        }
        for value in ["Hello", "4", "4 8", "0x", "0x1234", "48 ZZ", "48 中"] {
            assert!(parse_hex_paste(value).is_err(), "{value}");
        }
    }

    #[test]
    fn nibble_edits_commit_only_complete_bytes_and_overwrite_at_cursor() {
        let mut doc = HexDocument::default();
        doc.type_nibble(4);
        assert!(doc.bytes().is_empty());
        assert_eq!(doc.pending_nibble(), Some(4));
        doc.type_nibble(8);
        assert_eq!(doc.bytes(), b"H");
        doc.move_cursor(
            HexCursor {
                byte_index: 0,
                nibble: HexNibble::Low,
            },
            false,
        );
        doc.type_nibble(9);
        assert_eq!(doc.bytes(), b"I");
        doc.type_nibble(15);
        doc.delete(true);
        assert_eq!(doc.bytes(), b"I");
        assert_eq!(doc.pending_nibble(), None);
    }

    #[test]
    fn byte_selection_replaces_deletes_and_copies_the_same_range() {
        let mut doc = HexDocument::default();
        doc.set_bytes(b"Hello".to_vec());
        doc.move_cursor(
            HexCursor {
                byte_index: 1,
                nibble: HexNibble::High,
            },
            false,
        );
        doc.move_cursor(
            HexCursor {
                byte_index: 4,
                nibble: HexNibble::High,
            },
            true,
        );
        assert_eq!(doc.selected_bytes(), b"ell");
        assert_eq!(
            format_hex(doc.selected_bytes(), HexCopyFormat::Hex),
            "65 6C 6C"
        );
        doc.insert_bytes(b"i");
        assert_eq!(doc.bytes(), b"Hio");
        doc.select_all();
        doc.delete(false);
        assert!(doc.bytes().is_empty());
    }
}
