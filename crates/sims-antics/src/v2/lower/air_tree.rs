//! One tree of an [`super::AirModule`] as the lowering built it: its `.air` header as typed
//! fields ([`TreeHead`]) and its finished body ([`mir::Finished`]).
//!
//! [`AirTree::decl`] builds the [`TreeDecl`] the tree's text parses to from these, spans
//! included, without the text: the header from its fields and the body from its MIR
//! instructions' typed forms ([`mir::body_ast`]). Where it cannot (a body outside the MIR
//! subset, a label or a field value `.air` would read otherwise), the caller parses the text,
//! so a diagnostic is the text's own.

use std::fmt::Write as _;

use crate::ast::{TreeDecl, TreeHeader};
use crate::error::Span;
use crate::node_order::DeadNode;
use crate::v2::mir;

use super::air_text::escape_str;

/// One field of a tree's `.air` header, as the lowering writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HeaderField {
    /// `args: N`.
    Args(usize),
    /// `locals: N`.
    Locals(u16),
    /// `min_locals: N`.
    MinLocals(usize),
    /// `format: 0x800N`.
    Format(u16),
    /// `revision: N`.
    Revision(u32),
    /// `kind: N`.
    Kind(u8),
    /// `share_tails: true`.
    ShareTails,
    /// `dead_false: error`.
    DeadFalse,
    /// `loop_draws: break`.
    LoopDraws,
    /// `keep_layout: true`.
    KeepLayout,
    /// `packed: true`.
    Packed,
    /// `node_order: [..]`.
    NodeOrder(Vec<u16>),
    /// `dead_nodes: [..]`.
    DeadNodes(Vec<DeadNode>),
    /// `narrow_callees: [..]`.
    NarrowCallees(Vec<u16>),
    /// `no_trailing_return: true`.
    NoTrailingReturn,
}

impl std::fmt::Display for HeaderField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let list = |items: &[u16]| {
            items
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        match self {
            HeaderField::Args(n) => write!(f, "args: {n}"),
            HeaderField::Locals(n) => write!(f, "locals: {n}"),
            HeaderField::MinLocals(n) => write!(f, "min_locals: {n}"),
            HeaderField::Format(n) => write!(f, "format: {n:#06x}"),
            HeaderField::Revision(n) => write!(f, "revision: {n}"),
            HeaderField::Kind(n) => write!(f, "kind: {n}"),
            HeaderField::ShareTails => f.write_str("share_tails: true"),
            HeaderField::DeadFalse => f.write_str("dead_false: error"),
            HeaderField::LoopDraws => f.write_str("loop_draws: break"),
            HeaderField::KeepLayout => f.write_str("keep_layout: true"),
            HeaderField::Packed => f.write_str("packed: true"),
            HeaderField::NodeOrder(order) => write!(f, "node_order: [{}]", list(order)),
            HeaderField::DeadNodes(nodes) => {
                let entries: Vec<String> = nodes.iter().map(DeadNode::entry_text).collect();
                write!(f, "dead_nodes: [{}]", entries.join(" "))
            }
            HeaderField::NarrowCallees(ids) => write!(f, "narrow_callees: [{}]", list(ids)),
            HeaderField::NoTrailingReturn => f.write_str("no_trailing_return: true"),
        }
    }
}

/// A tree's `.air` header line: `tree ID "Label" (fields) {` (or `interaction`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TreeHead {
    pub(crate) interaction: bool,
    pub(crate) id: u16,
    pub(crate) label: String,
    /// The text spells the label escaped ([`escape_str`]); otherwise as it is.
    pub(crate) escape_label: bool,
    pub(crate) fields: Vec<HeaderField>,
}

impl TreeHead {
    /// A `tree` header.
    pub(crate) fn tree(id: u16, label: impl Into<String>, fields: Vec<HeaderField>) -> Self {
        Self {
            interaction: false,
            id,
            label: label.into(),
            escape_label: false,
            fields,
        }
    }

    /// The header line, with its newline.
    pub(crate) fn write_line(&self, out: &mut String) {
        let keyword = if self.interaction {
            "interaction"
        } else {
            "tree"
        };
        let _ = write!(out, "{keyword} {} \"", self.id);
        if self.escape_label {
            out.push_str(&escape_str(&self.label));
        } else {
            out.push_str(&self.label);
        }
        out.push('"');
        if !self.fields.is_empty() {
            out.push_str(" (");
            for (i, field) in self.fields.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                let _ = write!(out, "{field}");
            }
            out.push(')');
        }
        out.push_str(" {\n");
    }

    /// The label and header the line parses to, or `None` where `.air` might read it otherwise
    /// (a label with a character the text escapes or should, a value out of its field's range,
    /// a field `.air` refuses twice).
    fn decl_header(&self) -> Option<TreeHeader> {
        if escape_str(&self.label) != self.label {
            return None;
        }
        let mut header = TreeHeader::default();
        let (mut dead_false, mut loop_draws, mut dead_nodes) = (false, false, false);
        for field in &self.fields {
            match field {
                HeaderField::Args(n) => header.args = Some(u8::try_from(*n).ok()?),
                HeaderField::Locals(n) => header.locals = Some(*n),
                HeaderField::MinLocals(n) => header.min_locals = u16::try_from(*n).ok()?,
                HeaderField::Format(n) => header.format = *n,
                HeaderField::Revision(n) => header.revision = *n,
                HeaderField::Kind(n) => header.kind = *n,
                HeaderField::ShareTails => header.share_tails = true,
                HeaderField::DeadFalse => {
                    if std::mem::replace(&mut dead_false, true) {
                        return None;
                    }
                    header.dead_false_error = true;
                }
                HeaderField::LoopDraws => {
                    if std::mem::replace(&mut loop_draws, true) {
                        return None;
                    }
                    header.loop_draws_break = true;
                }
                HeaderField::KeepLayout => header.keep_layout = true,
                HeaderField::Packed => header.packed = true,
                HeaderField::NodeOrder(order) => header.node_order = Some(order.clone()),
                HeaderField::DeadNodes(nodes) => {
                    if std::mem::replace(&mut dead_nodes, true) {
                        return None;
                    }
                    header.dead_nodes.clone_from(nodes);
                }
                HeaderField::NarrowCallees(ids) => header.narrow_callees.clone_from(ids),
                HeaderField::NoTrailingReturn => header.no_trailing_return = true,
            }
        }
        Some(header)
    }
}

/// One tree the lowering built: its header and its finished body. Its text is the header
/// line, the body, `}` and a blank line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AirTree {
    pub(crate) head: TreeHead,
    pub(crate) body: mir::Finished,
}

impl AirTree {
    /// Appends the tree's `.air` text to `out`.
    pub(crate) fn write_text(&self, out: &mut String) {
        self.head.write_line(out);
        self.body.write_text(out);
        out.push_str("}\n\n");
    }

    /// The tree's `.air` text.
    pub(crate) fn text(&self) -> String {
        let mut out = String::new();
        self.write_text(&mut out);
        out
    }

    /// The tree its text parses to when its header line is line `line`, with the lines the
    /// text takes; `None` where only the text's parse gives it.
    pub(crate) fn decl(&self, line: usize) -> Option<(TreeDecl, usize)> {
        let header = self.head.decl_header()?;
        let (body, body_lines) = self.body.ast(line + 1)?;
        let decl = TreeDecl {
            span: Span::new(line, 1),
            is_interaction: self.head.interaction,
            id: self.head.id,
            label: self.head.label.clone(),
            header,
            body,
        };
        Some((decl, body_lines + 3))
    }
}
