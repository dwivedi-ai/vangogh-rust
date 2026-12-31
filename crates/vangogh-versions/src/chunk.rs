//! Content-defined chunking at line boundaries.
//!
//! gix writes objects loose (it cannot compute new pack deltas), so a 10 MB design file stored as
//! one blob would cost ~10 MB (zlib-compressed) per version. Instead a file is cut into chunks
//! whose boundaries depend only on nearby content, each chunk a git blob: an edit to one node
//! rewrites one chunk (a few KB) and every other chunk is the same object as before, so git's
//! content addressing stores it once across all versions.
//!
//! A boundary falls after a line when the chunk is at least [`MIN_CHUNK`] bytes and the line's
//! hash hits 1 in [`BOUNDARY_ODDS`], or when the chunk would otherwise exceed [`MAX_CHUNK`].
//! Concatenating the chunks gives the input back byte for byte. The rule is part of the storage
//! format: changing it only costs dedupe (old chunks stay readable), never correctness.

/// Smallest chunk before a content-defined boundary may fall.
pub const MIN_CHUNK: usize = 4 * 1024;
/// A chunk is cut after the line that takes it past this size.
pub const MAX_CHUNK: usize = 64 * 1024;
/// One line in this many ends a chunk (once it is at least [`MIN_CHUNK`]).
pub const BOUNDARY_ODDS: u64 = 8;

/// A group of chunks (one git subtree) ends after a chunk whose id's first byte is a multiple
/// of this (≈ 1 in 32 chunks)…
pub const GROUP_ODDS: u8 = 32;
/// …or when it has this many chunks.
pub const MAX_GROUP: usize = 128;

/// Split `bytes` into chunks at line ends (the last chunk may lack a final newline).
pub fn chunks(bytes: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut pos = 0;
    while pos < bytes.len() {
        let end = memchr_newline(&bytes[pos..]).map_or(bytes.len(), |i| pos + i + 1);
        let line = &bytes[pos..end];
        pos = end;
        let len = pos - start;
        if len >= MAX_CHUNK || (len >= MIN_CHUNK && fnv1a(line).is_multiple_of(BOUNDARY_ODDS)) {
            out.push(&bytes[start..pos]);
            start = pos;
        }
    }
    if start < bytes.len() {
        out.push(&bytes[start..]);
    }
    out
}

fn memchr_newline(b: &[u8]) -> Option<usize> {
    b.iter().position(|&c| c == b'\n')
}

/// FNV-1a, 64-bit: stable forever (part of the storage format), unlike `std`'s hasher.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn lines(n: usize, tag: &str) -> Vec<u8> {
        (0..n)
            .map(|i| format!("    \"0:{i}\": {{\"name\":\"layer {i} {tag}\",\"x\":{}}},\n", i * 7))
            .collect::<String>()
            .into_bytes()
    }

    #[test]
    fn empty_and_small() {
        assert!(chunks(b"").is_empty());
        assert_eq!(chunks(b"abc"), vec![&b"abc"[..]]);
    }

    #[test]
    fn a_one_line_edit_changes_few_chunks() {
        let a = lines(20_000, "");
        let mut b_text = String::from_utf8(a.clone()).unwrap();
        b_text = b_text.replacen("layer 10000 ", "layer 10000 renamed", 1);
        let b = b_text.into_bytes();
        let ca: std::collections::HashSet<&[u8]> = chunks(&a).into_iter().collect();
        let cb = chunks(&b);
        let new = cb.iter().filter(|c| !ca.contains(*c)).count();
        assert!(cb.len() > 50, "{} chunks", cb.len());
        assert!(new <= 2, "{new} new chunks");
        assert!(chunks(&a).iter().all(|c| c.len() <= MAX_CHUNK + 200));
    }

    #[test]
    fn an_inserted_line_does_not_shift_every_chunk() {
        let a = lines(20_000, "");
        let s = String::from_utf8(a.clone()).unwrap();
        let at = s.find("\"0:500\"").unwrap() - 4;
        let b = format!("{}    \"9:9\": {{\"name\":\"new\"}},\n{}", &s[..at], &s[at..]).into_bytes();
        let ca: std::collections::HashSet<&[u8]> = chunks(&a).into_iter().collect();
        let new = chunks(&b).iter().filter(|c| !ca.contains(*c)).count();
        assert!(new <= 2, "{new} new chunks");
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]
        #[test]
        fn concatenation_is_the_input(lines in prop::collection::vec((0usize..3000, any::<u8>()), 0..120), tail in any::<bool>()) {
            // Lines of varied lengths (some longer than MAX_CHUNK together), with or without a final newline.
            let mut bytes = Vec::new();
            for (len, b) in lines {
                bytes.extend(std::iter::repeat_n(b | 1, len * if b % 7 == 0 { 40 } else { 1 }));
                bytes.push(b'\n');
            }
            if tail {
                bytes.extend_from_slice(b"no newline");
            }
            let parts = chunks(&bytes);
            prop_assert!(parts.iter().all(|c| !c.is_empty()));
            prop_assert_eq!(parts.concat(), bytes);
        }
    }
}
