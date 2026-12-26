//! The application hooks as a trait.
//!
//! `vApplicationIdleHook`, `vApplicationTickHook`,
//! `vApplicationMallocFailedHook`, `vApplicationStackOverflowHook`,
//! `vApplicationDaemonTaskStartupHook` and the sleep-processing macros are
//! link-time symbols in C, switched on by `configUSE_*_HOOK`. Here they are
//! methods with no-op defaults on one trait, so a firmware implements the ones
//! it wants and forgets none.
//!
//! **Not wired yet.** The kernel has no parameter to take a [`Hooks`] through,
//! so nothing calls these: an implementation compiles and never runs.

use crate::handle::{StreamBufferHandle, TaskHandle, TimerHandle};

/// The application's hooks. Every method has a no-op default.
pub trait Hooks {
    /// `vApplicationIdleHook`: called by the idle task on every pass. Must
    /// not block. On the sim port this is also where a tick is delivered
    /// (umbrella `ORACLES.md`, the sim contract).
    fn idle(&self) {}

    /// `vApplicationPassiveIdleHook` (SMP): the passive idle tasks' hook.
    fn passive_idle(&self) {}

    /// `vApplicationTickHook`: called from the tick interrupt. Must not block.
    fn tick(&self) {}

    /// `vApplicationMallocFailedHook`: an allocation through the [`crate::heap::Heap`]
    /// seam returned `None`.
    fn malloc_failed(&self) {}

    /// `vApplicationStackOverflowHook`: the named task overflowed its stack.
    fn stack_overflow(&self, _task: TaskHandle, _name: &str) {}

    /// `vApplicationDaemonTaskStartupHook`: the timer daemon task's first run.
    fn daemon_startup(&self) {}

    /// `configPRE_SLEEP_PROCESSING(x)`: before a tickless sleep of the given
    /// expected length; may shorten it by returning a smaller value.
    fn pre_sleep(&self, expected_idle_ticks: u64) -> u64 {
        expected_idle_ticks
    }

    /// `configPOST_SLEEP_PROCESSING(x)`: after a tickless sleep.
    fn post_sleep(&self, _expected_idle_ticks: u64) {}

    /// `configPRE_SUPPRESS_TICKS_AND_SLEEP_PROCESSING(x)`: may veto a
    /// tickless sleep by returning `0`.
    fn pre_suppress_ticks(&self, expected_idle_ticks: u64) -> u64 {
        expected_idle_ticks
    }
}

/// No hooks at all: every method is the default no-op.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct NoHooks;

impl Hooks for NoHooks {}

/// `vApplicationTickHook`, as something that can actually reach the kernel.
///
/// [`Hooks::tick`] takes `&self` and so can only touch state of its own.
/// That is enough for a hook that counts, and not enough for the ones the
/// FreeRTOS standard demos install: they call the `FromISR` half of the
/// API — `xQueueOverwriteFromISR`, `xQueueSendFromISR`,
/// `xEventGroupSetBitsFromISR`, `xSemaphoreGiveFromISR` — from inside the
/// tick interrupt, which is the only place several of them are exercised
/// at all.
///
/// So this seam hands the kernel to the hook. It is `Copy` and takes
/// `self` by value because the kernel holds it: the kernel copies it out,
/// runs it, and stores what comes back, which is what lets the hook borrow
/// the kernel mutably without borrowing itself twice. A hook that reads
/// `kernel`'s own copy of itself sees the value from before this call —
/// there is no reason to, and the borrow checker is not the thing stopping
/// you.
///
/// `K` is the kernel type. The kernel is generic over the hook and the
/// hook is generic over the kernel; that is not circular, because both are
/// resolved to one concrete pair at the point a firmware names them.
pub trait TickHook<K>: Copy {
    /// Run one tick's worth of interrupt-context work.
    ///
    /// Called from inside the kernel's tick entry, at exactly the point
    /// `xTaskIncrementTick` calls `vApplicationTickHook` — including the
    /// second call site, where the scheduler is suspended and the tick is
    /// only being pended. Must not block.
    ///
    /// This one *is* handed a copy of the hook to return, because it runs
    /// in interrupt context: the from-ISR calls it may make take no counted
    /// critical section, so no tick can land inside it and no second hook
    /// call can run while this one holds its copy. The other two methods
    /// run on the daemon task, where that is not true — see
    /// [`TickHook::timer`].
    fn tick(self, kernel: &mut K) -> Self;

    /// Whether [`TickHook::tick`] would do anything for this value.
    ///
    /// `false` promises that `tick` would hand `self` back untouched and
    /// touch nothing in the kernel, and lets the kernel skip the call --
    /// and with it the copy of the hook out and the copy back that the
    /// by-value signature costs on every tick. For a hook that is an enum
    /// over several interrupt halves, the copies are the size of the
    /// largest one whichever is installed: 448 bytes, twice a tick, in the
    /// demo's sim, for scenarios with no interrupt half at all.
    ///
    /// The default is `true`, which is always correct.
    fn wants_tick(&self) -> bool {
        true
    }

    /// `TimerCallbackFunction_t`: what a software timer runs when it
    /// expires, on the daemon task.
    ///
    /// A callback is a function pointer in the C. Here it is a small number
    /// the application switches on, because a kernel with no pointers
    /// cannot hold one — `callback` is that number and `id` is
    /// `pvTimerID`. Both are the timer's own, set when it was created.
    ///
    /// # Why this one is not handed a copy of the hook
    ///
    /// [`TickHook::tick`] runs in interrupt context, where nothing it calls
    /// can produce another tick, so a copy is safe there: no second hook
    /// call can run inside it. A timer callback runs on the daemon *task*,
    /// and every kernel call it makes takes a critical section whose exit
    /// can be the one that produces a tick — so the tick hook can run
    /// inside this one, and whatever it wrote would be lost the moment a
    /// copy taken beforehand was stored back over it. The C has the same
    /// re-entrancy and no trouble with it, because its state is `static`
    /// and every read is a fresh one. Reach the state the same way, through
    /// the kernel, one short read-modify-write at a time.
    fn timer(_kernel: &mut K, _timer: TimerHandle, _callback: u16, _id: u64) {}

    /// `PendedFunction_t`: what `xTimerPendFunctionCall` defers to the
    /// daemon task, named the same way.
    ///
    /// This is how an interrupt reaches something it may not touch itself.
    /// `xEventGroupSetBitsFromISR` is the standard example: an interrupt
    /// cannot walk an event group's waiting list, so it hands the work
    /// over.
    ///
    /// It runs on the daemon task, so it reaches the hook's state through
    /// the kernel, for the reason [`TickHook::timer`] gives.
    fn pended(_kernel: &mut K, _function: u16, _param1: u64, _param2: u64) {}

    /// `sbSEND_COMPLETED`: what a finished send does about the reader.
    ///
    /// The kernel's own answer is to notify the task waiting to receive,
    /// and that is what happens when this returns `false` — which is the
    /// default, and what the C's default macro expands to.
    ///
    /// It is a seam because FreeRTOS makes it one. `MessageBufferAMP`
    /// redefines the macro to pretend the reader is on another core: the
    /// send posts the buffer's handle to a control buffer and pokes what
    /// stands in for the other core's interrupt, which reads the handle
    /// back and *then* notifies. Returning `true` says the hook did all of
    /// that and the kernel must not notify as well.
    ///
    /// Like [`TickHook::timer`] this runs on a task — the sending one —
    /// so it reaches the hook's state through the kernel rather than
    /// holding a copy across the calls it makes.
    fn send_completed(_kernel: &mut K, _buffer: StreamBufferHandle) -> bool {
        false
    }
}

/// `configUSE_TICK_HOOK 0`: no tick hook.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct NoTickHook;

impl<K> TickHook<K> for NoTickHook {
    fn tick(self, _kernel: &mut K) -> Self {
        self
    }

    fn wants_tick(&self) -> bool {
        false
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn defaults_pass_the_sleep_length_through() {
        let h = NoHooks;
        assert_eq!(h.pre_sleep(17), 17);
        assert_eq!(h.pre_suppress_ticks(17), 17);
        h.idle();
        h.tick();
        h.malloc_failed();
        h.stack_overflow(TaskHandle::NULL, "x");
        h.daemon_startup();
        h.post_sleep(1);
        h.passive_idle();
    }

    #[test]
    fn the_null_tick_hook_returns_itself_and_touches_nothing() {
        let mut kernel = 0_u32;
        let hook = NoTickHook;
        assert_eq!(TickHook::tick(hook, &mut kernel), NoTickHook);
        assert_eq!(kernel, 0);
        assert!(!TickHook::<u32>::wants_tick(&hook));
    }
}
