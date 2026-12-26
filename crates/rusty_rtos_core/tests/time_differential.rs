//! The wall-time conversions against the plain 64-bit arithmetic they are
//! written to avoid.
//!
//! `pdMS_TO_TICKS`, `pdTICKS_TO_MS` and `Duration` divide 64-bit numbers by
//! constants, which a 32-bit target does by calling the compiler's runtime.
//! The crate takes shorter routes to the same answers; the long way round is
//! kept here, as the oracle, at every rate and width that has a route of its
//! own.

#![allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)]

use rusty_rtos_core::config::Config;
use rusty_rtos_core::tick::{Bits16, Bits32, Bits64, TickWidth};
use rusty_rtos_core::time::Duration;

struct At<W, const HZ: u32>(core::marker::PhantomData<W>);

impl<W: TickWidth, const HZ: u32> Config for At<W, HZ> {
    type Tick = W;
    const TICK_RATE_HZ: u32 = HZ;
    const MAX_PRIORITIES: u8 = 5;
    const MINIMAL_STACK_SIZE: usize = 128;
    const MAX_TASK_NAME_LEN: usize = 16;
    const TIMER_TASK_PRIORITY: u8 = 4;
    const TIMER_TASK_STACK_DEPTH: usize = 128;
}

fn ms_to_ticks(ms: u64, hz: u64, max: u64) -> u64 {
    ms.checked_mul(hz).map_or(max, |n| n / 1000).min(max)
}

fn ticks_to_ms(ticks: u64, hz: u64) -> u64 {
    ticks.checked_mul(1000).map_or(u64::MAX, |n| n / hz.max(1))
}

fn to_ticks(micros: u64, hz: u64, max: u64) -> u64 {
    let secs = (micros / 1_000_000).checked_mul(hz);
    let rem = (micros % 1_000_000).checked_mul(hz).map(|n| n / 1_000_000);
    match (secs, rem) {
        (Some(a), Some(b)) => a.saturating_add(b).min(max),
        _ => max,
    }
}

fn check<W: TickWidth, const HZ: u32>(n: u64) {
    let (hz, max) = (u64::from(HZ), W::MAX);
    let bits = W::BITS;
    assert_eq!(
        At::<W, HZ>::ms_to_ticks(n),
        ms_to_ticks(n, hz, max),
        "ms_to_ticks({n}) at {hz} Hz, {bits} bits"
    );
    assert_eq!(
        At::<W, HZ>::ticks_to_ms(n),
        ticks_to_ms(n, hz),
        "ticks_to_ms({n}) at {hz} Hz"
    );
    let d = Duration::micros(n);
    assert_eq!(
        d.to_ticks::<At<W, HZ>>(),
        to_ticks(n, hz, max),
        "{n} us to ticks at {hz} Hz, {bits} bits"
    );
    assert_eq!(d.as_millis(), n / 1000, "{n} us to ms");
}

fn every_rate<W: TickWidth>(n: u64) {
    // Rates that divide a second's milliseconds or microseconds, multiples of
    // them, powers of two, and the ends of the type. Zero is a rate
    // `validate` refuses, and still must not panic or change its answer.
    check::<W, 0>(n);
    check::<W, 1>(n);
    check::<W, 7>(n);
    check::<W, 100>(n);
    check::<W, 128>(n);
    check::<W, 250>(n);
    check::<W, 1000>(n);
    check::<W, 3000>(n);
    check::<W, 8000>(n);
    check::<W, 32_768>(n);
    check::<W, 65_535>(n);
    check::<W, 65_536>(n);
    check::<W, 65_537>(n);
    check::<W, 1_000_000>(n);
    check::<W, 4_000_000>(n);
    check::<W, { u32::MAX }>(n);
}

fn every_width(n: u64) {
    every_rate::<Bits16>(n);
    every_rate::<Bits32>(n);
    every_rate::<Bits64>(n);
}

#[test]
fn conversions_agree_with_plain_arithmetic() {
    // Around every power of two, and around where each multiply overflows.
    for bit in 0..64 {
        for d in 0..4 {
            every_width((1u64 << bit).wrapping_add(d));
            every_width((1u64 << bit).wrapping_sub(d));
        }
    }
    for by in [
        1000u64,
        7000,
        1_000_000,
        32_768,
        65_537,
        100_000,
        u64::from(u32::MAX),
    ] {
        for top in [
            u64::MAX,
            u64::from(u32::MAX) * 1000,
            u64::from(u32::MAX) * 1_000_000,
            u64::from(u32::MAX),
        ] {
            for d in 0..3 {
                every_width((top / by).wrapping_add(d));
                every_width((top / by).wrapping_sub(d));
                every_width(top.wrapping_sub(d));
            }
        }
    }
    // And a spread of everything else, at every magnitude.
    let mut x = 0x5eed_0003_u64;
    for i in 0..if cfg!(miri) { 50 } else { 20_000 } {
        x = x
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        every_width(x >> (i % 64));
    }
}
