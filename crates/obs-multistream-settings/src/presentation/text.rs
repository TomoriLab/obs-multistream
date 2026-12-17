//! Bounded, single-line text model. GPUI exchanges UTF-16 ranges with the IME.
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug)]
pub(crate) struct Text {
    pub value: String,
    pub cursor: usize,
    anchor: usize,
    pub marked: Option<Range<usize>>,
}

fn byte_offset(value: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in value.char_indices() {
        if units >= utf16 {
            return byte;
        }
        units += ch.len_utf16();
    }
    value.len()
}

impl Text {
    pub fn new(value: &str) -> Self {
        Self {
            value: value.to_owned(),
            cursor: value.len(),
            anchor: value.len(),
            marked: None,
        }
    }

    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    pub fn reversed(&self) -> bool {
        self.anchor > self.cursor
    }

    pub fn to_utf16(&self, bytes: Range<usize>) -> Range<usize> {
        let unit = |n| self.value.get(..n).map_or(0, |s| s.encode_utf16().count());
        unit(bytes.start)..unit(bytes.end)
    }

    pub fn bytes(&self, units: Range<usize>) -> Range<usize> {
        let start = byte_offset(&self.value, units.start);
        start..byte_offset(&self.value, units.end).max(start)
    }

    pub fn select_utf16(&mut self, units: Range<usize>) {
        let range = self.bytes(units);
        self.anchor = range.start;
        self.cursor = range.end;
    }

    pub fn move_to(&mut self, byte: usize, extend: bool) {
        self.cursor = self.value.floor_char_boundary(byte);
        if !extend {
            self.anchor = self.cursor;
        }
    }

    pub fn step(&mut self, left: bool, extend: bool) {
        let selected = self.selection();
        let byte = if !extend && !selected.is_empty() {
            if left { selected.start } else { selected.end }
        } else if left {
            self.value
                .grapheme_indices(true)
                .rev()
                .find_map(|(n, _)| (n < self.cursor).then_some(n))
                .unwrap_or(0)
        } else {
            self.value
                .grapheme_indices(true)
                .find_map(|(n, _)| (n > self.cursor).then_some(n))
                .unwrap_or(self.value.len())
        };
        self.move_to(byte, extend);
    }

    pub fn delete(&mut self, left: bool) -> bool {
        if self.selection().is_empty() {
            self.step(left, true);
        }
        self.replace(None, "", false, None)
    }

    pub fn replace(
        &mut self,
        range: Option<Range<usize>>,
        inserted: &str,
        compose: bool,
        relative: Option<Range<usize>>,
    ) -> bool {
        let edited = range
            .map(|r| self.bytes(r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());

        // Refuse the entire edit if a multi-line paste or partial truncation could
        // silently change the destination the operator intended.
        if inserted.len() > 4096
            || inserted.chars().any(char::is_control)
            || (self.value.len() - edited.len()) + inserted.len() > 4096
            || self.value.get(edited.clone()).is_none()
        {
            return false;
        }
        let start = edited.start;
        self.value.replace_range(edited, inserted);
        let end = start + inserted.len();
        self.marked = (compose && !inserted.is_empty()).then_some(start..end);
        if let Some(selection) = relative {
            self.anchor = start + byte_offset(inserted, selection.start);
            self.cursor = (start + byte_offset(inserted, selection.end)).max(self.anchor);
        } else {
            self.move_to(end, false);
        }
        true
    }
}
#[cfg(test)]
#[path = "../../../../tests/settings/text.rs"]
mod tests;
