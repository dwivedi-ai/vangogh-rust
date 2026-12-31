//! Keep the server's memory near what it holds, not near its busiest moment.
//!
//! Saving a large file (a snapshot, a version) briefly allocates its whole serialized form and
//! many short-lived values on whichever worker thread runs it. glibc gives each thread its own
//! heap ("arena") and keeps every arena at its high-water mark, so on a 90,000-layer document a
//! run of accepts left ~720 MB freed but never returned (measured 2026-12-15: 1,427 MB idle with
//! the default arenas, 703 MB with two). Reading one costs about twelve times its size, freed as
//! soon as Home's picture is drawn. Two arenas and a trim after each big read or write return it.

/// Allow at most two glibc heaps. Call before any thread starts (before the async runtime).
pub fn limit_heaps() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: mallopt only adjusts allocator tuning; called once, before other threads exist.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
}

/// Return freed heap memory to the system (after reading, writing or closing a file).
pub fn give_back() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: malloc_trim is thread-safe and only releases memory that is already free.
    unsafe {
        libc::malloc_trim(0);
    }
}
