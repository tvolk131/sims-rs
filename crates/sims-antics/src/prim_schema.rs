//! The SimAntics primitive schema: one row per opcode `sims-vm` implements, naming the
//! primitive and stating what the compiler, the checkers and the lift need to know about it
//! without decoding it. This covers when it can branch false, whether it moves the frame's
//! stack object, whether it touches the lot, and whether its handler reads any operand byte.
//!
//! Every crate reads opcode facts from here ([`op`], [`prim`], [`by_keyword`]). Facts that
//! depend on operand bytes are marked [`Branch::Operands`] or [`Cursor::Operands`]. One custom
//! decoder per such column, [`Prim::always_true`] or [`Prim::writes_stack_obj`], states them.
//! The deeper per-primitive models stay with their users, such as the canonical operand masks,
//! trap predicates and frame uses.

use crate::ast::{CompareOp, Condition, OperandRef, PrimitiveCall, Stmt};

/// When a primitive that does not trap takes its false branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Branch {
    /// Either branch, depending on the world.
    Both,
    /// Never: the false branch is unreachable.
    True,
    /// Never, but the primitive draws a random number. Checkers model the draw on their own.
    Draws,
    /// Depends on the operands: see [`Prim::always_true`].
    Operands,
}

/// Whether a primitive writes the running frame's stack object (`stack_obj`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cursor {
    /// Never. Gosub Found Action reads it: the tree it runs is entered with that object as
    /// its own stack object, and the caller's frame keeps its cursor (`sims-vm`
    /// `primitives/found_action.rs`).
    Keeps,
    /// Always: it selects what it finds or makes (or may, through an autonomy choice).
    Sets,
    /// When the operand it stores into is the stack object: see [`Prim::writes_stack_obj`].
    Operands,
}

/// Whether a primitive acts on the object the running frame's stack object (`stack_obj`)
/// holds: the object `.on(o)` names in `.antics` (`sims_antics::v2::cursor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// It does, in every form.
    Cursor,
    /// Some operand forms do: see [`Prim::targets_cursor`].
    Operands,
    /// Not stated here: it acts on no object through the cursor, or reads the cursor in a way
    /// this column does not model yet (it may still read `stack_obj`).
    Unstated,
}

/// What a primitive does to the lot's object list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lot {
    /// Nothing.
    None,
    /// Searches it.
    Reads,
    /// Adds or removes objects or people.
    Writes,
}

/// One primitive's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prim {
    /// The opcode.
    pub opcode: u16,
    /// The `.air` keywords that spell it. The first one is the canonical name.
    pub keywords: &'static [&'static str],
    /// When it branches false.
    pub branch: Branch,
    /// Whether it writes `stack_obj`.
    pub cursor: Cursor,
    /// Whether it acts on the cursor's object.
    pub target: Target,
    /// What it does to the lot.
    pub lot: Lot,
    /// Whether its handler reads no operand byte, so any operand bytes run the same.
    pub operand_free: bool,
}

macro_rules! prims {
    ($($opcode:literal $name:ident [$kw0:literal $(, $kw:literal)*] $branch:ident $cursor:ident $target:ident $lot:ident $free:literal;)*) => {
        /// The opcode of each primitive, named as `sims-vm` names it.
        pub mod op {
            $(#[doc = concat!("`", $kw0, "`")] pub const $name: u16 = $opcode;)*
        }
        /// Every primitive, in opcode order.
        pub static PRIMS: &[Prim] = &[$(Prim {
            opcode: $opcode,
            keywords: &[$kw0 $(, $kw)*],
            branch: Branch::$branch,
            cursor: Cursor::$cursor,
            target: Target::$target,
            lot: Lot::$lot,
            operand_free: $free,
        }),*];
    };
}

// The "Branch" sources are in `sims-vm/src/primitives/`. Sleep yields until done and then
// branches true. Change Suit is `change_suit.rs:66`. Refresh is `refresh.rs:36,42,53,56`. Get
// Distance To is `distance.rs:69`. Get Direction To is `direction.rs:88`. Breakpoint and Show
// String are `debug.rs:37,41`. Play Sound and Stop All Sounds are `sound.rs:61,71`. Set Motive
// Change is `motive_change.rs:54,70`. Find Worst Motives is `worst_motives.rs:97`. UI Effect is
// `ui_effect.rs:358`. Special Effect is `special_effect.rs:110,113`. Set Headline is
// `headline.rs:123..176`. Notify Idle is `notify.rs:36,64`. Action String is
// `action_string.rs:102,105,120`. Random Number returns `Ok(true)` on every path that does not
// trap (`random.rs`).
// The "Target" sources: Push Interaction queues on the person in the stack object
// (`push.rs:83,99`); Look Towards mode 0 follows it and modes 2 and 3 turn by it
// (`look_towards.rs:67..121`; any other mode traps); Relationship and Old Relationship read it
// in every direction (`relationship.rs:113..129`), as an object unless flag 2 (the
// neighborhood's records, flags byte 2 / byte 4) makes it a neighbor ID; Go To Relative and Go To Routing Slot go to it
// (`go_to_slot.rs:340,455`); Notify Idle wakes it (`notify.rs:38`). Find Location For places
// it, or takes it off the lot, in every mode (`find_location.rs`, native error 0x15 without
// one); Run Tree By Name, once its name resolves (no name is false before it looks), runs a
// tree of its type, found among its file's trees, in every mode (`named_tree.rs`, native error
// 0x15 without one); Special Effect shows its effect over it (`special_effect.rs`, native error
// 0x17 without one).
prims! {
    0 SLEEP ["sleep"] True Keeps Unstated None false;
    1 GENERIC_SIMS_CALL ["generic_call"] Both Keeps Unstated None false;
    2 EXPRESSION ["expr"] Operands Operands Unstated None false;
    3 FIND_BEST_INTERACTION ["find_best_interaction"] Both Sets Unstated None true;
    4 GRAB ["grab"] Both Keeps Unstated None true;
    5 DROP ["drop"] Both Keeps Unstated None true;
    6 CHANGE_SUIT ["change_suit"] True Keeps Unstated None false;
    7 REFRESH ["refresh"] True Keeps Unstated None false;
    8 RANDOM_NUMBER ["random"] Draws Operands Unstated None false;
    9 BURN ["burn"] Both Keeps Unstated None false;
    10 TUTORIAL ["tutorial"] Both Keeps Unstated None false;
    11 GET_DISTANCE_TO ["get_distance_to"] True Keeps Unstated None false;
    12 GET_DIRECTION_TO ["get_direction_to"] True Operands Unstated None false;
    13 PUSH_INTERACTION ["push_interaction"] Both Keeps Cursor None false;
    14 FIND_BEST_OBJECT ["find_best_object"] Both Sets Unstated Reads false;
    15 BREAKPOINT ["breakpoint"] True Keeps Unstated None false;
    16 FIND_LOCATION ["find_location"] Operands Keeps Cursor None false;
    17 IDLE_FOR_INPUT ["idle_for_input"] Both Keeps Unstated None false;
    18 REMOVE_OBJECT ["remove_object"] Both Keeps Unstated Writes false;
    19 MAKE_NEW_CHARACTER ["make_new_character"] Both Sets Unstated Writes false;
    20 RUN_FUNCTIONAL_TREE ["run_functional_tree"] Both Keeps Unstated None false;
    21 SHOW_STRING ["show_string"] True Keeps Unstated None false;
    22 LOOK_TOWARDS ["look_towards"] Operands Keeps Operands None false;
    23 PLAY_SOUND ["play_sound"] True Keeps Unstated None false;
    24 OLD_RELATIONSHIP ["old_relationship"] Operands Keeps Operands None false;
    25 ALTER_BUDGET ["alter_budget"] Both Keeps Unstated None false;
    26 RELATIONSHIP ["relationship"] Operands Operands Operands None false;
    27 GO_TO_RELATIVE ["go_to_relative"] Both Keeps Cursor None false;
    28 RUN_TREE_BY_NAME ["run_tree_by_name"] Both Keeps Cursor None false;
    29 SET_MOTIVE_CHANGE ["set_motive_change", "clear_motive_changes"] True Keeps Unstated None false;
    30 GOSUB_FOUND_ACTION ["gosub_found_action"] Both Keeps Unstated None true;
    31 SET_TO_NEXT ["set_to_next"] Both Operands Unstated Reads false;
    32 TEST_OBJECT_TYPE ["test_object_type"] Both Keeps Unstated None false;
    33 FIND_WORST_MOTIVES ["find_worst_motives"] True Keeps Unstated None false;
    34 UI_EFFECT ["ui_effect"] True Keeps Unstated None false;
    35 SPECIAL_EFFECT ["special_effect"] True Keeps Cursor None false;
    36 DIALOG ["dialog"] Both Keeps Unstated None false;
    37 TEST_SIM_INTERACTING_WITH ["test_sim_interacting_with"] Both Keeps Unstated None false;
    41 SET_HEADLINE ["set_headline"] True Keeps Unstated None false;
    42 CREATE_OBJECT ["create_object"] Both Sets Unstated Writes false;
    43 DROP_ONTO ["drop_onto"] Both Keeps Unstated None false;
    44 ANIMATE ["animate"] Both Keeps Unstated None false;
    45 GO_TO_ROUTING_SLOT ["route", "route_to"] Both Keeps Cursor None false;
    46 SNAP ["snap"] Both Keeps Unstated None false;
    47 REACH ["reach"] Both Keeps Unstated None false;
    48 STOP_ALL_SOUNDS ["stop_all_sounds"] True Keeps Unstated None false;
    49 NOTIFY_IDLE ["notify_idle"] True Keeps Cursor None true;
    50 ACTION_STRING ["action_string"] True Keeps Unstated None false;
    51 MANAGE_INVENTORY ["manage_inventory"] Both Keeps Unstated None false;
}

/// The operand scope of the frame's stack object.
const STACK_OBJ_SCOPE: u8 = 10;

/// The row of primitive `opcode`, or `None` for a tree call or an opcode `sims-vm` does not
/// implement.
pub fn prim(opcode: u16) -> Option<&'static Prim> {
    PRIMS
        .binary_search_by_key(&opcode, |p| p.opcode)
        .ok()
        .map(|i| &PRIMS[i])
}

/// The row of the primitive an `.air` keyword names.
pub fn by_keyword(word: &str) -> Option<&'static Prim> {
    PRIMS.iter().find(|p| p.keywords.contains(&word))
}

/// Whether `sims-vm` implements primitive `opcode`.
pub fn is_known_primitive(opcode: u16) -> bool {
    prim(opcode).is_some()
}

/// Whether an Expression (opcode 2) with operator `code` stores into its left operand. It does
/// for every assignment, and for `inc_lt` (11) and `dec_gt` (17), which store the stepped
/// value. Codes the VM does not define count as stores.
pub fn expression_writes_lhs(code: u8) -> bool {
    !matches!(code, 0..=2 | 8 | 14..=16)
}

impl Prim {
    /// Whether the instruction never takes its false branch when it does not trap. This is
    /// false for Random Number ([`Branch::Draws`]): see [`Prim::never_false`].
    pub fn always_true(&self, ops: &[u8; 8]) -> bool {
        match self.branch {
            Branch::True => true,
            Branch::Both | Branch::Draws => false,
            Branch::Operands => match self.opcode {
                // Every assignment (not a comparison, flag test or step).
                op::EXPRESSION => matches!(ops[5], 3..=7 | 9 | 10 | 12 | 13 | 18..=20),
                // Mode 1, take off lot (`find_location.rs:122`).
                op::FIND_LOCATION => ops[0] == 1,
                // Mode 0 (`look_towards.rs:84`).
                op::LOOK_TOWARDS => ops[0] == 0 && ops[1] == 0,
                // Without fail-if-missing (`relationship.rs:62,161`).
                op::OLD_RELATIONSHIP => ops[4] & 1 == 0,
                op::RELATIONSHIP => ops[2] & 1 == 0,
                _ => unreachable!("opcode {} has no operand branch rule", self.opcode),
            },
        }
    }

    /// Whether the instruction never takes its false branch when it does not trap:
    /// [`Prim::always_true`], or Random Number, which draws and branches true.
    pub fn never_false(&self, ops: &[u8; 8]) -> bool {
        self.branch == Branch::Draws || self.always_true(ops)
    }

    /// Whether the instruction acts on the object the running frame's `stack_obj` holds,
    /// decoded the way `sims-vm` runs it.
    pub fn targets_cursor(&self, ops: &[u8; 8]) -> bool {
        match self.target {
            Target::Cursor => true,
            Target::Unstated => false,
            Target::Operands => match self.opcode {
                // Modes 0, 2 and 3 (word 0); mode 1 turns towards the camera, and any other
                // mode traps.
                op::LOOK_TOWARDS => matches!(u16::from_le_bytes([ops[0], ops[1]]), 0 | 2 | 3),
                // Without flag 2, which reads the cursor as a neighbor ID.
                op::RELATIONSHIP => ops[2] & 2 == 0,
                op::OLD_RELATIONSHIP => ops[4] & 2 == 0,
                _ => unreachable!("opcode {} has no operand target rule", self.opcode),
            },
        }
    }

    /// Whether the instruction may write the running frame's `stack_obj`, decoded the way
    /// `sims-vm` runs it.
    pub fn writes_stack_obj(&self, ops: &[u8; 8]) -> bool {
        match self.cursor {
            Cursor::Keeps => false,
            Cursor::Sets => true,
            Cursor::Operands => match self.opcode {
                // The left operand: operator byte 5, scope byte 6.
                op::EXPRESSION => ops[6] == STACK_OBJ_SCOPE && expression_writes_lhs(ops[5]),
                // The destination: scope word 2.
                op::RANDOM_NUMBER | op::GET_DIRECTION_TO => {
                    ops[2] == STACK_OBJ_SCOPE && ops[3] == 0
                }
                // The value operand, scope byte 4 (it is stored when reading).
                op::RELATIONSHIP => ops[4] == STACK_OBJ_SCOPE,
                // The stack object unless flag 0x80 names a destination (scope byte 5).
                op::SET_TO_NEXT => ops[4] & 0x80 == 0 || ops[5] == STACK_OBJ_SCOPE,
                _ => unreachable!("opcode {} has no operand cursor rule", self.opcode),
            },
        }
    }
}

/// Whether the instruction `opcode (ops)` never takes its false branch when it does not trap
/// ([`Prim::always_true`]). Tree calls and unknown opcodes may.
pub fn always_true(opcode: u16, ops: &[u8; 8]) -> bool {
    prim(opcode).is_some_and(|p| p.always_true(ops))
}

/// Whether `opcode (ops)` never takes its false branch when it does not trap
/// ([`Prim::never_false`]).
pub fn never_branches_false(opcode: u16, ops: &[u8; 8]) -> bool {
    prim(opcode).is_some_and(|p| p.never_false(ops))
}

/// Whether the instruction `opcode (ops)` may write the running frame's `stack_obj`
/// ([`Prim::writes_stack_obj`]). Tree calls never do: `stack_obj` is per frame and never copied
/// back. Unknown opcodes below 0x100 may, except 38 to 40, which `sims-vm` rejects without
/// running anything.
pub fn may_write_stack_obj(opcode: u16, ops: &[u8; 8]) -> bool {
    match prim(opcode) {
        Some(p) => p.writes_stack_obj(ops),
        None => (0x34..0x100).contains(&opcode),
    }
}

fn is_stack_obj(op: &OperandRef) -> bool {
    matches!(op, OperandRef::Direct(o) if o.scope == STACK_OBJ_SCOPE && o.index == 0)
}

/// [`may_write_stack_obj`] for a parsed `.air` primitive (padded or not).
pub fn call_writes_stack_obj(call: &PrimitiveCall) -> bool {
    use PrimitiveCall as P;
    match call {
        P::Padded { call, .. } => call_writes_stack_obj(call),
        P::FindBestInteraction
        | P::FindBestObject { .. }
        | P::CreateObject { .. }
        | P::MakeNewCharacter { .. } => true,
        P::ExprRaw { lhs, operator, .. } => is_stack_obj(lhs) && expression_writes_lhs(*operator),
        P::Random { dst, .. } | P::GetDirectionTo { dst, .. } => is_stack_obj(dst),
        P::Relationship { value, .. } => is_stack_obj(value),
        // The encoder sets flag 0x80 from `dest` alone, whatever `mode` says.
        P::SetToNext { dest, .. } => dest.as_ref().is_none_or(is_stack_obj),
        _ => false,
    }
}

/// Whether parsed `.air` statements may write the running frame's `stack_obj`: an assignment
/// to it, a primitive or raw op that may ([`call_writes_stack_obj`], [`may_write_stack_obj`]), or
/// an `inc_lt` / `dec_gt` test, which stores the stepped value back into its left operand.
pub fn stmts_write_stack_obj(stmts: &[Stmt]) -> bool {
    fn cond_writes(cond: &Condition) -> bool {
        match cond {
            Condition::Compare { lhs, op, .. } => {
                matches!(op, CompareOp::IncLt | CompareOp::DecGt) && is_stack_obj(lhs)
            }
            Condition::Call { .. } => false,
            Condition::Primitive { prim, .. } => call_writes_stack_obj(prim),
            Condition::RawOp {
                opcode, operands, ..
            } => may_write_stack_obj(*opcode, operands),
            Condition::Not(inner) => cond_writes(inner),
        }
    }
    stmts.iter().any(|s| match s {
        Stmt::Assign { lhs, .. } => is_stack_obj(lhs),
        Stmt::RawOp {
            opcode, operands, ..
        }
        | Stmt::InlineRawOp {
            opcode, operands, ..
        } => may_write_stack_obj(*opcode, operands),
        Stmt::Primitive { prim, .. } => call_writes_stack_obj(prim),
        Stmt::If {
            cond,
            then_body,
            else_body,
            ..
        } => {
            cond_writes(cond)
                || stmts_write_stack_obj(then_body)
                || stmts_write_stack_obj(else_body)
        }
        Stmt::While { cond, body, .. } => cond_writes(cond) || stmts_write_stack_obj(body),
        Stmt::Loop { body, .. } | Stmt::Block { body, .. } => stmts_write_stack_obj(body),
        Stmt::Label { .. }
        | Stmt::Let { .. }
        | Stmt::Call { .. }
        | Stmt::Idle { .. }
        | Stmt::Break { .. }
        | Stmt::Continue { .. }
        | Stmt::Return { .. } => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::AssignOp;

    #[test]
    fn rows_are_in_opcode_order_with_unique_keywords() {
        assert!(PRIMS.windows(2).all(|w| w[0].opcode < w[1].opcode));
        let mut words: Vec<_> = PRIMS.iter().flat_map(|p| p.keywords).collect();
        let n = words.len();
        words.sort();
        words.dedup();
        assert_eq!(words.len(), n);
        let known: Vec<u16> = (0..0x100).filter(|&o| is_known_primitive(o)).collect();
        let expected: Vec<u16> = (0..=37).chain(41..=51).collect();
        assert_eq!(known, expected);
    }

    #[test]
    fn expression_stores_exactly_for_assignments_and_steps() {
        use AssignOp as A;
        use CompareOp as C;
        let assigns = [
            A::Set,
            A::Add,
            A::Sub,
            A::Mul,
            A::Div,
            A::Mod,
            A::BitAnd,
            A::BitOr,
            A::BitXor,
            A::FlagSet,
            A::FlagClear,
            A::Sqrt,
        ];
        for a in assigns {
            assert!(expression_writes_lhs(a.code()), "{a:?}");
            let mut ops = [0; 8];
            ops[5] = a.code();
            assert!(always_true(op::EXPRESSION, &ops), "{a:?}");
        }
        for c in [C::Gt, C::Lt, C::Eq, C::FlagTest, C::Ge, C::Le, C::Ne] {
            assert!(!expression_writes_lhs(c.code()), "{c:?}");
        }
        for c in [C::IncLt, C::DecGt] {
            assert!(expression_writes_lhs(c.code()), "{c:?}");
            let mut ops = [0; 8];
            ops[5] = c.code();
            assert!(!always_true(op::EXPRESSION, &ops), "{c:?}");
        }
        // `stack_obj == 3` reads the cursor; `stack_obj := 3` moves it.
        let mut ops = [0, 0, 3, 0, 0, CompareOp::Eq.code(), STACK_OBJ_SCOPE, 7];
        assert!(!may_write_stack_obj(op::EXPRESSION, &ops));
        ops[5] = AssignOp::Set.code();
        assert!(may_write_stack_obj(op::EXPRESSION, &ops));
    }

    /// Operand stores only through scope 10, and the primitives that set the stack object
    /// outright.
    #[test]
    fn raw_ops_that_write_the_stack_object() {
        let none = [0u8; 8];
        for opcode in [1, 6, 9, 11, 16, 23, 30, 38, 40, 43, 45, 0x100] {
            assert!(!may_write_stack_obj(opcode, &none), "{opcode}");
        }
        for opcode in [3, 14, 19, 42, 0x34, 0xFF] {
            assert!(may_write_stack_obj(opcode, &none), "{opcode}");
        }
        let cases: [(u16, [u8; 8], bool); 9] = [
            (op::EXPRESSION, [0, 0, 0, 0, 0, 5, 10, 7], true),
            (op::EXPRESSION, [0, 0, 0, 0, 0, 5, 8, 10], false),
            (op::RANDOM_NUMBER, [0, 0, 10, 0, 0, 0, 0, 0], true),
            (op::GET_DIRECTION_TO, [10, 0, 8, 0, 0, 0, 0, 0], false),
            (op::RELATIONSHIP, [0, 0, 0, 0, 10, 0, 0, 0], true),
            (op::RELATIONSHIP, [0, 0, 0, 0, 25, 0, 0, 0], false),
            (op::SET_TO_NEXT, none, true),
            (op::SET_TO_NEXT, [0, 0, 0, 0, 0x80, 25, 0, 1], false),
            (op::SET_TO_NEXT, [0, 0, 0, 0, 0x80, 10, 0, 0], true),
        ];
        for (opcode, ops, writes) in cases {
            assert_eq!(
                may_write_stack_obj(opcode, &ops),
                writes,
                "{opcode} {ops:?}"
            );
        }
    }

    /// A padded call moves the cursor as its plain spelling does (a raw block's padded
    /// `find_best_interaction()` forces the `__self_obj` save).
    #[test]
    fn padded_calls_write_what_their_call_writes() {
        let air =
            "tree 4096 \"t\" {\n    find_best_interaction() pad 0xff;\n    grab() pad 0xff;\n}\n";
        let module = crate::parser::parse_module(air).expect("parses");
        let Some(crate::ast::Item::Tree(tree)) = module.items.first() else {
            panic!("one tree");
        };
        let [
            Stmt::Primitive { prim: find, .. },
            Stmt::Primitive { prim: grab, .. },
        ] = &tree.body[..]
        else {
            panic!("{:?}", tree.body);
        };
        assert!(matches!(find, PrimitiveCall::Padded { .. }), "{find:?}");
        assert!(call_writes_stack_obj(find));
        assert!(!call_writes_stack_obj(grab));
        assert!(stmts_write_stack_obj(&tree.body));
    }

    /// Set To Next writes `stack_obj` unless `dest` names another place (the encoder derives
    /// flag 0x80 from `dest`); Gosub Found Action leaves the caller's cursor as it is.
    #[test]
    fn step_destinations_and_found_actions() {
        let calls = |body: &str| {
            let air = format!("tree 4096 \"t\" {{\n{body}\n}}\n");
            let module = crate::parser::parse_module(&air).expect("parses");
            let Some(crate::ast::Item::Tree(tree)) = module.items.into_iter().next() else {
                panic!("one tree");
            };
            tree.body
        };
        for (body, writes) in [
            ("    set_to_next(person);", true),
            ("    set_to_next(person, dest: stack_obj);", true),
            ("    set_to_next(person, dest: temp[0]);", false),
            ("    gosub_found_action();", false),
            ("    gosub_found_action() pad 0xff;", false),
        ] {
            assert_eq!(stmts_write_stack_obj(&calls(body)), writes, "{body}");
        }
    }

    #[test]
    fn random_draws_and_never_branches_false() {
        let ops = [0; 8];
        assert!(!always_true(op::RANDOM_NUMBER, &ops));
        assert!(never_branches_false(op::RANDOM_NUMBER, &ops));
        assert!(!never_branches_false(op::FIND_BEST_OBJECT, &ops));
        assert!(!never_branches_false(0x1000, &ops));
    }
}
