//! Commit search over the messages, authors and ids the store holds.

use gix::bstr::ByteSlice;

use super::store::Data;

/// Rows `0..known`, ascending, matching `query`: see [`super::GraphStore::search`].
pub(super) fn search(data: &Data, query: &str) -> Vec<u32> {
    if query.is_empty() {
        return Vec::new();
    }
    let needle = query.to_lowercase();
    let prefix = hex_prefix(query);
    let people: Vec<bool> = data
        .people
        .iter()
        .map(|p| {
            p.name.to_lowercase().contains(&needle) || p.email.to_lowercase().contains(&needle)
        })
        .collect();
    let mut lowered = Vec::new();
    (0..data.len.known as usize)
        .filter(|&row| {
            people[data.authors[row] as usize]
                || prefix
                    .as_ref()
                    .is_some_and(|p| starts_with(data.oids[row].as_bytes(), p))
                || contains(data.message(row), &needle, &mut lowered)
        })
        .map(|row| row as u32)
        .collect()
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
fn contains(message: &[u8], needle: &str, lowered: &mut Vec<u8>) -> bool {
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
