//! Fractional indexing: string keys that sort lexicographically and always admit a new key
//! between any two. Sibling order is `(index, id)`, so concurrent inserts at the same spot
//! by different sessions never conflict — the id breaks the tie.
//!
//! Keys are base-62 digit strings representing a fraction in (0, 1); they never end in '0'
//! (so every key has a unique value). Between two keys: the midpoint, after David Greenspan's
//! "fractional-indexing". Past the last or before the first key (appends and prepends): one step
//! at a precision set by the key's leading run of 'z' (or '0'), which works like the integer
//! head of Greenspan's keys — run length m allows `min(m + 1, 4)` digits after it, so a run holds
//! thousands of keys before it grows. 10k appends give 5-character keys (halving towards the end
//! gave ~2000), and every key ever made, old or new, stays valid and in order (D18, P0.3.12).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[ts(export)]
pub struct FractionalIndex(pub String);

impl FractionalIndex {
    /// A key strictly between `a` and `b` (`None` = open end). Equal or crossed neighbours occur
    /// (concurrent inserts at the same spot, ordered by id): then the key goes right after `a`.
    pub fn between(a: Option<&FractionalIndex>, b: Option<&FractionalIndex>) -> FractionalIndex {
        let lo = a.map(|k| k.0.as_str()).unwrap_or("");
        let b = b.map(|k| k.0.as_str()).filter(|b| lo < *b);
        FractionalIndex(match (a, b) {
            (Some(a), None) => step_up(&a.0),
            (None, Some(b)) => step_down(b),
            _ => midpoint(lo, b),
        })
    }

    pub fn first() -> FractionalIndex {
        Self::between(None, None)
    }

    pub fn after(a: &FractionalIndex) -> FractionalIndex {
        Self::between(Some(a), None)
    }

    pub fn before(b: &FractionalIndex) -> FractionalIndex {
        Self::between(None, Some(b))
    }

    /// `n` evenly spread keys between `a` and `b`, in order.
    pub fn n_between(a: Option<&FractionalIndex>, b: Option<&FractionalIndex>, n: usize) -> Vec<FractionalIndex> {
        match n {
            0 => vec![],
            1 => vec![Self::between(a, b)],
            _ => {
                let mid = Self::between(a, b);
                let left = n / 2;
                let mut out = Self::n_between(a, Some(&mid), left);
                out.push(mid.clone());
                out.extend(Self::n_between(Some(&mid), b, n - left - 1));
                out
            }
        }
    }

    pub fn is_valid(&self) -> bool {
        !self.0.is_empty() && !self.0.ends_with('0') && self.0.bytes().all(|c| DIGITS.contains(&c))
    }
}

fn digit_value(c: u8) -> usize {
    match c {
        b'0'..=b'9' => usize::from(c - b'0'),
        b'A'..=b'Z' => usize::from(c - b'A') + 10,
        b'a'..=b'z' => usize::from(c - b'a') + 36,
        _ => panic!("invalid fractional-index digit {c}"),
    }
}

/// Digits allowed after a leading run of `m` 'z's (appends) or '0's (prepends).
fn step_width(m: usize) -> usize {
    (m + 1).min(4)
}

/// The key one step above `a`: its leading run of 'z's, then its next `step_width` digits
/// (zero-padded) plus one. Strictly greater than `a`, since those digits are at most what follows
/// the run and one step more is past all of it.
fn step_up(a: &str) -> String {
    let m = a.bytes().take_while(|&c| c == b'z').count();
    let mut digits: Vec<usize> = a.bytes().skip(m).take(step_width(m)).map(digit_value).collect();
    digits.resize(step_width(m), 0);
    // +1 with carry; the first digit (not 'z', or a padded 0) absorbs it.
    for d in digits.iter_mut().rev() {
        *d += 1;
        if *d < DIGITS.len() {
            break;
        }
        *d = 0;
    }
    key(&a[..m], &digits)
}

/// The key one step below `b`: its leading run of '0's, then its next `step_width` digits minus
/// one (when `b` has more digits than that, the truncation alone is below it).
fn step_down(b: &str) -> String {
    let m = b.bytes().take_while(|&c| c == b'0').count();
    let rest: Vec<usize> = b.bytes().skip(m).map(digit_value).collect();
    let w = step_width(m);
    let mut digits = rest.iter().copied().take(w).collect::<Vec<_>>();
    digits.resize(w, 0);
    if rest.len() <= w {
        if w == 1 && digits[0] == 1 {
            // "…01" → nothing at this precision is below it: open the next run, at its top.
            let zeros = "0".repeat(m + 1);
            return key(&zeros, &vec![DIGITS.len() - 1; step_width(m + 1)]);
        }
        // −1 with borrow; the first digit is nonzero, so it never underflows.
        for d in digits.iter_mut().rev() {
            if *d > 0 {
                *d -= 1;
                break;
            }
            *d = DIGITS.len() - 1;
        }
    }
    key(&b[..m], &digits)
}

/// `head` then `digits`, without trailing zeros (same value; keys never end in '0').
fn key(head: &str, digits: &[usize]) -> String {
    let mut out: String = head.to_string();
    out.extend(digits.iter().map(|&d| DIGITS[d] as char));
    let trimmed = out.trim_end_matches('0').len();
    out.truncate(trimmed);
    out
}

fn midpoint(a: &str, b: Option<&str>) -> String {
    let (ab, bb) = (a.as_bytes(), b.map(str::as_bytes));
    if let Some(bb) = bb {
        // Strip the longest common prefix (treating a missing digit in `a` as '0').
        let mut n = 0;
        while n < bb.len() && ab.get(n).copied().unwrap_or(b'0') == bb[n] {
            n += 1;
        }
        if n > 0 {
            let rest_a = if n <= a.len() { &a[n..] } else { "" };
            return format!("{}{}", &b.unwrap()[..n], midpoint(rest_a, Some(&b.unwrap()[n..])));
        }
    }
    let da = ab.first().map(|&c| digit_value(c)).unwrap_or(0);
    let db = bb.and_then(|bb| bb.first()).map(|&c| digit_value(c)).unwrap_or(DIGITS.len());
    if db - da > 1 {
        let mid = (da + db).div_ceil(2);
        (DIGITS[mid] as char).to_string()
    } else if let Some(bb) = bb.filter(|bb| bb.len() > 1) {
        // b has more digits: its first digit alone is strictly between a and b.
        (bb[0] as char).to_string()
    } else {
        let rest_a = if a.is_empty() { "" } else { &a[1..] };
        format!("{}{}", DIGITS[da] as char, midpoint(rest_a, None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn appends_and_prepends_stay_ordered() {
        let mut keys = vec![FractionalIndex::first()];
        for _ in 0..200 {
            keys.push(FractionalIndex::after(keys.last().unwrap()));
        }
        for _ in 0..200 {
            keys.insert(0, FractionalIndex::before(&keys[0]));
        }
        assert!(keys.windows(2).all(|w| w[0] < w[1]));
        assert!(keys.iter().all(FractionalIndex::is_valid));
    }

    #[test]
    fn ten_thousand_appends_or_prepends_keep_keys_short() {
        // P0.3.12: halving towards the open end made 10k appends 2001 characters long (prepends
        // 1667); stepping at a precision set by the key's leading run keeps them at 5.
        let (mut up, mut down) = (FractionalIndex::first(), FractionalIndex::first());
        let (mut longest_up, mut longest_down) = (0, 0);
        for _ in 0..10_000 {
            let next = FractionalIndex::after(&up);
            assert!(next > up && next.is_valid());
            up = next;
            longest_up = longest_up.max(up.0.len());
            let next = FractionalIndex::before(&down);
            assert!(next < down && next.is_valid());
            down = next;
            longest_down = longest_down.max(down.0.len());
        }
        assert_eq!((longest_up, longest_down), (5, 5), "{} {}", up.0, down.0);
        // A whole 100k-layer page, appended one by one, still fits in 5 (the run of 'zz' holds 234k).
        assert!(FractionalIndex::n_between(None, None, 100_000).iter().all(|k| k.0.len() <= 5));
    }

    #[test]
    fn steps_carry_into_the_next_run_and_from_old_keys() {
        let k = |s: &str| FractionalIndex(s.into());
        assert_eq!(FractionalIndex::after(&k("y")), k("z"));
        assert_eq!(FractionalIndex::after(&k("z")), k("z01"));
        assert_eq!(FractionalIndex::after(&k("z0z")), k("z1"), "carry, trailing zero dropped");
        assert_eq!(FractionalIndex::after(&k("zyz")), k("zz"));
        assert_eq!(FractionalIndex::before(&k("1")), k("0zz"));
        assert_eq!(FractionalIndex::before(&k("01")), k("00z"));
        assert_eq!(FractionalIndex::before(&k("V1")), k("V"), "a longer key: its truncation is below it");
        // Keys from the old halving scheme (long runs of 'z' or '0') keep stepping, a few digits on.
        let old_tail = format!("{}V", "z".repeat(300));
        assert_eq!(FractionalIndex::after(&k(&old_tail)).0, format!("{}V001", "z".repeat(300)));
        let old_head = format!("{}V", "0".repeat(300));
        assert_eq!(FractionalIndex::before(&k(&old_head)).0, format!("{}Uzzz", "0".repeat(300)));
    }

    #[test]
    fn between_equal_or_crossed_keys_goes_after_the_lower_one() {
        let (a, b) = (FractionalIndex("V".into()), FractionalIndex("W".into()));
        assert_eq!(FractionalIndex::between(Some(&a), Some(&a)), FractionalIndex::after(&a));
        assert_eq!(FractionalIndex::between(Some(&b), Some(&a)), FractionalIndex::after(&b));
        let ks = FractionalIndex::n_between(Some(&a), Some(&a), 5);
        assert!(ks.windows(2).all(|w| w[0] < w[1]) && ks[0] > a);
    }

    #[test]
    fn n_between_is_sorted_and_bounded() {
        let a = FractionalIndex("V".into());
        let b = FractionalIndex("W".into());
        let ks = FractionalIndex::n_between(Some(&a), Some(&b), 50);
        assert_eq!(ks.len(), 50);
        assert!(ks.windows(2).all(|w| w[0] < w[1]));
        assert!(ks.first().unwrap() > &a && ks.last().unwrap() < &b);
    }

    /// Any valid key, biased to the shapes both schemes make: runs of 'z' or '0', then digits.
    fn any_key() -> impl Strategy<Value = FractionalIndex> {
        (prop_oneof![Just('z'), Just('0'), Just('V')], 0usize..40, "[0-9A-Za-z]{0,6}[1-9A-Za-z]")
            .prop_map(|(c, run, tail)| FractionalIndex(format!("{}{tail}", c.to_string().repeat(run))))
    }

    proptest! {
        #[test]
        fn steps_and_midpoints_are_strict_for_old_and_new_keys(a in any_key(), b in any_key()) {
            prop_assert!(a.is_valid() && b.is_valid());
            let up = FractionalIndex::after(&a);
            prop_assert!(up > a && up.is_valid(), "after({}) = {}", a.0, up.0);
            prop_assert!(up.0.len() <= a.0.len() + 4);
            let down = FractionalIndex::before(&a);
            prop_assert!(down < a && down.is_valid(), "before({}) = {}", a.0, down.0);
            prop_assert!(down.0.len() <= a.0.len() + 4);
            if a != b {
                let (lo, hi) = if a < b { (&a, &b) } else { (&b, &a) };
                let mid = FractionalIndex::between(Some(lo), Some(hi));
                prop_assert!(&mid > lo && &mid < hi && mid.is_valid(), "between({}, {}) = {}", lo.0, hi.0, mid.0);
            }
        }

        #[test]
        fn random_inserts_keep_strict_order(ops in prop::collection::vec(0usize..1000, 1..300)) {
            let mut keys: Vec<FractionalIndex> = vec![];
            for op in ops {
                let pos = if keys.is_empty() { 0 } else { op % (keys.len() + 1) };
                let lo = if pos == 0 { None } else { Some(&keys[pos - 1]) };
                let hi = keys.get(pos);
                let k = FractionalIndex::between(lo, hi);
                prop_assert!(k.is_valid());
                if let Some(lo) = lo { prop_assert!(&k > lo); }
                if let Some(hi) = hi { prop_assert!(&k < hi); }
                keys.insert(pos, k);
            }
        }
    }
}
