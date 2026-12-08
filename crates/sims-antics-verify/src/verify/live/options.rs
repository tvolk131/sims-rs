//! What the live checker observes, and how far it explores (`LiveOptions`).

/// Bounds and observation policy for `check_bhav_live_equivalent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiveOptions {
    /// Most paths explored per tree and entry point before giving up.
    pub max_paths: usize,
    /// Most instructions one path may execute before giving up (loops).
    pub max_steps: usize,
    /// Most pairs of paths with different summaries checked for joint feasibility. A
    /// pair whose conditions contain one branch with opposite outcomes is ruled out
    /// without a check and does not count.
    pub max_pair_checks: usize,
    /// Compare the scratch-pointer state at events and at exit. A caller that reads
    /// Global 34 right after the call observes it (`expression.rs:31`).
    pub observe_scratch_pointer: bool,
    /// Compare the frame's final parameters and locals (on by default). They stay in
    /// the frame storage after the tree returns and become the initial locals of a
    /// later frame at the same depth (`interpreter.rs:1216`), which can read them before
    /// writing them. A difference here is only ever a possible one: it shows only if
    /// such a reader runs.
    pub observe_frame_residue: bool,
    /// Compare the thread's last branch result where something reads it: at exit
    /// (popping the frame of the tree an action started records it in the person's
    /// last action, `object_uses.rs:246`) and before primitives, which may start a tree
    /// that reads it (`found_action.rs:102`, `idle.rs:187`). Two trees that return the
    /// same value from differently-worded final tests differ here. Behavioral mode
    /// ignores it ([`Self::observes_last_result`]).
    pub observe_last_result: bool,
    /// Compare under the behavioral relation (`verify-equiv --behavioral`,
    /// `docs/decisions/20261123-verifier-behavioral-mode.md`): node numbers and frame
    /// storage are not observed. Primitives, calls, reads and writes of untracked
    /// memory, exits, tracked cells, and whether and how a path faults still are. Implies
    /// that frame residue and the last branch result are not observed.
    pub behavioral: bool,
    /// Compare the last branch result on paths that fault (on by default, whatever
    /// `observe_last_result` says). A fault keeps it: play-mode recovery rebuilds an
    /// object's frame with the result its last primitive took (`visits.rs:280`), and
    /// resets a person after copying it into the person's last-action flags
    /// (`people.rs:1297`). Turning this off (`verify-equiv --ignore-fault-last-result`)
    /// is an assumption that nothing reads it after a fault, which the CLI prints.
    /// Behavioral mode ignores it ([`Self::observes_fault_last_result`]).
    pub observe_fault_last_result: bool,
    /// Compare the scratch-pointer state on paths that fault (on by default, whatever
    /// `observe_scratch_pointer` says). A fault leaves it in the object's state
    /// (`World::scratch_ptrs`, cleared only when the object goes away), where the
    /// object's next `Expression` or `UI Effect` reading Global 34 observes it
    /// (`expression.rs:34`, `ui_effect.rs:371`). Turning this off
    /// (`verify-equiv --ignore-fault-scratch-pointer`) is an assumption that nothing
    /// reads it after a fault, which the CLI prints.
    pub observe_fault_scratch_pointer: bool,
    /// Bitmask of `me.temps[0..8]` (bit `k` = `temp[k]`) observed on normal exit
    /// (`Exit::True | Exit::False`) in behavioral mode (`behavioral == true`).
    ///
    /// Defaults to `0xFF` (observe all 8 temps). Strict mode (`behavioral == false`)
    /// ignores this mask and always observes all 8 temps; fault exits always observe
    /// all 8 temps in both modes.
    pub live_out_temps: u8,
    /// In behavioral mode (`behavioral == true`), allow an argument-less tree (`args == 0`)
    /// to transition between `locals == 0` and `locals > 0` when the caller has proven the
    /// tree is NOT `Callback::Main` (`OBJD`/`OBJf` slot 1). `Create New Object Instance`
    /// flags `0x02`/`0x10` only write the newly created object's bottom frame (`Main`,
    /// `sims-vm/src/factory.rs:532`, `create.rs:560`, `:588`), so non-`Main` trees cannot be
    /// entered as a bottom frame. Defaults to `false`; strict mode always ignores this flag.
    pub allow_locals_from_zero: bool,
}

impl LiveOptions {
    /// Whether final parameters and locals are compared.
    pub fn observes_residue(&self) -> bool {
        self.observe_frame_residue && !self.behavioral
    }

    /// Whether the last branch result is compared at a normal exit and before the
    /// events that may read it. Never in behavioral mode: a primitive that runs a tree
    /// (Run Tree By Name, a routing slot's Stand, Sit or door tree) reads it only after
    /// that tree's return overwrote it with the returned value
    /// (`interpreter/step.rs:431`), and every read before that (popping a frame that
    /// holds an object use, Gosub Found Action, Idle, a person's reset, forgetting a
    /// deleted object) only sets bit `0x20` of the person's last-action flags, which no
    /// gameplay path reads
    /// (`docs/decisions/20261208-antics-v3-1-wave5d4-behavioral-ignore-last-result.md`).
    pub fn observes_last_result(&self) -> bool {
        self.observe_last_result && !self.behavioral
    }

    /// Whether the last branch result is compared on paths that fault. Never in
    /// behavioral mode, for the reason [`Self::observes_last_result`] gives: play-mode
    /// recovery keeps it in a rebuilt object (`visits.rs:347`), whose fresh `Main` frame
    /// reaches it only through those same flag writes, and a reset person's last-action
    /// flags take it (`people.rs:1616`).
    pub fn observes_fault_last_result(&self) -> bool {
        self.observe_fault_last_result && !self.behavioral
    }
}

impl Default for LiveOptions {
    fn default() -> Self {
        Self {
            max_paths: 4096,
            max_steps: 2048,
            max_pair_checks: 250_000,
            observe_scratch_pointer: true,
            observe_frame_residue: true,
            observe_last_result: true,
            behavioral: false,
            observe_fault_last_result: true,
            observe_fault_scratch_pointer: true,
            live_out_temps: 0xFF,
            allow_locals_from_zero: false,
        }
    }
}
