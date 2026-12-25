//! This crate's exact rv32 rows: retired instructions per scenario.
//!
//! Each area has a row in the shape the kernel or a firmware asks for most and
//! one shaped differently: hit and stale, short and long, full and empty,
//! values in order and out of order. Every input comes through `black_box`,
//! every answer goes into the row's anchor, and each row is a function of its
//! own so one row's register pressure is not another's.
//!
//! `bench/rv32-kernel` prices the same crate from the kernel above it.
#![no_std]
#![no_main]
use panic_halt as _;
use riscv as _;
mod rig;
use core::fmt::Write;
use core::hint::black_box as bb;
use rig::{pass, row};

use rusty_rtos_core::arena::Arena;
use rusty_rtos_core::config::{Config, DefaultConfig, PosixDemoConfig};
use rusty_rtos_core::error::{Error, Result};
use rusty_rtos_core::handle::{Handle, QueueHandle, Task, TaskHandle};
use rusty_rtos_core::list::{slots_for, ItemId, ListId, Lists};
use rusty_rtos_core::priority::Priority;
use rusty_rtos_core::tick::{Bits16, Bits32, Bits64, Tick, TickWidth};
use rusty_rtos_core::time::{Duration, Timeout};
use rusty_rtos_core::trace::{CountTrace, Event, Scheduling, Trace};

const LAPS: u32 = if cfg!(feature = "tiny") { 4 } else { 200 };

// ------------------------------------------------------------- the anchors --

#[inline(always)]
fn mix(h: u32, v: u32) -> u32 {
    (h.rotate_left(5) ^ v).wrapping_mul(0x0100_0193)
}
#[inline(always)]
fn mix64(h: u32, v: u64) -> u32 {
    mix(mix(h, v as u32), (v >> 32) as u32)
}
fn code(e: Error) -> u32 {
    match e {
        Error::Busy => 0x1001,
        Error::NotActive => 0x1002,
        Error::Gone => 0x1003,
        Error::InvalidArgument => 0x1004,
        Error::InvalidHandle => 0x1005,
        Error::NoMemory => 0x1006,
        _ => 0x10ff,
    }
}
fn need<T>(r: Result<T>) -> T {
    match r {
        Ok(v) => v,
        Err(_) => panic!(),
    }
}
macro_rules! tally {
    ($h:ident, $r:expr) => {
        $h = match $r {
            Ok(v) => mix($h, u32::from(v)),
            Err(e) => mix($h, code(e)),
        }
    };
}

// --------------------------------------------------------------- the arena --

/// A control block's size: what the kernel's task and queue arenas hold.
#[derive(Clone, Copy, Default)]
struct Block {
    id: u32,
    body: [u32; 19],
}
type Blocks = Arena<Task, Block, 16>;

fn block(id: u32) -> Block {
    Block { id, body: [id; 19] }
}
fn filled(live: u32) -> (Blocks, [TaskHandle; 16]) {
    let mut a = Blocks::new();
    let mut hs = [TaskHandle::NULL; 16];
    for (i, h) in (0..live).zip(hs.iter_mut()) {
        *h = need(a.insert(block(i)));
    }
    (a, hs)
}

/// Create and delete behind twelve live objects: what a running system does.
#[inline(never)]
fn arena_churn(a: &mut Blocks) -> u64 {
    let mut h = 0;
    for lap in 0..LAPS {
        let x = need(a.insert(block(bb(lap))));
        h = mix(h, x.to_raw());
        let y = need(a.insert(block(bb(lap))));
        h = mix(h, y.to_raw());
        h = mix(h, a.discard(bb(x)) as u32);
        h = mix(h, a.remove(bb(y)).map_or(0, |b| b.body[7]));
        h = mix(h, a.discard(bb(x)) as u32);
    }
    u64::from(h) << 32 | a.len() as u64
}

/// Filled from empty, refused when full, emptied in another order.
#[inline(never)]
fn arena_fill(a: &mut Blocks) -> u64 {
    let mut h = 0;
    let mut hs = [TaskHandle::NULL; 16];
    for lap in 0..LAPS / 4 {
        for x in hs.iter_mut() {
            *x = need(a.insert(block(bb(lap))));
            h = mix(h, x.to_raw());
        }
        for _ in 0..3 {
            h = mix(h, a.try_insert(block(bb(9))).map_or_else(|b| b.id, |_| 0));
        }
        for i in 0..16 {
            h = mix(h, a.discard(bb(hs[(i * 7) & 15])) as u32);
        }
    }
    u64::from(h) << 32 | a.len() as u64
}

/// Lookups that hit.
#[inline(never)]
fn arena_resolve(a: &mut Blocks, hs: &[TaskHandle; 16]) -> u64 {
    let mut h = 0;
    for _ in 0..LAPS {
        for &x in &hs[..12] {
            h = mix(h, a.resolve(bb(x)).map_or(0, |b| b.id));
            if let Ok(b) = a.resolve_mut(bb(x)) {
                b.body[3] = b.body[3].wrapping_add(1);
            }
            h = mix(h, a.get(bb(x)).map_or(0, |b| b.body[3]));
        }
    }
    u64::from(h) << 32 | a.len() as u64
}

/// Lookups that miss: the null handle, one out of range, a stale one, one that
/// names a free slot -- and the walks over what is live.
#[inline(never)]
fn arena_miss_walk(a: &mut Blocks) -> u64 {
    let bad = [
        TaskHandle::NULL,
        Handle::from_parts(16, 1),
        Handle::from_parts(3, 9),
        Handle::from_raw(0x0001_000e),
    ];
    let mut h = 0;
    for _ in 0..LAPS {
        for &x in &bad {
            h = mix(h, a.resolve(bb(x)).map_or_else(code, |b| b.id));
            h = mix(h, a.contains(bb(x)) as u32);
        }
        for (x, b) in a.iter() {
            h = mix(h, x.to_raw() ^ b.id);
        }
        for i in 0..18 {
            h = mix(h, a.handle_at(bb(i)).map_or(7, Handle::to_raw));
        }
    }
    u64::from(h) << 32 | a.len() as u64
}

// --------------------------------------------------------------- the lists --

const LISTS: usize = 8;
type L = Lists<{ slots_for(20, LISTS) }, LISTS>;

fn walk(l: &L, h: u32) -> u64 {
    let mut h = h;
    for list in 0..LISTS as ListId {
        for i in l.iter(list) {
            h = mix(mix(h, u32::from(i)), l.value(i).unwrap_or(0) as u32);
        }
        h = mix(h, l.len(list).unwrap_or(99) as u32);
        h = mix(h, u32::from(l.cursor_of(list).unwrap_or(99)));
    }
    u64::from(h)
}

/// The ready lists: append, take turns, block (leave), come back.
#[inline(never)]
fn list_ready(l: &mut L) -> u64 {
    let mut h = 0;
    for i in 0..4 {
        need(l.insert_end(bb(2), bb(i)));
    }
    for _ in 0..LAPS {
        for _ in 0..4 {
            let i = need(l.next_round_robin(bb(2))).unwrap_or(99);
            h = mix(h, u32::from(i));
            tally!(h, l.unlink(i).map(|()| 1u8));
            h = mix(h, l.is_empty_of(bb(2)) as u32);
            tally!(h, l.insert_end(bb(3), i).map(|()| 1u8));
            tally!(h, l.is_empty(bb(3)));
            h = mix(h, l.remove(i).unwrap_or(99) as u32);
            tally!(h, l.insert_end(bb(2), i).map(|()| 1u8));
        }
        tally!(h, l.move_to_end(bb(2), bb(1)));
    }
    walk(l, h) << 32 | u64::from(h)
}

/// The delayed list: wake times mostly rising, taken from the head.
#[inline(never)]
fn list_delayed(l: &mut L) -> u64 {
    let mut h = 0;
    for lap in 0..LAPS {
        for i in 0..4u16 {
            let wake = u64::from(lap) * 8 + [3, 9, 9, 6][usize::from(i)];
            tally!(h, l.insert(bb(1), bb(i), bb(wake)).map(|()| 1u8));
        }
        tally!(
            h,
            l.insert_sorted(bb(1), bb(4), bb(u64::from(lap) * 8 + 9))
                .map(|()| 1u8)
        );
        while let Ok(Some(i)) = l.head(bb(1)) {
            h = mix64(h, l.value(i).unwrap_or(0));
            tally!(h, l.unlink(i).map(|()| 1u8));
            h = mix64(h, l.head_value(bb(1)).unwrap_or(1));
        }
    }
    walk(l, h) << 32 | u64::from(h)
}

/// Event lists and trouble: twelve waiters by priority, `portMAX_DELAY`,
/// refusals, removal from the middle, walks.
#[inline(never)]
fn list_mixed(l: &mut L) -> u64 {
    let mut h = 0;
    for lap in 0..LAPS / 4 {
        for i in 0..12u16 {
            need(l.set_value(bb(i), bb(u64::from((i * 5) & 7))));
            tally!(h, l.insert_keeping_value(bb(5), bb(i)).map(|()| 1u8));
        }
        tally!(h, l.insert(bb(5), bb(12), bb(u64::MAX)).map(|()| 1u8));
        tally!(h, l.insert(bb(5), bb(13), bb(u64::from(lap))).map(|()| 1u8));
        tally!(h, l.insert(bb(5), bb(13), bb(1)).map(|()| 1u8));
        tally!(h, l.insert_end(bb(9), bb(14)).map(|()| 1u8));
        tally!(h, l.insert_end(bb(5), bb(40)).map(|()| 1u8));
        tally!(h, l.unlink(bb(15)).map(|()| 1u8));
        tally!(h, l.move_to_end(bb(4), bb(2)));
        tally!(h, l.is_sorted(bb(5)));
        for i in l.iter(bb(5)) {
            h = mix(h, u32::from(i));
        }
        let mut at = l.head(bb(5)).unwrap_or(None);
        while let Some(i) = at {
            let (next, v) = l.next_and_value(i).unwrap_or((None, 0));
            h = mix64(h, v);
            at = next;
        }
        for i in 0..14u16 {
            let i = (i * 5) % 14;
            h = mix(h, l.container(bb(i)).unwrap_or(None).map_or(9, u32::from));
            h = mix(h, l.remove(bb(i)).unwrap_or(99) as u32);
        }
    }
    walk(l, h) << 32 | u64::from(h)
}

// ------------------------------------------------------- ticks, wall time --

/// The tick count's arithmetic at one width, wrap included.
#[inline(never)]
fn ticks<W: TickWidth>() -> u64 {
    let mut now = Tick::<W>::new(bb(W::MAX - 500));
    let start = now;
    let mut h = 0;
    for lap in 0..LAPS {
        for n in 0..8u64 {
            now = now.wrapping_add(bb(1));
            h = mix64(h, now.since(bb(start)));
            let wake = now.checked_add(bb(n * 40 + u64::from(lap)));
            h = mix(h, wake.is_some_and(|w| w.get() > bb(now).get()) as u32);
            h = mix(h, now.overflows_by(bb(n)) as u32);
            h = mix(h, (now == bb(start)) as u32);
        }
    }
    u64::from(h) << 32 ^ now.get()
}

struct Hz<const N: u32>;
impl<const N: u32> Config for Hz<N> {
    type Tick = Bits32;
    const TICK_RATE_HZ: u32 = N;
    const MAX_PRIORITIES: u8 = 5;
    const MINIMAL_STACK_SIZE: usize = 128;
    const MAX_TASK_NAME_LEN: usize = 16;
    const TIMER_TASK_PRIORITY: u8 = 4;
    const TIMER_TASK_STACK_DEPTH: usize = 128;
}

/// `pdMS_TO_TICKS` and back at three rates, for the times firmware uses.
#[inline(never)]
fn ms_short() -> u64 {
    let mut h = 0;
    for lap in 0..LAPS {
        let ms = u64::from(lap) * 97 + 5;
        h = mix64(h, DefaultConfig::ms_to_ticks(bb(ms)));
        h = mix64(h, Hz::<1000>::ms_to_ticks(bb(ms)));
        h = mix64(h, Hz::<128>::ms_to_ticks(bb(ms)));
        h = mix64(h, DefaultConfig::ticks_to_ms(bb(ms)));
        h = mix64(h, Hz::<1000>::ticks_to_ms(bb(ms)));
        h = mix64(h, Hz::<128>::ticks_to_ms(bb(ms)));
    }
    u64::from(h)
}

/// Values around and above 32 bits, up to `u64::MAX`.
const LONG: [u64; 8] = [
    4_294_967,
    4_294_968,
    0xffff_ffff,
    0x1_0000_0000,
    86_400_000 * 400,
    u64::MAX / 1000,
    u64::MAX / 1000 + 1,
    u64::MAX,
];

/// The same conversions past 32 bits.
#[inline(never)]
fn ms_long() -> u64 {
    let mut h = 0;
    for lap in 0..LAPS {
        let ms = LONG[lap as usize & 7] ^ u64::from(lap >> 3);
        h = mix64(h, DefaultConfig::ms_to_ticks(bb(ms)));
        h = mix64(h, Hz::<1000>::ms_to_ticks(bb(ms)));
        h = mix64(h, Hz::<128>::ms_to_ticks(bb(ms)));
        h = mix64(h, DefaultConfig::ticks_to_ms(bb(ms)));
        h = mix64(h, Hz::<1000>::ticks_to_ms(bb(ms)));
        h = mix64(h, Hz::<128>::ticks_to_ms(bb(ms)));
        h = mix64(h, PosixDemoConfig::ms_to_ticks(bb(ms)));
    }
    u64::from(h)
}

/// A `Duration` to a `Timeout`, as a blocking call spells it.
#[inline(never)]
fn span_short() -> u64 {
    let mut h = 0;
    for lap in 0..LAPS {
        let n = u64::from(lap) * 31 + 3;
        for d in [
            Duration::millis(bb(n)),
            Duration::micros(bb(n * 700)),
            Duration::secs(bb(n & 63)),
        ] {
            h = mix64(h, d.to_ticks::<DefaultConfig>());
            let t = Timeout::after::<Hz<1000>>(d);
            h = mix64(h, t.to_ticks::<Hz<1000>>());
            h = mix(h, t.blocks() as u32);
            h = mix64(h, d.as_millis());
        }
    }
    u64::from(h)
}

/// Spans of hours to centuries, and the saturating ends.
#[inline(never)]
fn span_long() -> u64 {
    let mut h = 0;
    for lap in 0..LAPS {
        let n = LONG[lap as usize & 7] ^ u64::from(lap >> 3);
        for d in [
            Duration::millis(bb(n)),
            Duration::micros(bb(n)),
            Duration::secs(bb(n)),
        ] {
            h = mix64(h, d.to_ticks::<DefaultConfig>());
            h = mix64(h, d.to_ticks::<Hz<32_768>>());
            h = mix64(h, d.as_millis());
        }
    }
    u64::from(h)
}

// ----------------------------------------------------------------- handles --

/// Handles across the C ABI and back, compared: a wait list search.
#[inline(never)]
fn handle_words() -> u64 {
    let mut h = 0;
    let mut hs = [TaskHandle::NULL; 8];
    for (i, x) in (1u32..).zip(hs.iter_mut()) {
        *x = Handle::from_parts(bb(i), bb(i * 3));
    }
    for lap in 0..LAPS {
        let raw = bb(((lap & 15) * 3) << 16 | (lap & 15));
        let want = TaskHandle::from_raw(raw);
        let hs = bb(&hs);
        h = mix(h, hs.iter().position(|&x| x == want).unwrap_or(9) as u32);
        h = mix(h, want.non_null().map_or_else(code, Handle::to_raw));
    }
    u64::from(h)
}

// -------------------------------------------------------------------- text --

/// Where a trace line goes: a byte sum stands for a UART.
struct Sink(u32, u32);
impl Write for Sink {
    #[inline(never)]
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for b in s.bytes() {
            self.0 = mix(self.0, u32::from(b));
        }
        self.1 += s.len() as u32;
        Ok(())
    }
}

/// Handles as a log prints them: small numbers.
#[inline(never)]
fn text_handles() -> u64 {
    let mut s = Sink(0, 0);
    for lap in 0..LAPS / 4 {
        let t: TaskHandle = Handle::from_parts(bb(lap & 15), bb(1 + lap));
        let q: QueueHandle = Handle::from_parts(bb(lap & 7), bb(lap & 3));
        let _ = write!(s, "{t:?} {q}\n");
    }
    u64::from(s.0) << 32 | u64::from(s.1)
}

/// Ticks at each width, short and long.
#[inline(never)]
fn text_ticks() -> u64 {
    let mut s = Sink(0, 0);
    for lap in 0..LAPS / 4 {
        let n = u64::from(lap);
        let _ = write!(s, "{} ", Tick::<Bits32>::new(bb(n * 997)));
        let _ = write!(s, "{:?} ", Tick::<Bits16>::new(bb(n)));
        let _ = write!(s, "{}\n", Tick::<Bits64>::new(bb(u64::MAX - n)));
    }
    u64::from(s.0) << 32 | u64::from(s.1)
}

/// Priorities and errors, and a padded number that keeps its padding.
#[inline(never)]
fn text_small() -> u64 {
    let mut s = Sink(0, 0);
    for lap in 0..LAPS / 4 {
        let p = need(Priority::new(bb(lap as u8 & 7), 8));
        let _ = write!(s, "{p} {} {:>8}\n", bb(Error::NotActive), bb(lap));
    }
    u64::from(s.0) << 32 | u64::from(s.1)
}

// --------------------------------------------------------------- the trace --

/// The lines of one switch, one queue round trip and one tick.
#[inline(always)]
fn a_lap<T: Trace>(s: &mut T, lap: u32) {
    let (tick, name) = (bb(u64::from(lap)), bb("worker"));
    let t: TaskHandle = Handle::from_parts(bb(1), bb(1));
    let q: QueueHandle = Handle::from_parts(bb(2), bb(1));
    s.event(tick, Event::TaskIncrementTick { tick });
    s.event(tick, Event::MovedTaskToReadyState { task: t, name });
    s.event(tick, Event::TaskSwitchedOut { task: t, name });
    s.event(tick, Event::TaskSwitchedIn { task: t, name });
    s.event(tick, Event::QueueSend { queue: q, name });
    s.event(tick, Event::QueueReceive { queue: q, name });
    s.event(
        tick,
        Event::TaskDelay {
            task: t,
            name,
            ticks: tick,
        },
    );
    s.event(tick, Event::LowPowerIdleBegin);
    s.event(tick, Event::LowPowerIdleEnd);
}

/// A counting sink called through one out-of-line `event`, as a kernel with
/// many trace points calls it.
struct Far<T>(T);
impl<T: Trace> Trace for Far<T> {
    #[inline(never)]
    fn event(&mut self, tick: u64, event: Event<'_>) {
        self.0.event(tick, event);
    }
}

#[inline(never)]
fn trace_count() -> u64 {
    let mut s = Far(CountTrace::default());
    for lap in 0..LAPS {
        a_lap(&mut s, lap);
    }
    (s.0.events << 40) ^ (s.0.switches << 20) ^ s.0.ticks
}

/// A sink that prints: the event's name, its subject, the tick.
struct Print(Sink);
impl Trace for Print {
    #[inline(never)]
    fn event(&mut self, tick: u64, event: Event<'_>) {
        self.0 .0 = mix64(self.0 .0, tick);
        let name = event.name();
        self.0 .0 = mix(self.0 .0, name.len() as u32 ^ u32::from(name.as_bytes()[2]));
        if let Some(s) = event.subject() {
            self.0 .0 = mix(self.0 .0, s.len() as u32 ^ u32::from(s.as_bytes()[1]));
        }
    }
}

#[inline(never)]
fn trace_project() -> u64 {
    let mut s = Scheduling::new(Print(Sink(0, 0)));
    for lap in 0..LAPS {
        a_lap(&mut s, lap);
    }
    u64::from(s.into_inner().0 .0)
}

#[riscv_rt::entry]
fn main() -> ! {
    let (mut a, _) = filled(12);
    row("arena_churn", || arena_churn(&mut a));
    let mut a = Blocks::new();
    row("arena_fill", || arena_fill(&mut a));
    let (mut a, hs) = filled(12);
    row("arena_resolve", || arena_resolve(&mut a, &hs));
    row("arena_miss_walk", || arena_miss_walk(&mut a));
    row("list_ready", {
        let mut l = L::new();
        move || list_ready(&mut l)
    });
    row("list_delayed", {
        let mut l = L::new();
        move || list_delayed(&mut l)
    });
    row("list_mixed", {
        let mut l = L::new();
        move || list_mixed(&mut l)
    });
    let _: ItemId = 0;
    row("ticks_16", ticks::<Bits16>);
    row("ticks_32", ticks::<Bits32>);
    row("ticks_64", ticks::<Bits64>);
    row("ms_short", ms_short);
    row("ms_long", ms_long);
    row("span_short", span_short);
    row("span_long", span_long);
    row("handle_words", handle_words);
    row("text_handles", text_handles);
    row("text_ticks", text_ticks);
    row("text_small", text_small);
    row("trace_count", trace_count);
    row("trace_project", trace_project);
    pass()
}
