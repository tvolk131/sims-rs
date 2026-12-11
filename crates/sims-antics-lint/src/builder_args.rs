//! `untyped_engine_constant` on a Noun Builder's arguments: a raw number where the builder
//! takes a `std::engine` enum value (`Anim::new(4).table(3)` is `.table(AnimTable::Misc)`) or
//! a `std::flags` mask (`.flags(9)` is `.flags(AnimFlags::Base | AnimFlags::Interruptible)`).
//!
//! A mask keeps the bits its type does not name as a `T::from_raw(0x..)` residue, and a value
//! no variant names stays a number. Every rewrite is proposed and stands only when the file
//! builds to the same bytes. A `Dialog`'s `.flags(N)` is its packed fields, written with the
//! builder's field methods (`.flags(6)` is `.icon_mode(3)`).

use super::*;
use sims_antics::v2::lexer::TokenKind as K;

/// What a builder argument takes.
#[derive(Clone, Copy)]
enum ArgType {
    /// A `std::engine` enum value.
    Enum(&'static str),
    /// A `std::flags` mask.
    Mask(&'static str),
}

/// The typed argument of builder `head`'s modifier `method` (`Anim` `.table`).
fn modifier_type(head: &str, method: &str) -> Option<ArgType> {
    use ArgType::{Enum, Mask};
    Some(match (head, method) {
        ("Anim", "table") => Enum("AnimTable"),
        ("Anim", "flags") => Mask("AnimFlags"),
        ("FindLocation", "flags") => Mask("FindLocationFlags"),
        ("Snap", "flags") => Mask("SnapFlags"),
        ("Route", "flags") => Mask("RouteFlags"),
        ("GoToRelative", "facing") => Enum("RelFacing"),
        ("GoToRelative", "options" | "flags") => Mask("GoToRelFlags"),
        ("RunTreeByName", "mode") => Enum("NamedTreeMode"),
        ("Rel", "column") => Enum("RelColumn"),
        ("CreateObject", "flags") => Mask("CreateFlags"),
        ("SpecialEffect", "flags") => Mask("SpecialEffectFlags"),
        ("PushInteraction", "priority") => Enum("PushPriority"),
        ("PushInteraction", "flags") => Mask("PushFlags"),
        _ => return None,
    })
}

/// The typed argument `index` of builder constructor `head::ctor(..)`.
fn ctor_type(head: &str, ctor: &str, index: usize) -> Option<&'static str> {
    Some(match (head, ctor, index) {
        ("GoToRelative", "at", 0) => "RelLocation",
        ("FindLocation", "new", 0) => "FindLocationMode",
        ("Inventory", "new", 0) => "InventoryOp",
        _ => return None,
    })
}

/// The builder a method chain starts from: `Head::ctor(..)`'s `Head`.
fn chain_head(mut x: &V2Expr) -> Option<&str> {
    loop {
        match x {
            V2Expr::MethodCall { receiver, .. } => x = receiver,
            V2Expr::Call { callee, .. } => {
                return match callee.as_ref() {
                    V2Expr::Path(_, segs) if segs.len() == 2 => Some(segs[0].as_str()),
                    _ => None,
                };
            }
            _ => return None,
        }
    }
}

/// `T::A | T::B` for the bits of `mask` the `std::flags` type `ty` names, with the rest as a
/// `T::from_raw(0x..)` residue; `None` when it names none of them, or when bit 16 is set:
/// no `std::flags` type names it, and a residue of 0x8000 is not an `i16` literal (nor does a
/// typed mask that negative pass an unsigned operand's range check).
fn mask_spelling(spelled: &str, ty: &str, mask: i64) -> Option<String> {
    if !(1..=0x7FFF).contains(&mask) {
        return None;
    }
    let mut parts = Vec::new();
    let mut rest = mask;
    for bit in 1..=16 {
        let m = 1i64 << (bit - 1);
        if mask & m == 0 {
            continue;
        }
        if let Some(name) = proposed_engine_name("flags", ty, bit) {
            parts.push(format!("{spelled}::{name}"));
            rest &= !m;
        }
    }
    if parts.is_empty() {
        return None;
    }
    if rest != 0 {
        parts.push(format!("{spelled}::from_raw({rest:#04x})"));
    }
    Some(parts.join(" | "))
}

impl FileLinter<'_> {
    /// The integer literal `lit` as written (`3`, `0x09`, `-1`): its byte range and value.
    fn int_literal(&self, lit: &V2Expr) -> Option<(usize, usize, i64)> {
        let (at, v) = match lit {
            V2Expr::Int(at, v) => (*at, *v),
            V2Expr::Unary {
                span,
                op: V2UnaryOp::Neg,
                inner,
            } => match inner.as_ref() {
                V2Expr::Int(_, v) => (*span, -*v),
                _ => return None,
            },
            _ => return None,
        };
        let start = self.offset(at)?;
        let text = self.source.get(start..)?;
        let digits = text.strip_prefix('-').unwrap_or(text);
        if !digits.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let sign = text.len() - digits.len();
        let len = sign
            + digits
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(digits.len());
        Some((start, start + len, v))
    }

    /// Proposes `typed` for the literal `lit` at `start..end`.
    #[allow(clippy::too_many_arguments)]
    fn propose_typed_arg(
        &mut self,
        lit: &V2Expr,
        start: usize,
        end: usize,
        what: String,
        typed: String,
        import: Option<String>,
    ) {
        let raw = self.source[start..end].to_owned();
        let help = match &import {
            Some(line) => format!("write `{typed}` and add `{line}`; it builds the same nodes"),
            None => format!("write `{typed}`; it builds the same nodes"),
        };
        self.propose(
            UNTYPED_ENGINE_CONSTANT,
            lit.span(),
            format!("`{raw}` is {what}, `{typed}`"),
            help,
            typed.clone(),
            vec![TextEdit {
                start,
                end,
                replacement: typed,
            }],
            import,
        );
    }

    /// `untyped_engine_constant` on the literal `lit` where builder argument type `ty` goes.
    fn builder_arg(&mut self, lit: &V2Expr, ty: ArgType) {
        let Some((start, end, v)) = self.int_literal(lit) else {
            return;
        };
        match ty {
            ArgType::Enum(ty) => {
                let Some(variant) = proposed_engine_name("engine", ty, v) else {
                    return;
                };
                let Some((spelled, import)) = self.engine_type_scope("engine", ty) else {
                    return;
                };
                let typed = format!("{spelled}::{variant}");
                self.propose_typed_arg(lit, start, end, format!("`{ty}` value {v}"), typed, import);
            }
            ArgType::Mask(ty) => {
                let Some((spelled, import)) = self.engine_type_scope("flags", ty) else {
                    return;
                };
                let Some(typed) = mask_spelling(&spelled, ty, v) else {
                    return;
                };
                self.propose_typed_arg(lit, start, end, format!("`{ty}` mask {v}"), typed, import);
            }
        }
    }

    /// `untyped_engine_constant` on `Headline::new(..).options(N)`: the bits above the low
    /// byte as `HeadlineFlags`, and the low byte (the backdrop) as `.backdrop(b)`.
    fn headline_options(&mut self, lit: &V2Expr) {
        let Some((start, end, v)) = self.int_literal(lit) else {
            return;
        };
        if !(1..=0xFFFF).contains(&v) {
            return;
        }
        let (high, backdrop) = (v & !0xFF, v & 0xFF);
        // The method name and its parentheses, as written: `options(N)`.
        let Some(head) = self.source[..start].strip_suffix("options(") else {
            return;
        };
        if self.source.get(end..end + 1) != Some(")") {
            return;
        }
        let Some((spelled, import)) = self.engine_type_scope("flags", "HeadlineFlags") else {
            return;
        };
        let flags = if high == 0 {
            None
        } else {
            let Some(typed) = mask_spelling(&spelled, "HeadlineFlags", high) else {
                return;
            };
            Some(typed)
        };
        let (edit_start, edit_end, typed) = match (flags, backdrop) {
            (Some(flags), 0) => (start, end, flags),
            (Some(flags), b) => (
                head.len(),
                end + 1,
                format!("options({flags}).backdrop({b})"),
            ),
            (None, b) => (head.len(), end + 1, format!("backdrop({b})")),
        };
        let raw = self.source[edit_start..edit_end].to_owned();
        let import = import.filter(|_| high != 0);
        let help = match &import {
            Some(line) => format!("write `{typed}` and add `{line}`; it builds the same nodes"),
            None => format!("write `{typed}`; it builds the same nodes"),
        };
        self.propose(
            UNTYPED_ENGINE_CONSTANT,
            lit.span(),
            format!("`{raw}` is `HeadlineFlags` mask {high:#x} and backdrop {backdrop}, `{typed}`"),
            help,
            typed.clone(),
            vec![TextEdit {
                start: edit_start,
                end: edit_end,
                replacement: typed,
            }],
            import,
        );
    }

    /// `untyped_engine_constant` on `Dialog::..().flags(N)`: the dialog's flag byte holds four
    /// fields the builder names (`sims_antics` `v2::lower::builders::dialog`, which packs them
    /// into the same byte): bit 0 `.inform()`, bits 1–3 `.icon_mode(m)`, bits 4–6 `.temp(t)`
    /// and bit 7 `.non_modal()`. `.flags(6)` is `.icon_mode(3)`, `.flags(135)`
    /// `.inform().icon_mode(3).non_modal()`. Not proposed where the chain sets a field
    /// another way too (`.flags` ORs, `.icon_mode` / `.temp` overwrite, so the order matters),
    /// nor for `.flags(0)`, which names no field.
    fn dialog_flags(&mut self, receiver: &V2Expr, lit: &V2Expr) {
        let Some((start, end, v)) = self.int_literal(lit) else {
            return;
        };
        let Ok(byte) = u8::try_from(v) else {
            return;
        };
        if byte == 0 {
            return;
        }
        let sets_field =
            |m: &str| matches!(m, "flags" | "inform" | "icon_mode" | "temp" | "non_modal");
        // The modifiers before it.
        let mut x = receiver;
        while let V2Expr::MethodCall {
            receiver, method, ..
        } = x
        {
            if sets_field(method) {
                return;
            }
            x = receiver;
        }
        // The modifiers after it, as written: `.m(..)` steps from its `)` on.
        let toks = self.tokens;
        let Some(mut close) = self.token_at(lit.span()).map(|t| t + 1) else {
            return;
        };
        if toks.get(close).map(|t| &t.kind) != Some(&K::RParen) {
            return;
        }
        while toks.get(close + 1).map(|t| &t.kind) == Some(&K::Dot) {
            let Some(K::Ident(m)) = toks.get(close + 2).map(|t| &t.kind) else {
                break;
            };
            if sets_field(m) {
                return;
            }
            if toks.get(close + 3).map(|t| &t.kind) != Some(&K::LParen) {
                break;
            }
            let Some(c) = super::syntax::group_close(toks, close + 3, &K::LParen, &K::RParen)
            else {
                return;
            };
            close = c;
        }
        // A chain in parentheses that goes on after them (`(Dialog::..flags(8)).icon_mode(3)`)
        // is one chain the scan above does not follow: left to the reader.
        let mut outer = close;
        while toks.get(outer + 1).map(|t| &t.kind) == Some(&K::RParen) {
            outer += 1;
        }
        if outer != close && toks.get(outer + 1).map(|t| &t.kind) == Some(&K::Dot) {
            return;
        }
        // The method name and its parentheses, as written: `flags(N)`.
        let Some(head) = self.source[..start].strip_suffix("flags(") else {
            return;
        };
        if self.source.get(end..end + 1) != Some(")") {
            return;
        }
        let mut fields = Vec::new();
        if byte & 0x01 != 0 {
            fields.push("inform()".to_owned());
        }
        let mode = (byte >> 1) & 0x07;
        if mode != 0 {
            fields.push(format!("icon_mode({mode})"));
        }
        let temp = (byte >> 4) & 0x07;
        if temp != 0 {
            fields.push(format!("temp({temp})"));
        }
        if byte & 0x80 != 0 {
            fields.push("non_modal()".to_owned());
        }
        let typed = fields.join(".");
        let (edit_start, edit_end) = (head.len(), end + 1);
        let raw = self.source[edit_start..edit_end].to_owned();
        self.propose(
            UNTYPED_ENGINE_CONSTANT,
            lit.span(),
            format!("`{raw}` packs the dialog's fields, `{typed}`"),
            format!("write `{typed}`; it builds the same nodes"),
            typed.clone(),
            vec![TextEdit {
                start: edit_start,
                end: edit_end,
                replacement: typed,
            }],
            None,
        );
    }

    /// `untyped_engine_constant` on a Noun Builder's typed arguments: a modifier's
    /// (`Anim::new(4).table(3)`) and a constructor's (`GoToRelative::at(-1)`).
    pub(super) fn builder_constants(&mut self, x: &V2Expr) {
        match x {
            V2Expr::MethodCall {
                receiver,
                method,
                args,
                ..
            } => {
                let Some(head) = chain_head(receiver) else {
                    return;
                };
                if self.item_names.contains(head) {
                    return;
                }
                let [arg] = args.as_slice() else {
                    return;
                };
                if head == "Headline" && method == "options" {
                    self.headline_options(&arg.value);
                } else if head == "Dialog" && method == "flags" {
                    self.dialog_flags(receiver, &arg.value);
                } else if let Some(ty) = modifier_type(head, method) {
                    self.builder_arg(&arg.value, ty);
                }
            }
            V2Expr::Call { callee, args, .. } => {
                let V2Expr::Path(_, segs) = callee.as_ref() else {
                    return;
                };
                let [head, ctor] = segs.as_slice() else {
                    return;
                };
                if self.item_names.contains(head) {
                    return;
                }
                for (i, a) in args.iter().enumerate() {
                    if let Some(ty) = ctor_type(head, ctor, i) {
                        self.builder_arg(&a.value, ArgType::Enum(ty));
                    }
                }
            }
            _ => {}
        }
    }
}
