use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use vangogh_schema::NodeId;

/// A hash map keyed by node id, with a hash made for ids: two multiplies instead of SipHash.
/// Bulk edits look ids up hundreds of thousands of times (H1 R17). Ids are per-session counters
/// from the document's own editing sessions; the flood protection of a keyed hash isn't needed.
pub(crate) type IdMap<V> = HashMap<NodeId, V, BuildHasherDefault<IdHasher>>;

/// FxHash's mixing step (rustc's hasher) over the id's two numbers.
#[derive(Default)]
pub(crate) struct IdHasher(u64);

impl Hasher for IdHasher {
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u32(u32::from(*b));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(n)).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

/// Mints node ids for one editing session. Ids never collide across sessions because the
/// document host hands out distinct session numbers.
#[derive(Debug, Clone)]
pub struct IdGen {
    session: u32,
    next: u32,
}

impl IdGen {
    /// Start after the highest counter this session has already used in `doc`.
    pub fn for_session(session: u32, doc: &crate::Doc) -> IdGen {
        // Mode ids come from the same counters.
        let used = doc.document().nodes.keys().copied().chain(doc.minted_ids());
        let max = used.filter(|id| id.session == session).map(|id| id.counter).max();
        // A session whose counter ran out can't make new ids (a client asks for another session).
        IdGen { session, next: max.map_or(1, |m| m.checked_add(1).expect("session id counter exhausted")) }
    }

    pub fn session(&self) -> u32 {
        self.session
    }

    pub fn next_id(&mut self) -> NodeId {
        let id = NodeId::new(self.session, self.next);
        self.next += 1;
        id
    }
}

/// Session numbers from here up to [`crate::DERIVED_SESSIONS`] name what was copied in from
/// another file (a library's definitions, or what a paste from another file needed): derived
/// from the source file and the id there ([`library_id`]), so copying the same item again — by
/// another paste, an update, another replica — names the same node. Editing sessions are
/// numbered from 1 and never get this far.
pub const LIBRARY_SESSIONS: u32 = 1 << 30;

/// The id that node `id` of file `file_key` takes when copied into another file.
pub fn library_id(file_key: &str, id: NodeId) -> NodeId {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in file_key.bytes().chain(id.session.to_le_bytes()) {
        h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    }
    h ^= h >> 29;
    NodeId::new(LIBRARY_SESSIONS | ((h as u32) & (LIBRARY_SESSIONS - 1)), id.counter)
}
