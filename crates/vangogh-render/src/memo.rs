//! Results derived from layers, reused while what they were derived from is unchanged (H1 R18):
//! text would otherwise be shaped, boolean groups' path ops run and vectors' outlines rebuilt
//! on every frame (and an outline several times per frame: fill, stroke, clip).
//!
//! Entries are keyed by layer id and checked against a copy of their inputs, so a stale entry
//! is never used, whatever document or preview the layer comes from.

use std::cell::RefCell;
use std::collections::HashMap;
use std::thread::LocalKey;
use vangogh_schema::NodeId;

/// Entries kept per kind of result; past that the memo starts over (the canvas shows far fewer).
const CAPACITY: usize = 4096;

pub(crate) type Memo<K, V> = RefCell<HashMap<NodeId, (K, V)>>;

/// The value derived from `key` for layer `id`: the remembered one if `key` is what it was
/// derived from, else `make()` (remembered). `make` may itself use the memo (nested booleans).
pub(crate) fn memo<K: PartialEq, V: Clone>(
    memo: &'static LocalKey<Memo<K, V>>,
    id: NodeId,
    key: K,
    make: impl FnOnce() -> V,
) -> V {
    let hit = memo.with(|m| m.borrow().get(&id).filter(|(k, _)| *k == key).map(|(_, v)| v.clone()));
    if let Some(v) = hit {
        return v;
    }
    remember(memo, id, key, make())
}

/// [`memo`] for inputs that are costly to copy: `same` checks the remembered key against them,
/// and `key` copies them only when a value is derived again.
pub(crate) fn memo_with<K, V: Clone>(
    memo: &'static LocalKey<Memo<K, V>>,
    id: NodeId,
    same: impl FnOnce(&K) -> bool,
    key: impl FnOnce() -> K,
    make: impl FnOnce() -> V,
) -> V {
    let hit = memo.with(|m| m.borrow().get(&id).filter(|(k, _)| same(k)).map(|(_, v)| v.clone()));
    if let Some(v) = hit {
        return v;
    }
    let v = make();
    remember(memo, id, key(), v)
}

fn remember<K, V: Clone>(memo: &'static LocalKey<Memo<K, V>>, id: NodeId, key: K, v: V) -> V {
    memo.with(|m| {
        let mut m = m.borrow_mut();
        if m.len() >= CAPACITY {
            m.clear();
        }
        m.insert(id, (key, v.clone()));
    });
    v
}
