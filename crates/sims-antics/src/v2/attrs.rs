//! Rust-style outer attributes: `#[bhav(id = 4096, label = "Main")]`, `#[slot(0)]`,
//! `#[temp(1)]`, `#[ret(temp = 0)]`, `#[addr(16896)]`, `#[bcon(260, 0)]`, ...
//!
//! The parser reads every `#[name]` / `#[name(args)]` in front of an item into [`Attr`]s, and
//! [`ItemAttrs::collect`] folds them into the facts the item takes. Each item kind then names
//! the attributes it accepts ([`ItemAttrs::only`]), so a misplaced attribute is an error at its
//! own span instead of a silent no-op.

use crate::error::{Error, Result, Span};
use crate::v2::ast::TreeFrame;

/// One attribute argument value.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum AttrValue {
    Int(i64),
    Str(String),
    Ident(String),
    /// `[a, b, ..]`: integers (`node_order = [0, 2, 1]`).
    List(Vec<i64>),
}

/// One attribute argument: `key = value` or a positional `value`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AttrArg {
    pub span: Span,
    pub key: Option<String>,
    pub value: AttrValue,
}

/// One parsed `#[name]` or `#[name(args)]`.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Attr {
    pub span: Span,
    pub name: String,
    pub args: Option<Vec<AttrArg>>,
}

/// Parsed `#[bcon(id = N[, label = "..."])]` metadata on a local BCON `mod`.
#[derive(Debug, Clone)]
pub(crate) struct BconTableAttr {
    pub span: Span,
    pub id: u16,
    pub label: Option<String>,
}

/// Parsed `#[strings([id = N][, label = "..."])]` metadata on a `STR#` `const`.
#[derive(Debug, Clone)]
pub(crate) struct StringsAttr {
    pub span: Span,
    pub id: u16,
    pub label: Option<String>,
}

/// The facts a run of attributes gives an item.
#[derive(Debug, Clone, Default)]
pub(crate) struct ItemAttrs {
    /// Every attribute's name and span, in source order (for [`ItemAttrs::only`]).
    pub present: Vec<(String, Span)>,
    /// `#[bhav]` or `#[bhav(..)]`: the `fn` is a standalone BHAV, not an inline helper.
    pub bhav: Option<Span>,
    /// `#[inline]`: an explicit inline helper.
    pub inline: Option<Span>,
    /// `#[id(N)]` or `bhav(id = N)`.
    pub id: Option<(Span, u16)>,
    /// `#[guard_id(N)]`.
    pub guard_id: Option<(Span, u16)>,
    /// `bhav(label = "..")`.
    pub label: Option<(Span, String)>,
    /// `#[frame(..)]` and the header fields of `bhav(..)`.
    pub frame: Option<TreeFrame>,
    /// `#[context(inherit)]` or `bhav(context = inherit)`.
    pub inherit: Option<Span>,
    /// `#[ret(temp = N)]` or `bhav(ret_temp = N)`.
    pub ret_temp: Option<(Span, u8)>,
    /// `#[ret(temp = [..])]` on a tuple-returning tree.
    pub ret_tuple_temps: Option<(Span, Vec<u8>)>,
    /// `#[slot(N)]`.
    pub slot: Option<(Span, i64)>,
    /// `#[param(N)]`: a `let` naming the frame's argument word `param[N]`.
    pub param: Option<(Span, i64)>,
    /// `#[temp(N)]`.
    pub temp: Option<(Span, u8)>,
    /// `#[addr(N)]` or `#[bcon(T, E)]`: an encoded constant operand address.
    pub address: Option<(Span, u16)>,
    /// Bare `#[bcon]` on an `extern mod` (external BCON constant table).
    pub bcon_bare: Option<Span>,
    /// `#[bcon(id = N[, label = "..."])]` on a `mod` (local private BCON table).
    pub bcon_table: Option<BconTableAttr>,
    /// `#[strings([id = N][, label = "..."])]` on a `const` (`STR#` string table).
    pub strings: Option<StringsAttr>,
    /// `#[mac_resource]` on a `#[strings]` table: written as a classic Mac resource.
    pub mac_resource: Option<Span>,
    /// `#[pad4(0xNN)]` on an assignment: its Expression node's operand byte 4.
    pub pad4: Option<(Span, u8)>,
    /// `#[stack_obj]` on a parameter: the callee is entered with the object in the cursor.
    pub stack_obj: Option<Span>,
    /// `#[cancel_on_abort]` on a `while` / `loop` / range `for` statement: the loop leaves
    /// when the running interaction is cancelled (the loop's `cancel_on_abort` flag).
    pub cancel_on_abort: Option<Span>,
    /// `#[bitflags]` on an `enum`: a bitflags type (v3.0 Stage 3A).
    pub bitflags: Option<Span>,
    /// `#[rel_row]` on an `enum`: its variants name columns of a relationship row, so
    /// `Rel::..column(..)` takes them (v3.2 Wave 6B-2).
    pub rel_row: Option<Span>,
    /// `#[derive(Default)]` on a `struct`: every field starts at zero (v3.0 Stage 3A).
    pub derive_default: Option<Span>,
    /// `#[interaction(..)]` on a method, once per attribute (the parser reads the arguments).
    pub interactions: Vec<Span>,
    /// `#[functional(..)]` on a method, once per attribute (the parser reads the arguments).
    pub functional: Vec<Span>,
    /// `#[callback(N, ..)]` on a `#[bhav] fn`, once per attribute (the parser reads them).
    pub callbacks: Vec<Span>,
    /// `#[test]` on a `fn`: a test tree, built only by a test build (v3.2 Wave 6E-1).
    pub test: Option<Span>,
    /// `#[should_panic]` on a `#[test] fn`: the test passes when the tree takes the error
    /// exit (v3.2 Wave 6E-1).
    pub should_panic: Option<Span>,
}

/// Number of shared per-thread SimAntics temporaries (`temp[0..=7]`).
const TEMP_COUNT: i64 = 8;

impl ItemAttrs {
    /// Folds `attrs` into one set of facts, rejecting unknown attributes, malformed arguments
    /// and facts given twice.
    pub(crate) fn collect(attrs: Vec<Attr>) -> Result<Self> {
        let mut out = ItemAttrs::default();
        for attr in attrs {
            out.present.push((attr.name.clone(), attr.span));
            out.apply(attr)?;
        }
        if let (Some(span), None) = (out.should_panic, out.test) {
            return Err(Error::at(
                span,
                "'#[should_panic]' marks a test: write it on a '#[test] fn' ('#[test] #[should_panic] fn name(..)')",
            ));
        }
        Ok(out)
    }

    /// Rejects every attribute not named in `allowed`, naming `what` it was written on.
    pub(crate) fn only(&self, allowed: &[&str], what: &str) -> Result<()> {
        for (name, span) in &self.present {
            if !allowed.contains(&name.as_str()) {
                let hint = if allowed.is_empty() {
                    "takes no attributes".to_owned()
                } else {
                    format!(
                        "takes only {}",
                        allowed
                            .iter()
                            .map(|a| format!("'#[{a}]'"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                return Err(Error::at(
                    *span,
                    format!("'#[{name}]' is not allowed on {what} ({what} {hint})"),
                ));
            }
        }
        Ok(())
    }

    fn apply(&mut self, attr: Attr) -> Result<()> {
        let Attr { span, name, args } = attr;
        let needs_args = |args: Option<Vec<AttrArg>>| {
            args.ok_or_else(|| {
                Error::at(
                    span,
                    format!("'#[{name}]' needs arguments: '#[{name}(..)]'"),
                )
            })
        };
        match name.as_str() {
            "bhav" => {
                set_once(&mut self.bhav, span, span, "#[bhav]")?;
                for arg in args.unwrap_or_default() {
                    let key = arg.key.clone();
                    match key.as_deref() {
                        Some("id") => {
                            let id = arg_u16(&arg, "BHAV id")?;
                            set_once(&mut self.id, arg.span, (arg.span, id), "BHAV id")?;
                        }
                        Some("label") => {
                            let AttrValue::Str(label) = arg.value else {
                                return Err(Error::at(
                                    arg.span,
                                    "'label' takes a string (label = \"Name\")",
                                ));
                            };
                            set_once(&mut self.label, arg.span, (arg.span, label), "BHAV label")?;
                        }
                        Some("context") => {
                            if !crate::v2::lift_syntax_allowed() {
                                return Err(Error::at(arg.span, RETIRED_INHERIT));
                            }
                            expect_ident_value(&arg, "inherit", "context = inherit")?;
                            set_once(&mut self.inherit, arg.span, arg.span, "context")?;
                        }
                        Some("ret_temp") => {
                            if self.ret_tuple_temps.is_some() {
                                return Err(Error::at(arg.span, "duplicate return temp"));
                            }
                            let t = arg_temp(&arg, "return")?;
                            set_once(&mut self.ret_temp, arg.span, (arg.span, t), "return temp")?;
                        }
                        _ => self.frame_arg(span, &arg, "bhav")?,
                    }
                }
            }
            "inline" => {
                if args.is_some() {
                    return Err(Error::at(span, "'#[inline]' takes no arguments"));
                }
                set_once(&mut self.inline, span, span, "#[inline]")?;
            }
            "mac_resource" => {
                if args.is_some() {
                    return Err(Error::at(span, "'#[mac_resource]' takes no arguments"));
                }
                set_once(&mut self.mac_resource, span, span, "#[mac_resource]")?;
            }
            "stack_obj" => {
                if args.is_some() {
                    return Err(Error::at(span, "'#[stack_obj]' takes no arguments"));
                }
                set_once(&mut self.stack_obj, span, span, "#[stack_obj]")?;
            }
            "cancel_on_abort" => {
                if args.is_some() {
                    return Err(Error::at(span, "'#[cancel_on_abort]' takes no arguments"));
                }
                set_once(&mut self.cancel_on_abort, span, span, "#[cancel_on_abort]")?;
            }
            "bitflags" => {
                if args.is_some() {
                    return Err(Error::at(span, "'#[bitflags]' takes no arguments"));
                }
                set_once(&mut self.bitflags, span, span, "#[bitflags]")?;
            }
            "rel_row" => {
                if args.is_some() {
                    return Err(Error::at(span, "'#[rel_row]' takes no arguments"));
                }
                set_once(&mut self.rel_row, span, span, "#[rel_row]")?;
            }
            "test" => {
                if args.is_some() {
                    return Err(Error::at(span, "'#[test]' takes no arguments"));
                }
                set_once(&mut self.test, span, span, "#[test]")?;
            }
            "should_panic" => {
                if args.is_some() {
                    return Err(Error::at(
                        span,
                        "'#[should_panic]' takes no arguments: the SimAntics error exit (253) carries no message to match",
                    ));
                }
                set_once(&mut self.should_panic, span, span, "#[should_panic]")?;
            }
            "derive" => {
                let ok = matches!(
                    args.as_deref(),
                    Some([AttrArg { key: None, value: AttrValue::Ident(d), .. }]) if d == "Default"
                );
                if !ok {
                    return Err(Error::at(
                        span,
                        "only '#[derive(Default)]' is supported (on an object's 'struct')",
                    ));
                }
                set_once(&mut self.derive_default, span, span, "#[derive(Default)]")?;
            }
            // Their arguments are read by the parser (`Parser::parse_attrs`).
            "interaction" => self.interactions.push(span),
            "functional" => self.functional.push(span),
            "callback" => self.callbacks.push(span),
            "id" | "guard_id" => {
                let args = needs_args(args)?;
                let arg = single_positional(span, &name, args)?;
                let id = arg_u16(&arg, "BHAV id")?;
                let slot = if name == "id" {
                    &mut self.id
                } else {
                    &mut self.guard_id
                };
                set_once(slot, span, (arg.span, id), &format!("#[{name}]"))?;
            }
            "frame" => {
                for arg in needs_args(args)? {
                    self.frame_arg(span, &arg, "frame")?;
                }
                if self.frame.is_none() {
                    self.frame = Some(TreeFrame {
                        span,
                        ..TreeFrame::default()
                    });
                }
            }
            "context" => {
                if !crate::v2::lift_syntax_allowed() {
                    return Err(Error::at(span, RETIRED_INHERIT));
                }
                let arg = single_positional(span, &name, needs_args(args)?)?;
                expect_ident_value(&arg, "inherit", "#[context(inherit)]")?;
                set_once(&mut self.inherit, span, span, "#[context]")?;
            }
            "ret" => {
                let args = needs_args(args)?;
                let [arg] = args.as_slice() else {
                    return Err(Error::at(span, "expected '#[ret(temp = N)]'"));
                };
                if arg.key.is_none()
                    && matches!(&arg.value, AttrValue::Ident(n) if n == "stack_obj")
                {
                    return Err(Error::at(
                        arg.span,
                        "a tree cannot return an object in the cursor: a returning frame's stack object goes with the frame (the caller keeps its own), so return it as '#[ret(temp = N)] .. -> ObjectId'",
                    ));
                }
                if arg.key.as_deref() != Some("temp") {
                    return Err(Error::at(arg.span, "expected '#[ret(temp = N)]'"));
                }
                if self.ret_temp.is_some() || self.ret_tuple_temps.is_some() {
                    return Err(Error::at(arg.span, "duplicate return temp"));
                }
                if let AttrValue::List(values) = &arg.value {
                    if !(2..=8).contains(&values.len()) {
                        return Err(Error::at(arg.span, "tuple return needs 2 to 8 temps"));
                    }
                    let mut temps = Vec::with_capacity(values.len());
                    for &value in values {
                        if !(0..=7).contains(&value) {
                            return Err(Error::at(arg.span, "return temp must be 0..=7"));
                        }
                        let temp = value as u8;
                        if temps.contains(&temp) {
                            return Err(Error::at(
                                arg.span,
                                format!("duplicate return temp {temp}"),
                            ));
                        }
                        temps.push(temp);
                    }
                    self.ret_tuple_temps = Some((arg.span, temps));
                } else {
                    self.ret_temp = Some((arg.span, arg_temp(arg, "return")?));
                }
            }
            "slot" => {
                let arg = single_positional(span, &name, needs_args(args)?)?;
                let AttrValue::Int(v) = arg.value else {
                    return Err(Error::at(arg.span, "'#[slot(N)]' takes an integer"));
                };
                set_once(&mut self.slot, span, (arg.span, v), "#[slot]")?;
            }
            "param" => {
                let arg = single_positional(span, &name, needs_args(args)?)?;
                let AttrValue::Int(v) = arg.value else {
                    return Err(Error::at(arg.span, "'#[param(N)]' takes an integer"));
                };
                set_once(&mut self.param, span, (arg.span, v), "#[param]")?;
            }
            "temp" => {
                let arg = single_positional(span, &name, needs_args(args)?)?;
                let t = arg_temp(&arg, "parameter")?;
                set_once(&mut self.temp, span, (arg.span, t), "#[temp]")?;
            }
            "pad4" => {
                let arg = single_positional(span, &name, needs_args(args)?)?;
                let byte = match arg.value {
                    AttrValue::Int(v) => u8::try_from(v).map_err(|_| {
                        Error::at(arg.span, format!("pad4 {v} out of range 0..=255"))
                    })?,
                    _ => return Err(Error::at(arg.span, "'#[pad4(N)]' takes an integer")),
                };
                if byte == 0 {
                    return Err(Error::at(
                        arg.span,
                        "'#[pad4(0)]' changes nothing: an Expression's byte 4 already holds 0x00",
                    ));
                }
                set_once(&mut self.pad4, span, (arg.span, byte), "#[pad4]")?;
            }
            "addr" => {
                let arg = single_positional(span, &name, needs_args(args)?)?;
                let AttrValue::Int(v) = arg.value else {
                    return Err(Error::at(arg.span, "'#[addr(N)]' takes an integer"));
                };
                let address = u16::try_from(v)
                    .ok()
                    .filter(|&a| (a >> 7) <= 191)
                    .ok_or_else(|| {
                        Error::at(
                            arg.span,
                            format!(
                                "BCON address {v} is out of range 0..=24575 (table = address >> 7 must be <= 191)"
                            ),
                        )
                    })?;
                set_once(
                    &mut self.address,
                    span,
                    (arg.span, address),
                    "constant address",
                )?;
            }
            "bcon" => {
                if self.bcon_bare.is_some() || self.bcon_table.is_some() {
                    return Err(Error::at(span, "duplicate #[bcon]"));
                }
                let prev_bcon = self.present.iter().filter(|(n, _)| n == "bcon").count() > 1;
                match args {
                    None => {
                        if self.address.is_some() {
                            let msg = if prev_bcon {
                                "duplicate #[bcon]"
                            } else {
                                "cannot combine '#[addr(..)]' with '#[bcon]'"
                            };
                            return Err(Error::at(span, msg));
                        }
                        self.bcon_bare = Some(span);
                    }
                    Some(args) if args.is_empty() => {
                        return Err(Error::at(
                            span,
                            "'#[bcon]' takes no parentheses on 'extern mod', '(id = N[, label = \"...\"])' on 'mod', or '(<chunk id>, <entry>)' on an extern BCON entry",
                        ));
                    }
                    Some(args) if args.iter().any(|a| a.key.is_some()) => {
                        if self.address.is_some() {
                            let msg = if prev_bcon {
                                "duplicate #[bcon]"
                            } else {
                                "cannot combine '#[addr(..)]' with '#[bcon(..)]'"
                            };
                            return Err(Error::at(span, msg));
                        }
                        let mut id = None;
                        let mut label = None;
                        for arg in args {
                            match arg.key.as_deref() {
                                Some("id") => {
                                    let v = arg_u16(&arg, "BCON chunk id")?;
                                    set_once(&mut id, arg.span, v, "BCON id")?;
                                }
                                Some("label") => {
                                    let AttrValue::Str(s) = arg.value else {
                                        return Err(Error::at(
                                            arg.span,
                                            "'label' takes a string (label = \"Name\")",
                                        ));
                                    };
                                    set_once(&mut label, arg.span, s, "BCON label")?;
                                }
                                Some(other) => {
                                    return Err(Error::at(
                                        arg.span,
                                        format!(
                                            "unknown '#[bcon(..)]' field '{other}' (expected 'id' or 'label')"
                                        ),
                                    ));
                                }
                                None => {
                                    return Err(Error::at(
                                        arg.span,
                                        "expected named argument 'id = N' or 'label = \"...\"' in '#[bcon(..)]'",
                                    ));
                                }
                            }
                        }
                        let Some(id) = id else {
                            return Err(Error::at(
                                span,
                                "'#[bcon(..)]' on a local BCON 'mod' requires 'id = <chunk id>'",
                            ));
                        };
                        self.bcon_table = Some(BconTableAttr { span, id, label });
                    }
                    Some(args) => {
                        let [table, entry] = args.as_slice() else {
                            return Err(Error::at(
                                span,
                                "expected '#[bcon(<chunk id>, <entry>)]' or '#[bcon(id = N[, label = \"...\"])]'",
                            ));
                        };
                        let (AttrValue::Int(t), AttrValue::Int(e)) = (&table.value, &entry.value)
                        else {
                            return Err(Error::at(span, "expected '#[bcon(<chunk id>, <entry>)]'"));
                        };
                        let address = bcon_entry_address(table.span, *t, *e)?;
                        set_once(&mut self.address, span, (span, address), "constant address")?;
                    }
                }
            }
            "strings" => {
                if self.strings.is_some() {
                    return Err(Error::at(span, "duplicate #[strings]"));
                }
                let mut id = None;
                let mut label = None;
                for arg in args.unwrap_or_default() {
                    match arg.key.as_deref() {
                        Some("id") => {
                            let v = arg_u16(&arg, "STR# chunk id")?;
                            set_once(&mut id, arg.span, v, "STR# id")?;
                        }
                        Some("label") => {
                            let AttrValue::Str(s) = arg.value else {
                                return Err(Error::at(
                                    arg.span,
                                    "'label' takes a string (label = \"Name\")",
                                ));
                            };
                            set_once(&mut label, arg.span, s, "STR# label")?;
                        }
                        Some(other) => {
                            return Err(Error::at(
                                arg.span,
                                format!(
                                    "unknown '#[strings(..)]' field '{other}' (expected 'id' or 'label')"
                                ),
                            ));
                        }
                        None => {
                            return Err(Error::at(
                                arg.span,
                                "expected named argument 'id = N' or 'label = \"...\"' in '#[strings(..)]'",
                            ));
                        }
                    }
                }
                self.strings = Some(StringsAttr {
                    span,
                    id: id.unwrap_or(301),
                    label,
                });
            }
            other => {
                return Err(Error::at(
                    span,
                    format!(
                        "unknown attribute '#[{other}]' (expected bhav, inline, id, guard_id, frame, context, ret, slot, param, temp, addr, bcon, strings, mac_resource, pad4, cancel_on_abort, test, or should_panic)"
                    ),
                ));
            }
        }
        Ok(())
    }

    /// One BHAV header field of `#[frame(..)]` or `#[bhav(..)]`.
    fn frame_arg(&mut self, attr_span: Span, arg: &AttrArg, attr: &str) -> Result<()> {
        let frame = self.frame.get_or_insert(TreeFrame {
            span: attr_span,
            ..TreeFrame::default()
        });
        let Some(key) = arg.key.as_deref() else {
            let flag = match &arg.value {
                AttrValue::Ident(name) if name == "empty" => Some((&mut frame.empty, "empty")),
                AttrValue::Ident(name) if name == "share_tails" => {
                    Some((&mut frame.share_tails, "share_tails"))
                }
                AttrValue::Ident(name) if name == "keep_layout" => {
                    Some((&mut frame.keep_layout, "keep_layout"))
                }
                AttrValue::Ident(name) if name == "no_trailing_return" => {
                    Some((&mut frame.no_trailing_return, "no_trailing_return"))
                }
                AttrValue::Ident(name) if name == "packed" => Some((&mut frame.packed, "packed")),
                _ => None,
            };
            if let Some((slot, name)) = flag {
                if std::mem::replace(slot, true) {
                    return Err(Error::at(
                        arg.span,
                        format!("duplicate header field '{name}'"),
                    ));
                }
                return Ok(());
            }
            return Err(Error::at(
                arg.span,
                format!(
                    "expected 'key = value', 'empty', 'share_tails', 'keep_layout', 'no_trailing_return' or 'packed' in '#[{attr}(..)]'"
                ),
            ));
        };
        let int = |what: &str| -> Result<i64> {
            match arg.value {
                AttrValue::Int(v) => Ok(v),
                _ => Err(Error::at(arg.span, format!("'{what}' takes an integer"))),
            }
        };
        let byte = |what: &str| -> Result<u8> {
            u8::try_from(int(what)?)
                .map_err(|_| Error::at(arg.span, format!("'{what}' must fit in a byte (0..=255)")))
        };
        let word = |what: &str| -> Result<u16> {
            u16::try_from(int(what)?)
                .map_err(|_| Error::at(arg.span, format!("'{what}' is out of u16 range")))
        };
        if matches!(
            key,
            "empty" | "share_tails" | "keep_layout" | "no_trailing_return" | "packed"
        ) {
            return Err(Error::at(
                arg.span,
                format!("'{key}' takes no value: write '#[{attr}(.., {key})]'"),
            ));
        }
        let dup = match key {
            "args" => frame.args.replace(byte("args")?).is_some(),
            "locals" => frame.locals.replace(word("locals")?).is_some(),
            "format" => frame.format.replace(word("format")?).is_some(),
            "revision" => frame
                .revision
                .replace(
                    u32::try_from(int("revision")?)
                        .map_err(|_| Error::at(arg.span, "'revision' is out of u32 range"))?,
                )
                .is_some(),
            "kind" => frame.kind.replace(byte("kind")?).is_some(),
            "node_order" => {
                let AttrValue::List(entries) = &arg.value else {
                    return Err(Error::at(
                        arg.span,
                        "'node_order' takes a list of node numbers (node_order = [0, 2, 1])",
                    ));
                };
                let order = entries
                    .iter()
                    .map(|&n| {
                        u16::try_from(n).map_err(|_| {
                            Error::at(
                                arg.span,
                                format!("'node_order' entry {n} is not a node number"),
                            )
                        })
                    })
                    .collect::<Result<Vec<u16>>>()?;
                frame.node_order.replace(order).is_some()
            }
            "dead_false" => {
                if !matches!(&arg.value, AttrValue::Ident(v) if v == "error") {
                    return Err(Error::at(
                        arg.span,
                        "'dead_false' takes 'error' (dead_false = error); without it, a \
                         statement's dead false branch goes to the next node",
                    ));
                }
                std::mem::replace(&mut frame.dead_false_error, true)
            }
            "loop_draws" => {
                if !matches!(&arg.value, AttrValue::Ident(v) if v == "break") {
                    return Err(Error::at(
                        arg.span,
                        "'loop_draws' takes 'break' (loop_draws = break); without it, a loop's \
                         leading draw sends its dead false branch to the next node",
                    ));
                }
                std::mem::replace(&mut frame.loop_draws_break, true)
            }
            other => {
                let more = if attr == "bhav" {
                    "id, label, context, ret_temp, "
                } else {
                    ""
                };
                return Err(Error::at(
                    arg.span,
                    format!(
                        "unknown '#[{attr}(..)]' field '{other}' (expected {more}args, locals, format, revision, kind, node_order, dead_false, loop_draws, empty, share_tails, keep_layout, no_trailing_return, or packed)"
                    ),
                ));
            }
        };
        if dup {
            return Err(Error::at(
                arg.span,
                format!("duplicate header field '{key}'"),
            ));
        }
        Ok(())
    }
}

/// Encodes BCON chunk `table` entry `entry` as a constant operand address (`(t << 7) | e`).
pub(crate) fn bcon_entry_address(span: Span, table: i64, entry: i64) -> Result<u16> {
    let t = u16::try_from(table)
        .ok()
        .and_then(crate::v2::parser::bcon_chunk_table)
        .ok_or_else(|| {
            Error::at(
                span,
                format!(
                    "BCON chunk id {table} is not addressable (expected 4096..=4159 private, 8192..=8255 semi-global, or 256..=319 global)"
                ),
            )
        })?;
    if !(0..=127).contains(&entry) {
        return Err(Error::at(
            span,
            format!("BCON entry index {entry} is out of range 0..=127"),
        ));
    }
    Ok((t << 7) | entry as u16)
}

fn set_once<T>(slot: &mut Option<T>, span: Span, value: T, what: &str) -> Result<()> {
    if slot.replace(value).is_some() {
        return Err(Error::at(span, format!("duplicate {what}")));
    }
    Ok(())
}

fn single_positional(span: Span, name: &str, args: Vec<AttrArg>) -> Result<AttrArg> {
    let mut args = args.into_iter();
    match (args.next(), args.next()) {
        (Some(arg), None) if arg.key.is_none() => Ok(arg),
        _ => Err(Error::at(
            span,
            format!("'#[{name}(..)]' takes exactly one positional argument"),
        )),
    }
}

fn arg_u16(arg: &AttrArg, what: &str) -> Result<u16> {
    match arg.value {
        AttrValue::Int(v) => u16::try_from(v)
            .map_err(|_| Error::at(arg.span, format!("{what} {v} out of u16 range"))),
        _ => Err(Error::at(arg.span, format!("{what} must be an integer"))),
    }
}

fn arg_temp(arg: &AttrArg, what: &str) -> Result<u8> {
    match arg.value {
        AttrValue::Int(v) if (0..TEMP_COUNT).contains(&v) => Ok(v as u8),
        AttrValue::Int(v) => Err(Error::at(
            arg.span,
            format!(
                "{what} temp slot {v} is out of range (SimAntics has temp[0]..=temp[{}])",
                TEMP_COUNT - 1
            ),
        )),
        _ => Err(Error::at(
            arg.span,
            format!("{what} temp slot must be an integer"),
        )),
    }
}

fn expect_ident_value(arg: &AttrArg, want: &str, spelling: &str) -> Result<()> {
    if arg.value == AttrValue::Ident(want.to_owned()) {
        Ok(())
    } else {
        Err(Error::at(arg.span, format!("expected '{spelling}'")))
    }
}

/// The message of a `context = inherit` (or `#[context(inherit)]`) tree, a form v3.0 retired.
const RETIRED_INHERIT: &str = "v3.0 retired 'context = inherit': a tree that runs as whoever runs its caller takes 'me: &mut Actor' (or 'me: &Actor' when it never changes its runner) as its first parameter, with no receiver, and its callers pass their runner ('f(me, ..)', a Sim tree's 'f(sim, ..)')";
