//! The allocator seam: `rusty_alloc` as the family's global allocator on a
//! hosted target.
//!
//! Every hosted deliverable in Kairos (the demo runner, the C-ABI harness,
//! a Posix-port binary) declares its global allocator through this crate
//! and never names `rusty_alloc` itself. That is the house rule, and it buys
//! one thing: the exact pin and the profile are decided here once.
//!
//! **A library must never declare a global allocator.** A program may define
//! exactly one, so a library that declares it forces the choice on every
//! consumer and makes two such libraries impossible to link together. This
//! crate does not declare one either — it hands out the type, and the
//! deliverable's own `main.rs` does the declaring:
//!
//! ```ignore
//! #[global_allocator]
//! static ALLOC: rusty_rtos_alloc::Alloc = rusty_rtos_alloc::Alloc;
//! ```
//!
//! # On a chip: the `small-metal` half
//!
//! The kernel's own heaps are `rusty_rtos_heap` (the `heap_1` / `heap_4` /
//! `heap_5` remakes behind the `Heap` seam). A firmware that wants
//! `rusty_alloc`'s small-metal profile as its Rust global allocator (the
//! `heap_3` seam of K4, or any `alloc` use above the kernel) builds this
//! crate with `--no-default-features --features small-metal` and sets, in
//! its `.cargo/config.toml` or `RUSTFLAGS`:
//!
//! ```text
//! --cfg ra_single_threaded --cfg ra_small_profile
//! ```
//!
//! Both are rusty_alloc's own opt-ins: without the first it refuses to
//! build (its `no_std` profile assumes one thread), without the second it
//! builds and then allocates nothing (32 MiB segments). The firmware then
//! gives the allocator a region once, before the first allocation:
//!
//! ```ignore
//! use rusty_rtos_alloc::small_metal::{Region, good_region_size};
//!
//! #[global_allocator]
//! static ALLOC: rusty_rtos_alloc::Alloc = rusty_rtos_alloc::Alloc;
//! static HEAP: Region<{ good_region_size(220 * 1024) }> = Region::new();
//!
//! let usable = HEAP.give()?; // three whole 64 KiB segments: 196_608 bytes
//! ```
//!
//! The `?` there needs a nameable error, which is why [`small_metal`]
//! re-exports [`small_metal::PrimError`] and the four `FERR_*` codes it
//! can carry: `PrimError` is a `u32`, so the codes are the difference
//! between "the region was refused" and knowing which way.
//!
//! and builds with `panic = "abort"` (rusty_alloc aborts by panicking
//! without `std`). The seam compiles on `thumbv7em-none-eabihf`,
//! `thumbv8m.main-none-eabihf`, `riscv32imac-unknown-none-elf` and
//! `riscv32imafc-unknown-none-elf` under those flags (CI, and `kairos check`
//! through `cfgs` in `KAIROS.toml`); running it on a board is K4's ledger
//! row, not this crate's claim.

#![no_std]
#![forbid(unsafe_code)]

/// The global allocator type. A deliverable writes
/// `#[global_allocator] static A: Alloc = Alloc;` and nothing else.
pub use rusty_alloc_api::RustyAlloc as Alloc;

/// The pinned allocator version, so a binary can print what it is running
/// rather than what its manifest said.
pub use rusty_alloc_api::VERSION;

/// The firmware half: the fixed-region API a `no_std` deliverable hands the
/// allocator its memory through. Present only without `std` and with the
/// `small-metal` feature; see the crate docs for the two `--cfg` flags.
#[cfg(all(feature = "small-metal", not(feature = "std")))]
pub mod small_metal {
    // The whole recipe the crate docs above spell out, and nothing that
    // is not part of it. `PrimError` is what makes the documented
    // `HEAP.give()?` writable at all -- without it a firmware cannot name
    // the error type it is propagating -- and the four `FERR_*` codes are
    // what make it readable, because `PrimError` is a `u32` and a bare
    // integer says nothing about which way the geometry was wrong.
    pub use rusty_alloc::prim::fixed::{
        FERR_GEOMETRY, FERR_MISALIGNED, FERR_REGISTERED, FERR_TOO_SMALL, FIXED_PAGE, MIN_REGION,
        PrimError, REGION_ALIGN, Region, good_region_size, init_region, region_contains,
        region_for, region_stats, usable_bytes,
    };

    // Two things a firmware needs that are NOT in `prim::fixed`, which is
    // why a seam that re-exports the fixed-region API in one `pub use`
    // could not see them. That gap was reported to the allocator's
    // maintainers as "nothing exposes a per-allocation usable size or a
    // slow-path counter"; the answer came back that both already exist,
    // one module over — the same shape as the `PrimError` gap closed in
    // 2.1.0.
    //
    // * `usable_size(p)` answers what a request actually COST in bytes,
    //   which `region_stats()` cannot: it reports over region extents, so
    //   it does not move for a small allocation at all.
    // * `stats()` carries `generic`, `pages_fresh`, `extends` and
    //   `pages_retired` — the counters that say WHICH route an allocation
    //   took and what that route churned, deterministically and with no
    //   clock. On a part where the timing arm needs a quiet core, the
    //   counter arm needs nothing.
    pub use rusty_alloc::alloc::{stats, usable_size};
    pub use rusty_alloc::heap::Stats;
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_pin_is_what_the_manifest_says() {
        // Moving the pin is a conscious act: the manifest and this line change together.
        //
        // 2.2.1 (2026-09-28): a patch release, and a large one for a consumer.
        // `GlobalAlloc`'s methods became `#[inline]` as the `mimalloc` crate's
        // are, so rustc's `__rust_alloc`/`__rust_dealloc` shims carry the fast
        // path instead of jumping to it -- measured whole-program at -21.1%
        // and -5.8% on two deterministic Rust workloads. `realloc` now keeps a
        // block in place at ANY alignment when it fits (-27.3% on an
        // over-aligned buffer workload), and layouts aligned to two words come
        // from the natural size classes, which is every hashbrown table. Two
        // fixes came with it: growing a huge block no longer copies its whole
        // reservation, and process start-up makes 12 allocations where it made
        // 251. No API change, so the seam re-exports exactly what it did.
        //
        // 2.2.2 (2026-10-01): fixes only, no API change. 2.2.1 did not compile
        // on macOS (`mincore`'s out-vector type differs on Apple), so neither
        // did this crate's `alloc` feature there; 2.2.2 builds, and also asks
        // the Mach region table rather than `mincore` whether a managed range
        // is mapped, and fixes a `blockmap` abort under segment adoption.
        //
        // 2.2.5 (2026-10-08): fixes only, no API change. 2.2.1-2.2.4 failed to
        // build in an MSVC consumer that unwinds with LTO ("Bogus funclet pad
        // use": `dealloc` inlined the core's `asm!` goto into EH cleanup
        // funclets); 2.2.5 builds there. Moved with the portfolio rollout.
        //
        // 2.2.6 (2026-10-09): one fix, no API change. A free span merged with
        // its neighbour now keeps that neighbour's purged flag, so a span whose
        // pages were already returned to the OS is no longer treated as
        // committed. Moved with wave 1 of the portfolio release campaign.
        //
        // 2.6.0 (2026-11-14), via 2.3.1, 2.4.0 and 2.5.0 -- no change this seam
        // relies on. 2.3.1 reserves the default arena uncommitted and commits it
        // 32 MiB at a time (no 1 GiB commit charge on Windows or at a Linux
        // overcommit check); 2.4.0 purges by default after a real 10 ms delay
        // and stops a thread costing 32 MiB of Windows commit; 2.5.0 shortens
        // `GlobalAlloc::realloc`'s entry; 2.6.0 adds `core::alloc::Allocator`
        // behind a new, opt-in `allocator-api` feature. Moved with the
        // 2026-11-22 house-pins rollout.
        //
        // 2.8.0 (2026-12-24), via 2.7.0 and 2.7.1 -- no change to the API this
        // seam re-exports. 2.7.1 fixes a Windows leak that reaches a hosted
        // deliverable: a thread that allocated while it was exiting left its
        // heap registered and committed. It also fixes a double teardown after
        // an explicit `mi_thread_done`. 2.8.0 takes blocks of 1 KiB to 64 KiB
        // off the general path, and arms an arena's delayed purge after the
        // segment is free, so a purge pass can no longer skip it. Needs Rust
        // 1.88, as 2.6.0 already did; this crate's `rust-version` now says so.
        assert_eq!(super::VERSION, "2.8.0");
    }
}
