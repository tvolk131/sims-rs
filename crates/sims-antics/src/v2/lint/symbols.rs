//! Cross-file symbols (callables, return kinds) and temp-read helpers.

use super::*;

// ---------------------------------------------------------------------------------------
// Symbols shared by the file set
// ---------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RetKind {
    Bool,
    Result,
    Other,
}

#[derive(Default)]
pub(super) struct Symbols {
    /// Callee (`name` or `module::name`) -> return kind (`None` when definitions disagree).
    pub(super) returns: BTreeMap<String, Option<RetKind>>,
    /// Callee -> the temp an `#[ret(temp = N)] -> Option<T>` definition leaves its value in
    /// (`None` when a definition is no such tree, or definitions disagree).
    pub(super) option_temps: BTreeMap<String, Option<u8>>,
    /// Every identifier written right after a `.` (fields, methods, BCON entries).
    pub(super) field_names: BTreeSet<String>,
    /// Every two-segment path `A::b` that may read a BCON entry, as `(body, A, b)` with
    /// `body` `object:<file>:Name`, `template:Name`, or `module` (outside any body). Filled
    /// per file by [`bcon_path_reads`].
    pub(super) bcon_paths: BTreeSet<(String, String, String)>,
    /// The names of BCON tables (`bcon` labels, `extern bcon` names), anywhere in the set.
    pub(super) bcon_names: BTreeSet<String>,
    /// The templates the file set declares.
    pub(super) template_names: BTreeSet<String>,
    /// Template name -> how many templates of that name the file set declares.
    pub(super) template_counts: BTreeMap<String, usize>,
    /// Template name -> the functions and trees it declares: an object that extends it, in
    /// any file, calls them by their bare names.
    pub(super) template_fns: BTreeMap<String, BTreeSet<String>>,
    /// Template name -> the `const NAME: i16|bool [= ...];` tuning parameters it declares.
    pub(super) template_params: BTreeMap<String, BTreeSet<String>>,
    /// Template name -> its `state` declarations `(name, explicit_slot)` in declaration order.
    pub(super) template_states: BTreeMap<String, Vec<(String, Option<u16>)>>,
    /// Template name -> the member constants (`Const`, `Param`, `ParamAssign`, `Sound`, `Slot`)
    /// it declares.
    pub(super) template_consts: BTreeMap<String, BTreeSet<String>>,
    /// Literal `attr[N]` indices (from raw tokens and `raw { }` blocks).
    pub(super) attr_indices: BTreeSet<i64>,
    /// Identifier-like words in `raw { }` code (not its comments or strings), less the
    /// names a block declares as its own `.air` constants: lowering resolves every other
    /// v2 `const` a raw block names.
    pub(super) raw_words: BTreeSet<String>,
    /// How often each identifier is written outside a `const` declaration's name and not as an
    /// index base (`ident[...]`). A `raw` block's uses are in `raw_words`.
    pub(super) const_uses: BTreeMap<String, usize>,
    /// How often each identifier is written outside a `const` declaration's name immediately
    /// before `[` (can be a use of a block `const` bound to `local`/`temp`/`global`/`param`,
    /// never a scalar file/object `const`).
    pub(super) indexed_const_uses: BTreeMap<String, usize>,
    /// Whether code outside the file set's names may read BCON entries by number: a `raw`
    /// `bcon[N]`, or an `extern` tree (globals and semi-globals can read an object's
    /// private tables).
    pub(super) bcon_by_number: bool,
    /// The literal indices `raw` blocks read as `bcon[N]` or `const[N]` (an `extern bcon`
    /// entry's address, read by number).
    pub(super) raw_bcon_numbers: BTreeSet<i64>,
    /// Whether a `raw` block reads `bcon[..]` or `const[..]` at an index that is not a
    /// literal number.
    pub(super) raw_bcon_dynamic: bool,
}

impl Symbols {
    pub(super) fn add_file(&mut self, file: &V2File, tokens: &[crate::v2::lexer::Token]) {
        // A `use` may import a BCON table named `me` (not resolved here): an imported `me`,
        // or a glob from outside `std`.
        for u in &file.uses {
            for item in &u.items {
                let glob = item.name == "*" && u.module_path.first().is_none_or(|m| m != "std");
                if glob || item.alias.as_deref().unwrap_or(&item.name) == "me" {
                    self.bcon_names.insert("me".to_owned());
                }
            }
        }
        let mut declared: BTreeSet<usize> = const_bindings(tokens)
            .into_iter()
            .flat_map(|b| b.names.into_iter().map(|(i, _)| i))
            .collect();
        // Also exclude declaration-site identifiers of `#[strings] const` and `mod { const ... }`
        // items (which `const_bindings` skips) so they do not count as uses of an outer `const`.
        for (i, t) in tokens.iter().enumerate() {
            if matches!(&t.kind, TokenKind::Ident(k) if k == "const")
                && matches!(
                    tokens.get(i + 1).map(|n| &n.kind),
                    Some(TokenKind::Ident(_))
                )
            {
                declared.insert(i + 1);
            }
        }
        for (i, t) in tokens.iter().enumerate() {
            if let TokenKind::Ident(name) = &t.kind
                && !declared.contains(&i)
            {
                if matches!(
                    tokens.get(i + 1).map(|n| &n.kind),
                    Some(TokenKind::LBracket)
                ) {
                    *self.indexed_const_uses.entry(name.clone()).or_default() += 1;
                } else {
                    *self.const_uses.entry(name.clone()).or_default() += 1;
                }
            }
            match &t.kind {
                TokenKind::Ident(name) => {
                    if i > 0 && tokens[i - 1].kind == TokenKind::Dot {
                        self.field_names.insert(name.clone());
                    }
                    if name == "attr"
                        && let (Some(open), Some(idx)) = (tokens.get(i + 1), tokens.get(i + 2))
                        && open.kind == TokenKind::LBracket
                        && let TokenKind::Int(n) = idx.kind
                    {
                        self.attr_indices.insert(n);
                    }
                }
                TokenKind::RawBlock(code) => {
                    // `.air` reads a BCON entry as `bcon[N]` or `const[N]`.
                    let (numbers, dynamic) = raw_bcon_reads(code);
                    self.bcon_by_number |= raw_indexes(code, "bcon")
                        || raw_indexes(code, "const")
                        || !numbers.is_empty()
                        || dynamic;
                    self.raw_bcon_numbers.extend(numbers);
                    self.raw_bcon_dynamic |= dynamic;
                    // Names and indices in `.air` code, not in its comments or strings
                    // (a quoted tree label may read `attr[7]`).
                    let outside = air_code_only(code);
                    self.raw_words
                        .extend(air_name_uses(&outside).into_iter().map(str::to_owned));
                    // A BCON entry read by name: `Table.entry` or `Table::entry`.
                    self.field_names
                        .extend(air_members(&outside).into_iter().map(str::to_owned));
                    for (pos, _) in code.match_indices("attr[") {
                        let digits: String = code[pos + 5..]
                            .chars()
                            .take_while(char::is_ascii_digit)
                            .collect();
                        if let Ok(n) = digits.parse() {
                            self.attr_indices.insert(n);
                        }
                    }
                }
                _ => {}
            }
        }
        let add_members = |members: &[ObjectMember], this: &mut Self| {
            for m in members {
                match m {
                    ObjectMember::Bcon(b) => {
                        this.bcon_names.extend(bcon_names(&b.name));
                    }
                    ObjectMember::ExternBcon(b) => {
                        this.bcon_names.insert(b.name.clone());
                    }
                    ObjectMember::Fn(f) => this.add_fn(f),
                    ObjectMember::Tree(t) => this.add_tree(&t.ident, &t.ret),
                    ObjectMember::ImplObject(imp) => {
                        for h in &imp.hooks {
                            let kind = if h.returns_bool {
                                RetKind::Bool
                            } else {
                                RetKind::Other
                            };
                            this.add_return(h.kind.fn_name(), kind);
                        }
                    }
                    ObjectMember::ExternMod(m) => {
                        this.bcon_by_number = true;
                        for f in &m.fns {
                            this.add_tree(&format!("{}::{}", m.name, f.name), &f.ret);
                        }
                    }
                    _ => {}
                }
            }
        };
        for item in &file.items {
            match item {
                V2Item::Fn(f) => self.add_fn(f),
                V2Item::ExternMod(m) => {
                    self.bcon_by_number = true;
                    for f in &m.fns {
                        self.add_tree(&format!("{}::{}", m.name, f.name), &f.ret);
                    }
                }
                V2Item::ExternBcon(b) => {
                    self.bcon_names.insert(b.name.clone());
                }
                V2Item::Object(o) => add_members(&o.members, self),
                V2Item::Template(t) => {
                    self.template_names.insert(t.name.clone());
                    *self.template_counts.entry(t.name.clone()).or_insert(0) += 1;
                    let fns = self.template_fns.entry(t.name.clone()).or_default();
                    let params = self.template_params.entry(t.name.clone()).or_default();
                    let states = self.template_states.entry(t.name.clone()).or_default();
                    let consts = self.template_consts.entry(t.name.clone()).or_default();
                    for m in &t.members {
                        match m {
                            ObjectMember::Fn(f) => {
                                fns.insert(f.name.clone());
                            }
                            ObjectMember::Tree(t) => {
                                fns.insert(t.ident.clone());
                            }
                            ObjectMember::State(s) => {
                                states.push((s.name.clone(), s.slot.map(|(_, n)| n)));
                            }
                            ObjectMember::Param(p) => {
                                params.insert(p.name.clone());
                                consts.insert(p.name.clone());
                            }
                            ObjectMember::Const(c) => {
                                consts.insert(c.name.clone());
                            }
                            ObjectMember::ParamAssign(pa) => {
                                consts.insert(pa.name.clone());
                            }
                            ObjectMember::Sound(s) => {
                                consts.insert(s.name.clone());
                            }
                            ObjectMember::Slot(s) => {
                                consts.insert(s.name.clone());
                            }
                            ObjectMember::Strings(s) => {
                                consts.insert(s.name.clone());
                            }
                            _ => {}
                        }
                    }
                    add_members(&t.members, self);
                }
                _ => {}
            }
        }
    }

    fn add_fn(&mut self, f: &FnDecl) {
        let kind = match f.return_type {
            Some(V2Type::Bool) => RetKind::Bool,
            _ => RetKind::Other,
        };
        self.add_return(&f.name, kind);
        self.add_option(&f.name, None);
    }

    /// A tree or `extern` function and its return ABI.
    fn add_tree(&mut self, name: &str, ret: &ReturnAbi) {
        self.add_return(name, ret_kind(ret));
        self.add_option(name, option_temp(ret));
    }

    fn add_option(&mut self, name: &str, temp: Option<u8>) {
        self.option_temps
            .entry(name.to_owned())
            .and_modify(|t| {
                if *t != temp {
                    *t = None;
                }
            })
            .or_insert(temp);
    }

    fn add_return(&mut self, name: &str, kind: RetKind) {
        self.returns
            .entry(name.to_owned())
            .and_modify(|k| {
                if *k != Some(kind) {
                    *k = None;
                }
            })
            .or_insert(Some(kind));
    }

    pub(super) fn user_defined(&self, name: &str) -> bool {
        self.returns.contains_key(name)
    }

    /// The return kind of a call, when it is known and unambiguous.
    pub(super) fn call_kind(&self, callee: &V2Expr) -> Option<(String, RetKind)> {
        let name = match callee {
            V2Expr::Ident(_, n) => n.clone(),
            V2Expr::Path(_, segs) => segs.join("::"),
            _ => return None,
        };
        if let Some(kind) = self.returns.get(&name) {
            return kind.map(|k| (name, k));
        }
        match name.as_str() {
            // Pure: a dropped result makes the call pointless.
            "can_afford" | "expr" => Some((name, RetKind::Bool)),
            _ => None,
        }
    }
}

/// Whether `word` (the last word of a callee's name) can name its value: an identifier that
/// is no keyword or builtin word.
pub(super) fn fresh_word(word: &str) -> bool {
    const TAKEN: &[&str] = &[
        "as",
        "attr",
        "break",
        "const",
        "continue",
        "data",
        "else",
        "enum",
        "false",
        "fn",
        "for",
        "global",
        "if",
        "in",
        "let",
        "local",
        "loop",
        "match",
        "me",
        "mod",
        "my",
        "param",
        "return",
        "self",
        "stack_obj",
        "state",
        "temp",
        "true",
        "use",
        "while",
    ];
    word.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !TAKEN.contains(&word)
}

/// Whether `list` (nested statements included) declares a binding named `name`.
pub(super) fn declares(list: &[V2Stmt], name: &str) -> bool {
    let mut found = false;
    walk_stmts(list, &mut |s| {
        found |= match s {
            V2Stmt::Let { name: n, .. }
            | V2Stmt::LetSome { name: n, .. }
            | V2Stmt::IfLetSome { name: n, .. }
            | V2Stmt::LetUninit { name: n, .. }
            | V2Stmt::ForEach { binding: n, .. } => n == name,
            _ => false,
        };
        if !found {
            for e in stmt_exprs(s) {
                walk_expr(e, &mut |x| {
                    if let V2Expr::Closure { param, .. } = x
                        && param == name
                    {
                        found = true;
                    }
                });
            }
        }
    });
    found
}

/// Whether `e` reads `temp[N]`.
fn is_temp_read(e: &V2Expr, temp: u8) -> bool {
    matches!(e, V2Expr::Index { base, index, .. }
        if is_ident(base, "temp") && matches!(index.as_ref(), V2Expr::Int(_, n) if *n == i64::from(temp)))
}

/// The `temp[N]` reads in `list` that still read what a call before the list left there:
/// those of the statements before the first that may change a temp (a call, a `raw` block,
/// a loop or block statement, a `let Some`, a write naming `temp`, a `&mut`, a `?`).
pub(super) fn value_reads(list: &[V2Stmt], temp: u8) -> Vec<&V2Expr> {
    let mut reads = Vec::new();
    for s in list {
        let one = std::slice::from_ref(s);
        let mut keeps = true;
        walk_stmts(one, &mut |st| {
            keeps &= match st {
                V2Stmt::RawAir { .. }
                | V2Stmt::While { .. }
                | V2Stmt::ForEach { .. }
                | V2Stmt::Block { .. }
                | V2Stmt::WithLock { .. }
                | V2Stmt::Defer { .. }
                | V2Stmt::LetSome { .. }
                | V2Stmt::IfLetSome { .. }
                | V2Stmt::LetUninit { .. } => false,
                V2Stmt::Assign { target, .. } => mentions_ident(target, "temp").is_none(),
                _ => true,
            };
        });
        let calls = any_expr(one, &mut |e| {
            matches!(
                e,
                V2Expr::Call { .. }
                    | V2Expr::MethodCall { .. }
                    | V2Expr::MutRef { .. }
                    | V2Expr::Try { .. }
                    | V2Expr::Block { .. }
            )
        });
        if !keeps || calls {
            break;
        }
        walk_stmts(one, &mut |st| {
            for e in stmt_exprs(st) {
                walk_expr(e, &mut |x| {
                    if is_temp_read(x, temp) {
                        reads.push(x);
                    }
                });
            }
        });
    }
    reads
}

/// The temp a `#[ret(temp = N)] -> Option<T>` tree leaves its value in.
pub(super) fn option_temp(r: &ReturnAbi) -> Option<u8> {
    match r {
        ReturnAbi::Value {
            temp, option: true, ..
        } => Some(*temp),
        _ => None,
    }
}

/// A `#[bhav] fn` or `extern` fn's return kind. A `-> bool` tree is often run for what it does
/// (a test that also acts), so only a dropped `Result` counts for these.
pub(super) fn ret_kind(r: &ReturnAbi) -> RetKind {
    match r {
        ReturnAbi::Bool => RetKind::Other,
        ReturnAbi::Result | ReturnAbi::ResultValue { .. } => RetKind::Result,
        ReturnAbi::Void | ReturnAbi::Value { .. } => RetKind::Other,
    }
}
