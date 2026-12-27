//! Commit search over the messages, authors and ids the store holds.

use std::ops::Range;

use gix::bstr::ByteSlice;

use super::store::Data;

/// Rows searched per hold of the store's read lock: the walk can publish between slices.
pub(super) const SLICE: usize = 4096;

/// One search, run over the rows a slice at a time: see [`super::GraphStore::search`].
pub(super) struct Search {
    /// `None` for an empty query, which matches nothing.
    needle: Option<String>,
    /// The query as hexadecimal digits (one per byte) when it is 4 to 40 of them: a row
    /// whose id starts with them matches.
    prefix: Option<Vec<u8>>,
    /// Whether each person seen so far matches; extended as the walk adds people.
    people: Vec<bool>,
    /// Scratch for an ASCII message lowercased, reused for every ASCII row; a message that
    /// is not ASCII is still lowercased into a new string for its row.
    lowered: Vec<u8>,
}

impl Search {
    /// A search for `query`, matched ignoring case against author names and e-mails and
    /// whole messages, and as an id prefix. Reads nothing until the first slice.
    pub(super) fn new(query: &str) -> Self {
        Search {
            needle: (!query.is_empty()).then(|| query.to_lowercase()),
            prefix: hex_prefix(query),
            people: Vec::new(),
            lowered: Vec::new(),
        }
    }

    /// Adds the rows of `rows` (all below `data.len.known`) that match to `out`, ascending,
    /// stopping once `out` holds `max`: then the row after the last one searched.
    pub(super) fn slice(
        &mut self,
        data: &Data,
        rows: Range<usize>,
        out: &mut Vec<u32>,
        max: usize,
    ) -> Option<usize> {
        let Some(needle) = &self.needle else {
            return None;
        };
        for person in &data.people[self.people.len().min(data.people.len())..] {
            self.people.push(
                person.name.to_lowercase().contains(needle.as_str())
                    || person.email.to_lowercase().contains(needle.as_str()),
            );
        }
        for row in rows {
            if out.len() >= max {
                return Some(row);
            }
            let found = self.people[data.author(row) as usize]
                || self
                    .prefix
                    .as_ref()
                    .is_some_and(|p| starts_with(data.oid(row).as_bytes(), p))
                || contains(data.message(row), needle, &mut self.lowered);
            if found {
                out.push(row as u32);
            }
        }
        None
    }
}

/// `query` as hexadecimal digits, if it is 4 to 40 of them.
fn hex_prefix(query: &str) -> Option<Vec<u8>> {
    (4..=40).contains(&query.len()).then_some(())?;
    query
        .bytes()
        .map(|b| (b as char).to_digit(16).map(|d| d as u8))
        .collect()
}

/// Whether the id `bytes` starts with the hexadecimal `digits`.
fn starts_with(bytes: &[u8], digits: &[u8]) -> bool {
    digits.iter().enumerate().all(|(i, &d)| {
        let byte = bytes[i / 2];
        let nibble = if i % 2 == 0 { byte >> 4 } else { byte & 0xf };
        nibble == d
    })
}

/// Whether `message` contains the lowercase `needle`, ignoring case.
pub(super) fn contains(message: &[u8], needle: &str, lowered: &mut Vec<u8>) -> bool {
    if message.is_ascii() {
        if !needle.is_ascii() {
            return false;
        }
        lowered.clear();
        lowered.extend(message.iter().map(u8::to_ascii_lowercase));
        lowered.find(needle).is_some()
    } else {
        String::from_utf8_lossy(message)
            .to_lowercase()
            .contains(needle)
    }
}
