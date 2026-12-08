//! `.antics` v2 AST analyses the compiler shares with the linter (`sims-antics-lint`) and
//! the decompiler (`sims-antics-lift`): expression and statement walks ([`ast_walk`]),
//! definite initialization ([`definite_init`]), local mutability ([`mutability`]) and the
//! standard library's engine words ([`engine`]).

use crate::error::{Error, Result, Span};
use crate::v2::ast::{
    CallArg, FnDecl, GuardInit, MatchPattern, V2AssignOp, V2BinOp, V2Expr, V2Item, V2Stmt, V2Type,
    V2UnaryOp,
};
use crate::v2::lower::pure_const_bool_lit;
use std::collections::{BTreeMap, BTreeSet};

use air_text::*;
use ast_walk::*;
use flow::*;

pub mod air_text;
pub mod ast_walk;
pub mod definite_init;
pub mod engine;
pub mod flow;
pub mod mutability;

pub(crate) use air_text::analyze_raw_air_jumps;
pub use ast_walk::{
    flipped as flipped_comparison, print_expr as print_lint_expr, stmt_exprs, walk_expr, walk_stmts,
};
pub(crate) use definite_init::is_std_rel_try;
pub use definite_init::{check_stmts_definite_init, first_unassigned_read};
pub use engine::std_engine_value;
pub use mutability::{
    IN_PLACE_METHODS, MutViolation, MutWrite, Mutability, body_mutability_violations,
    check_body_mutability, file_mutability_violations, let_mutability, rule_binding,
    writes_in_place,
};
