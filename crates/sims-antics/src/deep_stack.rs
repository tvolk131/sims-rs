//! Runs the recursive passes (the parsers, the v2 lowering with its MIR passes, the `.air`
//! lowering) on a thread with a large stack, so the deepest nesting the parsers accept (300
//! levels) cannot overflow a caller's small one: a test thread has 2 MiB, and an unoptimized
//! build spends tens of KiB of stack per nesting level in the lowering. Only the pages used
//! are committed. Calls made on such a thread run directly.

use std::cell::Cell;

/// The stack each deep-recursion thread gets.
const DEEP_STACK: usize = 512 << 20;

thread_local! {
    static ON_DEEP_STACK: Cell<bool> = const { Cell::new(false) };
}

/// Runs `f` on a thread with [`DEEP_STACK`] of stack, or directly when already on one (or when
/// no such thread can be made). A panic in `f` is the caller's.
pub(crate) fn run<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    if ON_DEEP_STACK.with(Cell::get) {
        return f();
    }
    let mut f = Some(f);
    let modes = crate::v2::thread_modes();
    let overlay = crate::v2::loader::current_source_overlay();
    let out = std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .name("sims-antics-deep".to_owned())
            .stack_size(DEEP_STACK)
            .spawn_scoped(scope, || {
                ON_DEEP_STACK.with(|d| d.set(true));
                crate::v2::set_thread_modes(modes);
                let _overlay = crate::v2::loader::SourceOverlayGuard::set(overlay);
                (f.take().expect("taken once"))()
            });
        thread.ok().map(|t| match t.join() {
            Ok(v) => v,
            Err(panic) => std::panic::resume_unwind(panic),
        })
    });
    match out {
        Some(v) => v,
        None => (f.take().expect("the thread did not start"))(),
    }
}
