//! What goes wrong while a script runs, and where.

use crate::memory::scope_name;
use crate::primitives::primitive_name;
use std::fmt;
use std::ops::Deref;

/// Why an instruction could not complete.
///
/// Boxed inside [`Trap`] so `Result<T, Trap>` stays register-sized on the hot
/// interpreter path instead of passing a 40-byte error enum on every call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrapKind {
    /// An error the original raises itself. `code` is its native error
    /// number, as the old prototype recovered it.
    Native { code: u16, message: &'static str },
    /// A memory scope whose state the simulation does not hold yet.
    UnsupportedScope { scope: u8 },
    /// A primitive with no implementation yet.
    Unimplemented { opcode: u16 },
    /// A call or entry names a tree ID that resolves to no BHAV.
    MissingTree { id: u16 },
    /// An instruction took the explicit error branch (253).
    ErrorBranch,
    /// A branch to a node past the end of the tree.
    InvalidBranch { target: u8, count: usize },
    /// More than [`crate::MAX_STACK`] frames.
    StackOverflow,
    /// [`crate::Interpreter::run_tree`] ran out of instructions.
    BudgetExhausted { budget: usize },
    /// Something the original does that this interpreter does not model.
    Unsupported(String),
    /// State the interpreter cannot make sense of, such as a frame whose
    /// code owner is not in the lot's type table.
    Invalid(String),
    /// A check tree failed: an entry's check, run while a pie menu is
    /// listed, an advertisement weighed or a queued action checked before
    /// it starts, or the check Find Best Object for Function runs
    /// (`routine` names it then). The fault keeps its
    /// own trap, so a check that failed is told apart from one that met
    /// something not ported ([`Trap::unported`]).
    CheckTree {
        routine: Option<&'static str>,
        tree: u16,
        object: u16,
        fault: Box<Fault>,
    },
    /// Work an instruction started, such as another object's callback or
    /// the Init of an object it made, failed on a check tree's fault,
    /// which `fault` holds whole rather than as unsupported text.
    /// `context` says what the work was, when there is more to say than
    /// where `fault` is.
    Within { context: String, fault: Box<Fault> },
}

/// Boxed error payload for a VM trap.
///
/// Keeps `size_of::<Trap>() == size_of::<usize>()` so hot-path `Result<T, Trap>`
/// returns fit in machine registers and cold allocation stays out of line.
/// Derefs to [`TrapKind`].
#[derive(Clone, PartialEq, Eq)]
pub struct Trap(Box<TrapKind>);

impl Trap {
    #[cold]
    #[inline(never)]
    pub fn from_kind(kind: TrapKind) -> Self {
        Self(Box::new(kind))
    }

    #[inline]
    pub fn kind(&self) -> &TrapKind {
        &self.0
    }

    #[inline]
    pub fn into_kind(self) -> TrapKind {
        *self.0
    }

    #[cold]
    #[inline(never)]
    pub fn native(code: u16, message: &'static str) -> Self {
        Self(Box::new(TrapKind::Native { code, message }))
    }

    #[cold]
    #[inline(never)]
    pub fn unsupported_scope(scope: u8) -> Self {
        Self(Box::new(TrapKind::UnsupportedScope { scope }))
    }

    #[cold]
    #[inline(never)]
    pub fn unimplemented(opcode: u16) -> Self {
        Self(Box::new(TrapKind::Unimplemented { opcode }))
    }

    #[cold]
    #[inline(never)]
    pub fn missing_tree(id: u16) -> Self {
        Self(Box::new(TrapKind::MissingTree { id }))
    }

    #[cold]
    #[inline(never)]
    pub fn error_branch() -> Self {
        Self(Box::new(TrapKind::ErrorBranch))
    }

    #[cold]
    #[inline(never)]
    pub fn invalid_branch(target: u8, count: usize) -> Self {
        Self(Box::new(TrapKind::InvalidBranch { target, count }))
    }

    #[cold]
    #[inline(never)]
    pub fn stack_overflow() -> Self {
        Self(Box::new(TrapKind::StackOverflow))
    }

    #[cold]
    #[inline(never)]
    pub fn budget_exhausted(budget: usize) -> Self {
        Self(Box::new(TrapKind::BudgetExhausted { budget }))
    }

    #[cold]
    #[inline(never)]
    pub fn unsupported(message: String) -> Self {
        Self(Box::new(TrapKind::Unsupported(message)))
    }

    #[cold]
    #[inline(never)]
    pub fn invalid(message: String) -> Self {
        Self(Box::new(TrapKind::Invalid(message)))
    }

    #[cold]
    #[inline(never)]
    pub fn check_tree(routine: Option<&'static str>, tree: u16, object: u16, fault: Fault) -> Self {
        Self(Box::new(TrapKind::CheckTree {
            routine,
            tree,
            object,
            fault: Box::new(fault),
        }))
    }

    #[cold]
    #[inline(never)]
    pub fn within(context: String, fault: Fault) -> Self {
        Self(Box::new(TrapKind::Within {
            context,
            fault: Box::new(fault),
        }))
    }

    /// The native error code, for errors the original raises itself.
    pub fn code(&self) -> Option<u16> {
        self.0.code()
    }

    /// Whether this is something the simulation has not ported (a scope,
    /// a primitive, or anything else it reports as unsupported), rather
    /// than a failure of the script or a wrong caller. A check tree's
    /// fault is what its own trap is, wherever it is held.
    pub fn unported(&self) -> bool {
        self.0.unported()
    }
}

impl TrapKind {
    /// The native error code, for errors the original raises itself.
    pub fn code(&self) -> Option<u16> {
        match self {
            Self::Native { code, .. } => Some(*code),
            _ => None,
        }
    }

    /// Whether this is something the simulation has not ported (a scope,
    /// a primitive, or anything else it reports as unsupported), rather
    /// than a failure of the script or a wrong caller. A check tree's
    /// fault is what its own trap is, wherever it is held.
    pub fn unported(&self) -> bool {
        match self {
            Self::UnsupportedScope { .. } | Self::Unimplemented { .. } | Self::Unsupported(_) => {
                true
            }
            Self::CheckTree { fault, .. } | Self::Within { fault, .. } => fault.trap.unported(),
            _ => false,
        }
    }
}

impl Deref for Trap {
    type Target = TrapKind;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<TrapKind> for Trap {
    #[inline]
    fn as_ref(&self) -> &TrapKind {
        &self.0
    }
}

impl From<TrapKind> for Trap {
    #[cold]
    #[inline(never)]
    fn from(kind: TrapKind) -> Self {
        Self(Box::new(kind))
    }
}

impl PartialEq<TrapKind> for Trap {
    fn eq(&self, other: &TrapKind) -> bool {
        *self.0 == *other
    }
}

impl PartialEq<Trap> for TrapKind {
    fn eq(&self, other: &Trap) -> bool {
        *self == *other.0
    }
}

impl fmt::Debug for Trap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.0, f)
    }
}

impl fmt::Display for Trap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&*self.0, f)
    }
}

impl fmt::Display for TrapKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Native { code, message } => write!(f, "{message} (native error {code:#04x})"),
            Self::UnsupportedScope { scope } => {
                write!(f, "unsupported scope {scope} ({})", scope_name(*scope))
            }
            Self::Unimplemented { opcode } => write!(
                f,
                "unimplemented primitive {opcode} ({})",
                primitive_name(*opcode)
            ),
            Self::MissingTree { id } => write!(f, "tree {id:#06x} is missing"),
            Self::ErrorBranch => write!(f, "explicit error branch (253)"),
            Self::InvalidBranch { target, count } => {
                write!(f, "branch to node {target} in a tree of {count} nodes")
            }
            Self::StackOverflow => write!(f, "call stack limit of {} reached", crate::MAX_STACK),
            Self::BudgetExhausted { budget } => {
                write!(f, "instruction budget of {budget} exhausted")
            }
            Self::Unsupported(message) => write!(f, "unsupported: {message}"),
            Self::Invalid(message) => f.write_str(message),
            Self::CheckTree {
                routine,
                tree,
                object,
                fault,
            } => {
                if let Some(routine) = routine {
                    write!(f, "{routine}: ")?;
                }
                write!(f, "check tree {tree:#06x} of object {object}: {fault}")
            }
            Self::Within { context, fault } if context.is_empty() => write!(f, "{fault}"),
            Self::Within { context, fault } => write!(f, "{context}: {fault}"),
        }
    }
}

/// A frame position: the tree a frame runs and its current node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Location {
    pub tree: u16,
    pub node: u16,
}

/// A [`Trap`] with the object and frame position it happened at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    pub object: u16,
    /// The top frame when the trap happened, or None for an empty stack.
    /// When a tree could not be entered at all, this names that tree with
    /// node 0.
    pub at: Option<Location>,
    pub trap: Trap,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "object {}", self.object)?;
        if let Some(at) = self.at {
            write!(f, ", tree {:#06x} node {}", at.tree, at.node)?;
        }
        write!(f, ": {}", self.trap)
    }
}

impl std::error::Error for Fault {}

impl Fault {
    /// Whether the fault is a check tree's, held as it is
    /// ([`TrapKind::CheckTree`], [`TrapKind::Within`]).
    pub(crate) fn holds_check(&self) -> bool {
        matches!(
            self.trap.kind(),
            TrapKind::CheckTree { .. } | TrapKind::Within { .. }
        )
    }

    /// The trap for work that failed on this fault, which the work reports
    /// as unsupported, "`context`: fault". A check tree's fault is kept
    /// whole instead ([`TrapKind::Within`], with the same text), so that
    /// whether the check met something not ported can still be told
    /// ([`Trap::unported`]).
    pub(crate) fn unsupported_in(self, context: impl Into<String>) -> Trap {
        let context = context.into();
        if self.holds_check() {
            Trap::within(context, self)
        } else {
            Trap::unsupported(format!("{context}: {self}"))
        }
    }

    /// The trap an instruction reports for a fault in work it started,
    /// such as another object's callback: the trap itself when the fault
    /// names only `me` and no frame, and otherwise one that keeps the
    /// object, tree and node the fault happened at. An unsupported trap
    /// stays unsupported, and a check tree's fault is kept whole
    /// ([`TrapKind::Within`]); any other becomes invalid state with the whole
    /// fault as its message.
    pub(crate) fn nested(self, me: u16) -> Trap {
        if self.object == me && self.at.is_none() {
            return self.trap;
        }
        if self.holds_check() {
            return Trap::within(String::new(), self);
        }
        let mut place = format!("object {}", self.object);
        if let Some(at) = self.at {
            place.push_str(&format!(", tree {:#06x} node {}", at.tree, at.node));
        }
        match self.trap.into_kind() {
            TrapKind::Unsupported(message) => Trap::unsupported(format!("{message} (in {place})")),
            trap if trap.unported() => Trap::unsupported(format!("{trap} (in {place})")),
            trap => Trap::invalid(format!("{place}: {trap}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(trap: Trap) -> Fault {
        Fault {
            object: 3,
            at: Some(Location {
                tree: 0x1002,
                node: 4,
            }),
            trap: Trap::check_tree(
                None,
                0x1012,
                7,
                Fault {
                    object: 3,
                    at: Some(Location {
                        tree: 0x1012,
                        node: 1,
                    }),
                    trap,
                },
            ),
        }
    }

    #[test]
    fn trap_and_result_sizes_stay_register_sized() {
        assert_eq!(std::mem::size_of::<Trap>(), std::mem::size_of::<usize>());
        assert_eq!(
            std::mem::size_of::<Result<(), Trap>>(),
            std::mem::size_of::<usize>()
        );
        assert!(
            std::mem::size_of::<Result<crate::interpreter::Flow, Trap>>()
                <= 2 * std::mem::size_of::<usize>()
        );
        assert!(std::mem::size_of::<Fault>() <= 2 * std::mem::size_of::<usize>());
    }

    #[test]
    fn work_that_meets_a_check_trees_fault_keeps_it_whole() {
        // A check that failed stays failed through the work, and one that
        // met something not ported stays unported.
        let failed = check(Trap::error_branch()).unsupported_in("creating an object");
        assert!(matches!(failed.kind(), TrapKind::Within { .. }));
        assert!(!failed.unported());
        let unported = check(Trap::unsupported("x".into())).unsupported_in("creating an object");
        assert!(unported.unported());
        // The text is what the unsupported trap's was.
        let fault = check(Trap::error_branch());
        let text = format!("creating an object: {fault}");
        assert_eq!(fault.unsupported_in("creating an object").to_string(), text);
        // Any other fault is turned into text as before.
        let other = Fault {
            object: 3,
            at: None,
            trap: Trap::error_branch(),
        };
        let text = format!("creating an object: {other}");
        assert_eq!(
            other.unsupported_in("creating an object"),
            Trap::unsupported(text)
        );
        // In another object's work it keeps where it happened, and a
        // second wrapping keeps it too.
        let nested = check(Trap::error_branch()).nested(5);
        assert_eq!(nested.to_string(), check(Trap::error_branch()).to_string());
        assert!(!nested.unported());
        let twice = Fault {
            object: 5,
            at: None,
            trap: nested,
        }
        .unsupported_in("Grab");
        assert!(matches!(twice.kind(), TrapKind::Within { .. }) && !twice.unported());

        // Framed Unimplemented and UnsupportedScope stay unported through `nested`.
        for trap in [Trap::unimplemented(34), Trap::unsupported_scope(38)] {
            let fault = Fault {
                object: 3,
                at: Some(Location {
                    tree: 0x1002,
                    node: 1,
                }),
                trap,
            };
            assert!(fault.nested(5).unported());
        }
    }
}
