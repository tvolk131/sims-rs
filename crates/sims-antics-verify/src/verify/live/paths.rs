//! Exits, locations and steps of a path.

use super::*;

// ============================================================================
// Paths
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Exit {
    True,
    False,
    Error,
    /// A VM trap the checker models (`sims-vm` native error code).
    Trap(u16),
    /// A jump to a node past the end of the tree: the target and the tree's length,
    /// which are both in the VM's error (`Trap::InvalidBranch`, `interpreter.rs:1484`).
    BadNode(u8, usize),
    /// A primitive or call that failed (its error is not modeled).
    PrimitiveFault,
    /// An operand the checker does not track, or a local the tree may not have
    /// written, that the VM failed to read or write (its error is not modeled).
    OperandFault,
}

impl std::fmt::Display for Exit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::True => write!(f, "return true"),
            Self::False => write!(f, "return false"),
            Self::Error => write!(f, "error"),
            Self::Trap(NEGATIVE_SQRT) => write!(f, "square root of a negative number"),
            Self::Trap(code) => write!(f, "VM trap {code:#x}"),
            Self::BadNode(n, count) => {
                write!(f, "jump to missing node {n} of a {count}-node tree")
            }
            Self::PrimitiveFault => write!(f, "a failing primitive or call"),
            Self::OperandFault => write!(f, "a failing operand"),
        }
    }
}

/// Where an `Expression` operand lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Loc {
    Literal(i16),
    Param(usize),
    Local(usize),
    Tracked(Cell),
    Trap(u16),
    /// Memory the checker does not track; `indirect` is `param[idx]` for scope 22.
    Opaque(Option<Val>),
}

pub(super) enum Step {
    Continue(PathState),
    Done(PathSummary),
}
