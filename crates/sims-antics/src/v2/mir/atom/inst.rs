//! Instructions ([`Inst`]): construction, statements, spelling and tokens.

use super::*;

impl Inst {
    fn of(form: InstForm) -> Self {
        Inst(Arc::new(InstData {
            form,
            spelling: OnceLock::new(),
        }))
    }

    /// `let name;`.
    pub(crate) fn decl(name: &str) -> Self {
        Inst::of(InstForm::Let {
            name: name.into(),
            init: None,
        })
    }

    /// `let name = init;`.
    pub(crate) fn let_(name: &str, init: impl Into<Opnd>) -> Self {
        Inst::of(InstForm::Let {
            name: name.into(),
            init: Some(init.into()),
        })
    }

    /// `lhs op rhs;`.
    pub(crate) fn assign(lhs: Opnd, op: AOp, rhs: Opnd) -> Self {
        Inst::of(InstForm::Assign { lhs, op, rhs })
    }

    /// `lhs := rhs;`.
    pub(crate) fn set(lhs: Opnd, rhs: Opnd) -> Self {
        Inst::assign(lhs, AOp::SET, rhs)
    }

    /// `return TARGET;`.
    pub(crate) fn ret(target: Ret) -> Self {
        Inst::of(InstForm::Return(target))
    }

    /// `break;` / `break 'label;`.
    pub(crate) fn brk(label: Option<&str>) -> Self {
        Inst::of(InstForm::Break(label.map(Into::into)))
    }

    /// `continue;` / `continue 'label;`.
    pub(crate) fn cont(label: Option<&str>) -> Self {
        Inst::of(InstForm::Continue(label.map(Into::into)))
    }

    /// The instruction spelled `text`, as a [`Text`] atom: a line the lowering did not build
    /// from parts (a raw block's line, a renamed or re-placed spelling).
    pub(crate) fn new(text: impl AsRef<str>) -> Self {
        Inst::of(InstForm::Text(Text::new(text.as_ref())))
    }

    /// What the instruction is.
    pub(crate) fn form(&self) -> &InstForm {
        &self.0.form
    }

    /// `lhs OP rhs;`, `OP` spelled as `.air` spells an assignment operator.
    pub(crate) fn store(lhs: impl Into<Opnd>, op: &str, rhs: impl Into<Opnd>) -> Self {
        let op = AOp::read(op).unwrap_or_else(|| panic!("not an assignment operator: {op:?}"));
        Inst::assign(lhs.into(), op, rhs.into())
    }

    /// `name(arg, ..);`.
    pub(crate) fn prim(name: &str, args: Vec<Opnd>) -> Self {
        Inst::call(Call {
            args,
            ..Call::new(name)
        })
    }

    /// `name(arg, .., from: FROM);`, or without the `from` argument.
    pub(crate) fn prim_from(name: &str, args: Vec<Opnd>, from: Option<&str>) -> Self {
        let call = Call {
            args,
            ..Call::new(name)
        };
        Inst::call(match from {
            Some(from) => call.key("from", from),
            None => call,
        })
    }

    /// The test node `cond` run as a statement (`cond;`), both exits on to the next.
    pub(crate) fn test(cond: &Cond) -> Self {
        match cond.form() {
            CondForm::Call { not: false, call } => Inst::call(call.clone()),
            _ => Inst::new(format!("{};", cond.text())),
        }
    }

    /// `call;`: a plain call is read by its parts, a padded or raw-opcode one through its
    /// spelling.
    pub(crate) fn call(call: Call) -> Self {
        if call.is_plain() {
            Inst::of(InstForm::Call(call))
        } else {
            Inst::new(format!("{call};"))
        }
    }

    /// `const name = value;`.
    pub(crate) fn constant(name: &str, value: &str) -> Self {
        let mut text = String::with_capacity(name.len() + value.len() + 10);
        for part in ["const ", name, " = ", value, ";"] {
            text.push_str(part);
        }
        Inst::of(InstForm::Text(Text::new(&text)))
    }

    /// A `let name = init;` / `let name;` split into the declaration `let name;` and the store
    /// `name := init;` (`None` when it is no `let`).
    pub(crate) fn split_let(&self) -> Option<(Inst, Option<Inst>)> {
        let (name, init) = match &self.0.form {
            InstForm::Let { name, init } => (&**name, init.clone()),
            InstForm::Text(t) => {
                let decl = t.text().strip_prefix("let ")?;
                let (name, init) = decl
                    .strip_suffix(';')
                    .unwrap_or(decl)
                    .split_once(" = ")
                    .map_or((decl.trim_end_matches(';'), None), |(n, v)| (n, Some(v)));
                (name, init.map(Opnd::of))
            }
            _ => return None,
        };
        let store = init.map(|init| Inst::set(Opnd::of(name), init));
        Some((Inst::decl(name), store))
    }

    /// `break 'label;` / `continue 'label;` (`kw` the keyword), or the bare jump.
    pub(crate) fn jump(kw: &str, label: Option<&str>) -> Self {
        match kw {
            "break" => Inst::brk(label),
            "continue" => Inst::cont(label),
            _ => panic!("not a jump keyword: {kw:?}"),
        }
    }

    /// The primitive call: a [`InstForm::Call`], or a [`Text`] atom that spells one however it
    /// is spaced ([`Call::read_loose`]).
    pub(crate) fn as_call(&self) -> Option<&Call> {
        match &self.0.form {
            InstForm::Call(call) => Some(call),
            InstForm::Text(t) => match t.call() {
                Some((false, call)) => Some(call),
                _ => None,
            },
            _ => None,
        }
    }

    /// The instruction with each operand `f` maps replaced: `None` for a [`Text`] atom, whose
    /// operands are not read apart, and the same atom where `f` maps none.
    pub(crate) fn map_operands(&self, f: &dyn Fn(&Opnd) -> Option<Opnd>) -> Option<Inst> {
        let form = match &self.0.form {
            InstForm::Let {
                name,
                init: Some(init),
            } => f(init).map(|init| InstForm::Let {
                name: name.clone(),
                init: Some(init),
            }),
            InstForm::Assign { lhs, op, rhs } => match (f(lhs), f(rhs)) {
                (None, None) => None,
                (l, r) => Some(InstForm::Assign {
                    lhs: l.unwrap_or_else(|| lhs.clone()),
                    op: *op,
                    rhs: r.unwrap_or_else(|| rhs.clone()),
                }),
            },
            InstForm::Call(call) => call.map(f).map(InstForm::Call),
            InstForm::Text(_) => return None,
            InstForm::Let { init: None, .. }
            | InstForm::Return(_)
            | InstForm::Break(_)
            | InstForm::Continue(_) => None,
        };
        Some(form.map_or_else(|| self.clone(), Inst::of))
    }

    /// The instruction with its identifiers renamed per `map`, as [`crate::v2::mir::rename_idents`]
    /// renames its spelling (a label is no identifier).
    pub(crate) fn rename(&self, map: &BTreeMap<String, String>) -> Inst {
        let typed = match &self.0.form {
            // A keyword the map names is renamed in the spelling, as `rename_idents` does.
            _ if renames_keyword(map) => None,
            InstForm::Let { name, init } if map.contains_key(&**name) => {
                let init = init
                    .as_ref()
                    .map(|i| i.renamed(map).unwrap_or_else(|| i.clone()));
                Some(Inst::of(InstForm::Let {
                    name: map[&**name].as_str().into(),
                    init,
                }))
            }
            // A call's name and keys are identifiers too.
            InstForm::Call(call)
                if map.contains_key(&*call.name)
                    || call.keyed.iter().any(|(k, _)| map.contains_key(&**k)) =>
            {
                None
            }
            _ => self.map_operands(&|o| o.renamed(map)),
        };
        typed.unwrap_or_else(|| Inst::new(crate::v2::mir::rename_idents(self.text(), map)))
    }

    /// It runs a primitive that formats text ([`crate::v2::mir::formats_text`] of its spelling).
    pub(crate) fn formats_text(&self) -> bool {
        self.formats_text_with(true)
    }

    /// [`Inst::formats_text`], counting a Special Effect caption only when `captions`.
    pub(crate) fn formats_text_with(&self, captions: bool) -> bool {
        match &self.0.form {
            InstForm::Let { init, .. } => {
                init.as_ref().is_some_and(|o| o.formats_text_with(captions))
            }
            InstForm::Assign { lhs, rhs, .. } => {
                lhs.formats_text_with(captions) || rhs.formats_text_with(captions)
            }
            InstForm::Return(_) | InstForm::Break(_) | InstForm::Continue(_) => false,
            InstForm::Call(call) => call.formats_text_with(captions),
            InstForm::Text(t) => crate::v2::mir::formats_text_with(t.text(), captions),
        }
    }

    /// The `.air` spelling, printed on first use.
    pub(crate) fn text(&self) -> &str {
        self.spelling().text()
    }

    /// The spelling as a [`Text`]: its tokens are read through it, once per spelling.
    fn spelling(&self) -> &Text {
        match &self.0.form {
            InstForm::Text(t) => t,
            form => self.0.spelling.get_or_init(|| Text::new(&form.to_string())),
        }
    }

    /// The instruction's tokens, without the end marker (`None` when it does not lex): lexed
    /// from the spelling on first use.
    pub(crate) fn tokens(&self) -> Option<&[Token]> {
        self.spelling().tokens()
    }

    /// The statements the instruction parses to on its own line in a tree with no named
    /// constants, spans from line 1 (`None` when it does not parse).
    pub(crate) fn stmts(&self) -> Option<Vec<ast::Stmt>> {
        self.spelling().stmts().cloned()
    }

    /// It may declare a named constant (a `const` token), which changes how the lines after it
    /// parse.
    pub(crate) fn names_const(&self) -> bool {
        self.spelling().names_const()
    }

    /// It is in the modelled subset ([`crate::v2::mir::line_modelled`], and one simple statement).
    pub(crate) fn modelled(&self) -> bool {
        self.spelling().modelled_inst()
    }

    /// It holds only `.air`'s whitespace ([`crate::v2::mir::air_whitespace_only`]).
    pub(crate) fn air_whitespace(&self) -> bool {
        self.spelling().air_whitespace()
    }
}

impl fmt::Display for InstForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let jump = |f: &mut fmt::Formatter<'_>, kw: &str, label: &Option<Name>| match label {
            Some(label) => write!(f, "{kw} '{label};"),
            None => write!(f, "{kw};"),
        };
        match self {
            InstForm::Let { name, init: None } => write!(f, "let {name};"),
            InstForm::Let {
                name,
                init: Some(init),
            } => write!(f, "let {name} = {init};"),
            InstForm::Assign { lhs, op, rhs } => write!(f, "{lhs} {} {rhs};", op.as_str()),
            InstForm::Return(target) => write!(f, "return {};", target.as_str()),
            InstForm::Break(label) => jump(f, "break", label),
            InstForm::Continue(label) => jump(f, "continue", label),
            InstForm::Call(call) => write!(f, "{call};"),
            InstForm::Text(t) => f.write_str(t.text()),
        }
    }
}
