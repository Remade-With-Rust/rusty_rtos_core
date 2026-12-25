# rusty_rtos_core — the ledger

Every number this package claims, with the run that produced it. A row
without a method is not a number. Counters before clocks; an external oracle
before a self-metric; the method line names the machine, the pinning, the arm
order and the null-arm floor for anything timed.

## Instruction counts: 17 wins in six veins, and what was refuted (2026-12-25)

Two new instruments, kept in `bench/`: `rv32-ir`, 20 rows over this crate
alone, and `rv32-kernel`, the kernel's own 34 rows built over THIS core (it
wants `rusty_rtos_kernel` and `rusty_rtos_port` checked out beside this repo).
Base is `98e45d4`, which holds the benches and no change to the crate.

| | base | now | |
|---|---:|---:|---:|
| 34 kernel rows, summed | 9,676,540 | 9,513,263 | **-1.69%**, no row above its base |
| 20 core rows, summed | 2,449,994 | 2,031,061 | -17.1% |

The largest kernel rows moved: `delay_one` -8.26%, `notify_timeout` -4.73%,
`group_wake` -4.53%, `suspended_wakes` -4.11%, `notify_wake` -4.04%,
`queue_wake` -3.85%, `smp_tick` -3.46%, `smp_queue` -3.40%. Two core rows end
above their base: `list_mixed` +0.56% (the empty-list test) and
`trace_project` +2.40% (the two handle fixes below).

Each row below is one commit, measured against the commit before it. The body
of each commit quotes every other row it moved, both ways.

| vein | commit | what | row | before | after | |
|---|---|---|---|---:|---:|---:|
| arena | `3ffc37f` | a free slot is marked in the sign bit | `smp_tick` | 85,629 | 84,219 | -1.6% |
| arena | `378ed7a` | the next generation is one add, one max | `arena_fill` | 234,724 | 233,124 | -0.7% |
| list | `258433d` | "in a list?" and "which list?" are one test | `delay_one` | 81,863 | 80,263 | -1.9% |
| list | `1ebd61a` | `head` reads links, not the count | `list_delayed` | 156,803 | 152,803 | -2.6% |
| list | `2e2c64b` | an empty list is an append | `delay_one` | 80,263 | 75,663 | -5.7% |
| list | `5fe871d` | the ordered insert does not walk an empty list | `timer_churn` | 1,134,991 | 1,126,380 | -0.8% |
| time | `10008ae` | a time that fits 32 bits divides in 32 | `ms_short` | 63,852 | 35,058 | -45.1% |
| time | `bba4d93` | a longer one by hand, not `__udivdi3` | `ms_long` | 107,558 | 52,471 | -51.2% |
| time | `76fe4a6` | `Duration` takes the same divisions | `span_long` | 257,845 | 135,910 | -47.3% |
| time | `680abde` | whole-microsecond ticks need one division | `span_short` | 79,472 | 42,862 | -46.1% |
| time | `c5fb6c2` | milliseconds at 1000 Hz are ticks already | `ms_short` | 33,055 | 26,466 | -19.9% |
| text | `863e218` | a handle prints without `fmt::Arguments` | `text_handles` | 67,552 | 39,832 | -41.0% |
| text | `65374b3` | a tick prints without it | `text_ticks` | 110,993 | 86,863 | -21.7% |
| text | `aa2d61f` | a priority prints without it | `text_small` | 53,804 | 50,611 | -5.9% |
| tick | `1426db0` | `get` says how wide the count is | `ticks_32` | 130,795 | 126,535 | -3.3% |
| tick | `0a20550` | `overflows_by` compares with the room left | `ticks_16` | 142,363 | 137,563 | -3.4% |
| trace | `1fde61d` | the counting sink steps the low word | `trace_count` | 59,463 | 49,263 | -17.2% |

Only the arena and list commits reach a kernel row: their deltas add up to the
whole -163,277. The time, text, tick and trace rows are what an application, a
port or a trace sink pays.

**Fixes made afterwards, and their cost.** Four code defects: ticks could not
be compared at all (`509fc86`, 0), `Handle::from_parts` could forge the free
marker (`f7c3fa9`), a zero generation was not the null handle (`e35018f`), the
README example did not compile (`f2418cc`, 0). The two handle fixes cost 0 on
all 34 kernel rows and, on rows that build handles from runtime values,
`trace_count` +1,801, `trace_project` +2,000, `text_handles` +404 in total,
`handle_words` -178.

**Refuted.** Sums are over the 34 kernel rows unless a row is named.

| vein | idea | result |
|---|---|---|
| arena | remember the first free slot | `arena_fill` and churn down over half, kernel +26,672 (`task_churn` +2.96%); an exact hint +17,881 |
| arena | explicit loop in place of `position` | +4,178 |
| arena | `#[inline]` on `try_insert` | 0; `arena_fill` -10.8%, `arena_churn` +0.33%. The bench's inlining, not the kernel's: not taken |
| arena | `insert` not built on `try_insert` | 0; `arena_fill` -11.3%, `arena_churn` +0.33%: the same effect, not taken |
| arena | mask the generation on every `from_parts` | +39,424, so the arena mints through a private constructor |
| list | `head` on the count alone / early return / `first != end` | +7,867 / +9,657 / +14,455 |
| list | container stored as list + 1 | +10,044 |
| list | `link_between` reading the list's record first | +3,966 |
| list | `unlink` clearing the container first; its length read last | +1,816; 0 |
| list | the first item read once for the empty test and the walk | +103,309 |
| list | the empty test only where the item keeps its value | -9,300, against -23,467 taken |
| list | walk by reference; one lookup in `next_round_robin`; `inline(always)` on `link_between`; `move_to_end` cursor first | identical |
| handle | equality without its branch | -4,014, but `handle_words` +5.56% and `set_admin` +0.40%; generation first +6,866 |
| time | 64-bit remainder / a million as a runtime divisor | `span_long` +47.9% / +41.4% |
| time | the long division out of line and cold | `ms_long` 71,073 against 52,471 |
| tick | the room compare inside `checked_add` | `ticks_16` -4.53%, `ticks_32` +1.23%, `ticks_64` +0.29% |
| tick | `checked_add` with its sum unmasked | +8.94% / +9.93% |
| trace | `checked_add` / `+ (n != MAX)` in the counter | `trace_count` 51,863 / 52,863 against 49,263 |

**On a newer kernel** (its own optimisation branch, `223d5cb`) everything after
`1ebd61a`, fixes included, is worth -76,105 of 9,020,322, no anchor moved, `timer_wheel` +0.83% the largest loss. That kernel's own suite, built
against this core, passes: 192 tests, 0 failed, 4 ignored.

**Not measured:** any clock, any chip, and the `list.c` comparison in the
README, which is `bench/list-cost` in the umbrella and predates these commits.

Method: rv32imac, `-O2`, no LTO, QEMU `-icount shift=0`, `minstret` read around
each row, so a count repeats to the digit; every row carries an anchor of the
work it did, and no anchor moved in any commit. `bench/rv32-ir/run.sh` and
`bench/rv32-kernel/run.sh`; `run.sh census [row]` for where a row goes.

## The build fact (2026-09-09, K0)

| gate | result | method |
|---|---|---|
| `cargo test --workspace` on the host | 34 tests pass, 0 fail (31 unit, 2 in `tests/no_panic.rs`, 1 in `rusty_rtos_alloc`; 1 doc-test ignored by design) | Windows 11 host, `rustc 1.98.0` from `rust-toolchain.toml` |
| `cargo check -p rusty_rtos_core --no-default-features` and `--features alloc` on `thumbv7em-none-eabihf`, `thumbv8m.main-none-eabihf`, `riscv32imac-unknown-none-elf`, `riscv32imafc-unknown-none-elf` | all 8 rungs pass | `kairos check rusty_rtos_core --fmt --clippy --test --deny` (the fleet gate), exit 0 |
| `cargo clippy --workspace --all-targets -- -D warnings` under the workspace lint policy | clean | same run; `unwrap`/`expect`/`panic`/`todo`/`unimplemented` = deny, `indexing_slicing` + `arithmetic_side_effects` = warn under `-D warnings` |
| `cargo fmt --all -- --check` | clean | same run |
| `cargo deny check` | advisories ok, bans ok, licenses ok, sources ok | same run; `deny.toml` bans `*-sys`, `ring`, `aws-lc-sys`; one unmatched licence allowance (`Zlib`) is a warning, not a failure |
| `cargo audit` | 0 advisories | 17 locked crates (the dev/`std` closure; the `no_std` core itself has none); advisory-db of 2026-09-09, 1243 advisories |
| `cargo +nightly miri test -p rusty_rtos_core --lib` | 31 unit tests pass under Miri (77 s) | miri 0.1.0 (2026-09-08) on the Windows host; the two `tests/no_panic.rs` sweeps are ignored under Miri only (`#[cfg_attr(miri, ignore)]`), since a 50k-iteration sweep takes hours in the interpreter; a full `cargo miri test` was stopped at 15 minutes before that attribute existed |
| `rusty_rtos_alloc` on the four bare-metal targets: `--no-default-features` and `--features small-metal`, under `RUSTFLAGS="--cfg ra_single_threaded --cfg ra_small_profile"` | all 8 rungs pass (2026-09-09) | the seam's firmware half: rusty_alloc 2.0.4's own opt-ins; without `ra_single_threaded` it refuses to compile, by design (verified); `std` + `small-metal` on the host stays inert (verified). No board has run it: K4's row |
| `tests/no_panic.rs` | 50,000 random constructions/conversions and 200 rounds × 500 random arena/list operations, no panic, invariants hold each step | LCG-seeded (fixed seed, reproducible), asserts arena occupancy, handle generation monotonicity, list ordering and cursor validity |

No speed number, no size number: nothing here has been timed or sized. Nothing
has run on a chip. The first oracle number belongs to `rusty_rtos_kernel`
(K1): a `dynamic` trace identical to `oracle/traces/dynamic.trace.zst` in the
umbrella (24,403 lines, reproducible; `kairos oracle cat dynamic` prints it;
umbrella `docs/LEDGER.md`).
