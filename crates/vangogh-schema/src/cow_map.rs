//! An ordered map whose clones share their storage: the document's node map (P0.4.15).
//!
//! Entries live in sorted chunks of up to [`MAX_CHUNK`], each behind an `Arc`. Cloning copies the
//! chunk pointers — a few hundred for 100k layers, so a draft of a large file costs microseconds —
//! and a write copies only the chunk it lands in, if a clone still shares it. Reads cost what a
//! `BTreeMap` lookup does: a binary search over the chunks' first keys, then the chunk's own
//! B-tree. Iteration is in key order, and it (de)serializes as a plain map.

use serde::de::{Deserialize, Deserializer};
use serde::ser::{Serialize, Serializer};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Entries per chunk at most (by default); a full chunk splits in half. A first write to a shared
/// chunk copies it, so chunks stay small enough for that to be cheap (tens of microseconds).
pub const MAX_CHUNK: usize = 1024;

type Chunk<K, V> = Arc<BTreeMap<K, V>>;

/// See the module docs. Invariant: chunks are non-empty, keyed by their first key, and every key
/// of a chunk is below every key of the next.
#[derive(Clone)]
pub struct CowMap<K, V, const CHUNK: usize = MAX_CHUNK> {
    chunks: Vec<(K, Chunk<K, V>)>,
    len: usize,
}

impl<K, V, const CHUNK: usize> Default for CowMap<K, V, CHUNK> {
    fn default() -> Self {
        CowMap { chunks: vec![], len: 0 }
    }
}

impl<K: Ord + Copy, V: Clone, const CHUNK: usize> CowMap<K, V, CHUNK> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The chunk that holds `k`, or would (the first one for keys below every key).
    fn chunk_of(&self, k: &K) -> usize {
        self.chunks.partition_point(|(first, _)| first <= k).saturating_sub(1)
    }

    pub fn get(&self, k: &K) -> Option<&V> {
        self.chunks.get(self.chunk_of(k))?.1.get(k)
    }

    pub fn contains_key(&self, k: &K) -> bool {
        self.get(k).is_some()
    }

    /// Mutable access, copying the entry's chunk first if a clone shares it.
    pub fn get_mut(&mut self, k: &K) -> Option<&mut V> {
        let i = self.chunk_of(k);
        let chunk = Self::writable_if_has(&mut self.chunks.get_mut(i)?.1, k)?;
        chunk.get_mut(k)
    }

    /// `chunk`, made writable, if it holds `k` (a miss copies nothing).
    fn writable_if_has<'a>(chunk: &'a mut Chunk<K, V>, k: &K) -> Option<&'a mut BTreeMap<K, V>> {
        if Arc::get_mut(chunk).is_none() && !chunk.contains_key(k) {
            return None;
        }
        Some(Arc::make_mut(chunk))
    }

    /// Insert or replace; returns the value replaced.
    /// The chunk `k` belongs in, made writable (the first chunk of an empty map is created).
    fn writable_chunk(&mut self, k: K) -> (usize, &mut BTreeMap<K, V>) {
        if self.chunks.is_empty() {
            self.chunks.push((k, Arc::default()));
        }
        let i = self.chunk_of(&k);
        (i, Arc::make_mut(&mut self.chunks[i].1))
    }

    /// `k` was added to chunk `i`: count it, re-key the chunk, split it if it's too full.
    fn added(&mut self, i: usize, k: K) {
        self.len += 1;
        let (first, chunk) = &mut self.chunks[i];
        *first = (*first).min(k);
        if chunk.len() > CHUNK {
            let chunk = Arc::make_mut(chunk);
            let middle = *chunk.keys().nth(CHUNK / 2).expect("a full chunk");
            let upper = Arc::new(chunk.split_off(&middle));
            self.chunks.insert(i + 1, (middle, upper));
        }
    }

    /// Insert or replace; returns the value replaced.
    pub fn insert(&mut self, k: K, v: V) -> Option<V> {
        let (i, chunk) = self.writable_chunk(k);
        let old = chunk.insert(k, v);
        if old.is_none() {
            self.added(i, k);
        }
        old
    }

    /// Insert `v` unless `k` is taken (then nothing changes); returns whether it was inserted.
    pub fn insert_new(&mut self, k: K, v: V) -> bool {
        let (i, chunk) = self.writable_chunk(k);
        match chunk.entry(k) {
            std::collections::btree_map::Entry::Occupied(_) => false,
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(v);
                self.added(i, k);
                true
            }
        }
    }

    pub fn remove(&mut self, k: &K) -> Option<V> {
        let i = self.chunk_of(k);
        let (first, chunk) = self.chunks.get_mut(i)?;
        let chunk = Self::writable_if_has(chunk, k)?;
        let v = chunk.remove(k)?;
        self.len -= 1;
        if chunk.is_empty() {
            self.chunks.remove(i);
            return Some(v);
        }
        if k == first {
            *first = *chunk.keys().next().expect("non-empty");
        }
        // Keep chunks from thinning out (a clone costs one pointer per chunk): a nearly empty
        // chunk moves into the next one.
        if chunk.len() < CHUNK / 16 && i + 1 < self.chunks.len() {
            let (_, small) = self.chunks.remove(i);
            let small = Arc::try_unwrap(small).unwrap_or_else(|shared| (*shared).clone());
            let (first, next) = &mut self.chunks[i];
            *first = (*first).min(*small.keys().next().expect("non-empty"));
            Arc::make_mut(next).extend(small);
        }
        Some(v)
    }

    /// Keep the entries `keep` says yes to (copies every chunk a clone shares).
    pub fn retain(&mut self, mut keep: impl FnMut(&K, &mut V) -> bool) {
        for (_, chunk) in &mut self.chunks {
            Arc::make_mut(chunk).retain(&mut keep);
        }
        self.chunks.retain(|(_, chunk)| !chunk.is_empty());
        for (first, chunk) in &mut self.chunks {
            *first = *chunk.keys().next().expect("non-empty");
        }
        self.len = self.chunks.iter().map(|(_, chunk)| chunk.len()).sum();
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&K, &V)> {
        self.chunks.iter().flat_map(|(_, chunk)| chunk.iter())
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &K> {
        self.iter().map(|(k, _)| k)
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = &V> {
        self.iter().map(|(_, v)| v)
    }

    /// Mutable access to every value (copies every chunk a clone shares).
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.chunks.iter_mut().flat_map(|(_, chunk)| Arc::make_mut(chunk).values_mut())
    }
}

impl<K: Ord + Copy, V: Clone, const CHUNK: usize> FromIterator<(K, V)> for CowMap<K, V, CHUNK> {
    /// Like `BTreeMap`'s: a later value for the same key replaces the earlier one.
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        let sorted: BTreeMap<K, V> = iter.into_iter().collect();
        let len = sorted.len();
        let mut chunks = vec![];
        let mut chunk = BTreeMap::new();
        for (k, v) in sorted {
            chunk.insert(k, v);
            if chunk.len() == CHUNK / 2 {
                let full = std::mem::take(&mut chunk);
                chunks.push((*full.keys().next().expect("non-empty"), Arc::new(full)));
            }
        }
        if let Some(first) = chunk.keys().next().copied() {
            chunks.push((first, Arc::new(chunk)));
        }
        CowMap { chunks, len }
    }
}

impl<'a, K: Ord + Copy, V: Clone, const CHUNK: usize> IntoIterator for &'a CowMap<K, V, CHUNK> {
    type Item = (&'a K, &'a V);
    type IntoIter = Box<dyn DoubleEndedIterator<Item = (&'a K, &'a V)> + 'a>;
    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

impl<K: Ord + Copy, V: Clone, const CHUNK: usize> std::ops::Index<&K> for CowMap<K, V, CHUNK> {
    type Output = V;
    fn index(&self, k: &K) -> &V {
        self.get(k).expect("no entry for the key")
    }
}

impl<K: Ord + Copy, V: Clone + PartialEq, const CHUNK: usize> PartialEq for CowMap<K, V, CHUNK> {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.iter().eq(other.iter())
    }
}

impl<K: Ord + Copy + std::fmt::Debug, V: Clone + std::fmt::Debug, const CHUNK: usize> std::fmt::Debug
    for CowMap<K, V, CHUNK>
{
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<K: Ord + Copy + Serialize, V: Clone + Serialize, const CHUNK: usize> Serialize for CowMap<K, V, CHUNK> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(self.iter())
    }
}

impl<'de, K: Ord + Copy + Deserialize<'de>, V: Clone + Deserialize<'de>, const CHUNK: usize> Deserialize<'de>
    for CowMap<K, V, CHUNK>
{
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(BTreeMap::<K, V>::deserialize(d)?.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[derive(Debug, Clone)]
    enum Step {
        Insert(u32, u32),
        Remove(u32),
        Clone,
        Mutate(u32, u32),
        Retain(u32),
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            5 => (any::<u32>(), any::<u32>()).prop_map(|(k, v)| Step::Insert(k, v)),
            4 => any::<u32>().prop_map(Step::Remove),
            1 => Just(Step::Clone),
            1 => any::<u32>().prop_map(Step::Retain),
            2 => (any::<u32>(), any::<u32>()).prop_map(|(k, v)| Step::Mutate(k, v)),
        ]
    }

    /// Small chunks, so a few hundred steps split and fold them.
    type Small = CowMap<u32, u32, 32>;

    fn check(map: &Small, model: &BTreeMap<u32, u32>) {
        assert_eq!(map.len(), model.len());
        assert!(map.iter().map(|(k, v)| (*k, *v)).eq(model.iter().map(|(k, v)| (*k, *v))));
        assert!(map.iter().rev().map(|(k, _)| *k).eq(model.keys().rev().copied()));
        for (first, chunk) in &map.chunks {
            assert!(!chunk.is_empty() && chunk.len() <= 32);
            assert_eq!(chunk.keys().next(), Some(first));
        }
        assert!(map.chunks.windows(2).all(|w| w[0].1.keys().last() < w[1].1.keys().next()));
    }

    proptest! {
        // A small key space keeps chunks dense (splits); a big one, sparse (folds).
        #[test]
        fn behaves_like_a_btreemap_and_clones_never_see_each_others_writes(
            keys in prop_oneof![Just(64u32), Just(1000u32)],
            steps in prop::collection::vec(step(), 1..400),
        ) {
            let (mut map, mut model) = (Small::new(), BTreeMap::new());
            let mut clones: Vec<(Small, BTreeMap<u32, u32>)> = vec![];
            for s in steps {
                match s {
                    Step::Insert(k, v) if v % 3 == 0 => {
                        let k = k % keys;
                        prop_assert_eq!(map.insert_new(k, v), !model.contains_key(&k));
                        model.entry(k).or_insert(v);
                    }
                    Step::Insert(k, v) => {
                        let k = k % keys;
                        prop_assert_eq!(map.insert(k, v), model.insert(k, v));
                    }
                    Step::Remove(k) => prop_assert_eq!(map.remove(&(k % keys)), model.remove(&(k % keys))),
                    Step::Clone => clones.push((map.clone(), model.clone())),
                    Step::Retain(seed) => {
                        map.retain(|k, _| (k ^ seed) % 4 != 0);
                        model.retain(|k, _| (k ^ seed) % 4 != 0);
                    }
                    Step::Mutate(k, v) => {
                        let k = k % keys;
                        if let Some(x) = map.get_mut(&k) {
                            *x = v;
                        }
                        if let Some(x) = model.get_mut(&k) {
                            *x = v;
                        }
                    }
                }
                prop_assert_eq!(map.get(&7), model.get(&7));
            }
            check(&map, &model);
            for (c, m) in &clones {
                check(c, m);
            }
        }
    }

    #[test]
    fn a_clone_shares_chunks_until_written() {
        let map: CowMap<u32, u32> = (0..10_000).map(|k| (k, k)).collect();
        let mut copy = map.clone();
        let shared = |a: &CowMap<u32, u32>, b: &CowMap<u32, u32>| {
            a.chunks.iter().zip(&b.chunks).filter(|(x, y)| Arc::ptr_eq(&x.1, &y.1)).count()
        };
        let chunks = map.chunks.len();
        assert!(chunks >= 10_000 / MAX_CHUNK);
        assert_eq!(shared(&map, &copy), chunks);
        *copy.get_mut(&5000).unwrap() = 1;
        assert_eq!(shared(&map, &copy), chunks - 1, "only the written chunk is copied");
        assert_eq!((map[&5000], copy[&5000]), (5000, 1));
        assert!(copy.get_mut(&99_999).is_none() && shared(&map, &copy) == chunks - 1, "a miss copies nothing");
    }

    #[test]
    fn deleting_most_entries_folds_their_chunks() {
        let mut map: CowMap<u32, u32> = (0..20_000).map(|k| (k, k)).collect();
        assert_eq!(map.chunks.len(), 20_000usize.div_ceil(MAX_CHUNK / 2));
        for k in 0..20_000 {
            if k % 1000 != 0 {
                map.remove(&k);
            }
        }
        assert_eq!(map.len(), 20);
        assert!(map.chunks.len() <= 2, "{} chunks for 20 entries", map.chunks.len());
        assert!(map.keys().copied().eq((0..20).map(|k| k * 1000)));
    }

    #[test]
    fn serializes_as_a_plain_map() {
        let map: CowMap<u32, String> = [(2, "b".to_string()), (1, "a".to_string())].into_iter().collect();
        let json = serde_json::to_string(&map).unwrap();
        assert_eq!(json, r#"{"1":"a","2":"b"}"#);
        assert_eq!(serde_json::from_str::<CowMap<u32, String>>(&json).unwrap(), map);
    }
}
