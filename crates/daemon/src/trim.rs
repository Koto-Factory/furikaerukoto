//! Gives freed heap memory back to the system after recording stops (#82).
//!
//! The ring buffer is thousands of packet-sized blocks between small
//! allocations that outlive it. When it is dropped, glibc keeps the freed
//! pages for the process: measured, a stopped daemon kept almost all of its
//! recording memory. `malloc_trim(0)` returns every free page, also in the
//! middle of the heap and in the per-thread arenas.
//!
//! This is the daemon's only `unsafe` code: one call into glibc.

/// Returns the free pages of every malloc arena to the system. A no-op
/// outside glibc (musl has no `malloc_trim`).
#[cfg(target_env = "gnu")]
#[allow(unsafe_code)]
pub fn release_free_memory() {
    unsafe extern "C" {
        fn malloc_trim(pad: usize) -> std::ffi::c_int;
    }
    // SAFETY: `malloc_trim` takes no pointers and only works on glibc's own
    // allocator state, under the allocator's locks; any thread may call it
    // at any time.
    unsafe {
        malloc_trim(0);
    }
}

/// Returns the free pages of every malloc arena to the system. A no-op
/// outside glibc (musl has no `malloc_trim`).
#[cfg(not(target_env = "gnu"))]
pub fn release_free_memory() {}
