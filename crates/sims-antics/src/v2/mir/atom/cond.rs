//! Conditions ([`Cond`]): comparison operators, condition forms, construction and spelling.

use super::*;

/// What a condition is.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(crate) enum CondForm {
    /// `lhs op rhs`, or `!lhs op rhs` when `not`.
    Compare {
        not: bool,
        lhs: Opnd,
        op: COp,
        rhs: Opnd,
    },
    /// `call`, or `!call` when `not`: a primitive's test node.
    Call { not: bool, call: Call },
    /// Any other condition, by its spelling.
    Text(Text),
}

impl Cond {
    fn of(form: CondForm) -> Self {
        Cond(Arc::new(CondData {
            form,
            spelling: OnceLock::new(),
        }))
    }

    /// `lhs op rhs`.
    pub(crate) fn compare(lhs: Opnd, op: COp, rhs: Opnd) -> Self {
        Cond::of(CondForm::Compare {
            not: false,
            lhs,
            op,
            rhs,
        })
    }

    /// The condition spelled `text`, as a [`Text`] atom, as [`Inst::new`] is.
    pub(crate) fn new(text: impl AsRef<str>) -> Self {
        Cond::of(CondForm::Text(Text::new(text.as_ref())))
    }

    /// What the condition is.
    pub(crate) fn form(&self) -> &CondForm {
        &self.0.form
    }

    /// The test node `call`: a plain call is read by its parts, a padded or raw-opcode one
    /// through its spelling.
    pub(crate) fn call(call: Call) -> Self {
        if call.is_plain() {
            Cond::of(CondForm::Call { not: false, call })
        } else {
            Cond::new(call.to_string())
        }
    }

    /// `lhs OP rhs`, `OP` spelled as `.air` spells a comparison operator.
    pub(crate) fn cmp(lhs: impl Into<Opnd>, op: &str, rhs: impl Into<Opnd>) -> Self {
        let op = COp::read(op).unwrap_or_else(|| panic!("not a comparison operator: {op:?}"));
        Cond::compare(lhs.into(), op, rhs.into())
    }

    /// `L == 0` for the condition `L != 0` (spelled so: `L` is whatever precedes ` != 0`).
    pub(crate) fn ne_zero_flipped(&self) -> Option<Cond> {
        if let CondForm::Compare {
            not: false,
            lhs,
            op: COp(CompareOp::Ne),
            rhs: Opnd::Int(0),
        } = &self.0.form
        {
            return Some(Cond::compare(lhs.clone(), COp(CompareOp::Eq), Opnd::Int(0)));
        }
        let lhs = self.text().strip_suffix(" != 0")?;
        Some(Cond::cmp(lhs, "==", Opnd::Int(0)))
    }

    /// The same test node with its exits swapped (`.air` `!c` swaps a node's exits): `c` for
    /// `!c`, else `!c`.
    pub(crate) fn swap_exits(&self) -> Cond {
        match &self.0.form {
            CondForm::Compare {
                not: true,
                lhs,
                op,
                rhs,
            } => Cond::compare(lhs.clone(), *op, rhs.clone()),
            CondForm::Call { not: true, call } => Cond::of(CondForm::Call {
                not: false,
                call: call.clone(),
            }),
            _ => match self.text().strip_prefix('!') {
                Some(inner) => Cond::new(inner),
                None => Cond::negate(self),
            },
        }
    }

    /// `!COND`: the condition behind a `!`.
    pub(crate) fn negate(cond: impl Into<Cond>) -> Self {
        let cond = cond.into();
        match &cond.0.form {
            CondForm::Compare {
                not: false,
                lhs,
                op,
                rhs,
            } => Cond::of(CondForm::Compare {
                not: true,
                lhs: lhs.clone(),
                op: *op,
                rhs: rhs.clone(),
            }),
            CondForm::Call { not: false, call } => Cond::of(CondForm::Call {
                not: true,
                call: call.clone(),
            }),
            _ => {
                let mut text = String::with_capacity(cond.text().len() + 1);
                text.push('!');
                text.push_str(cond.text());
                Cond::new(&text)
            }
        }
    }

    /// The condition with each operand `f` maps replaced, as [`Inst::map_operands`] maps an
    /// instruction's.
    pub(crate) fn map_operands(&self, f: &dyn Fn(&Opnd) -> Option<Opnd>) -> Option<Cond> {
        let form = match &self.0.form {
            CondForm::Compare { not, lhs, op, rhs } => match (f(lhs), f(rhs)) {
                (None, None) => None,
                (l, r) => Some(CondForm::Compare {
                    not: *not,
                    lhs: l.unwrap_or_else(|| lhs.clone()),
                    op: *op,
                    rhs: r.unwrap_or_else(|| rhs.clone()),
                }),
            },
            CondForm::Call { not, call } => {
                call.map(f).map(|call| CondForm::Call { not: *not, call })
            }
            CondForm::Text(_) => return None,
        };
        Some(form.map_or_else(|| self.clone(), Cond::of))
    }

    /// The condition with its identifiers renamed per `map`, as [`Inst::rename`] renames an
    /// instruction's.
    pub(crate) fn rename(&self, map: &BTreeMap<String, String>) -> Cond {
        let typed = match &self.0.form {
            _ if renames_keyword(map) => None,
            CondForm::Call { call, .. }
                if map.contains_key(&*call.name)
                    || call.keyed.iter().any(|(k, _)| map.contains_key(&**k)) =>
            {
                None
            }
            _ => self.map_operands(&|o| o.renamed(map)),
        };
        typed.unwrap_or_else(|| Cond::new(crate::v2::mir::rename_idents(self.text(), map)))
    }

    /// It runs a primitive that formats text, as [`Inst::formats_text`] asks.
    pub(crate) fn formats_text(&self) -> bool {
        self.formats_text_with(true)
    }

    /// [`Cond::formats_text`], counting a Special Effect caption only when `captions`.
    pub(crate) fn formats_text_with(&self, captions: bool) -> bool {
        match &self.0.form {
            CondForm::Compare { lhs, rhs, .. } => {
                lhs.formats_text_with(captions) || rhs.formats_text_with(captions)
            }
            CondForm::Call { call, .. } => call.formats_text_with(captions),
            CondForm::Text(t) => crate::v2::mir::formats_text_with(t.text(), captions),
        }
    }

    /// The `.air` spelling, printed on first use.
    pub(crate) fn text(&self) -> &str {
        self.spelling().text()
    }

    /// The spelling as a [`Text`]: its tokens are read through it, once per spelling.
    fn spelling(&self) -> &Text {
        match &self.0.form {
            CondForm::Text(t) => t,
            form => self.0.spelling.get_or_init(|| Text::new(&form.to_string())),
        }
    }

    /// The condition's tokens, as [`Inst::tokens`] reads an instruction's.
    pub(crate) fn tokens(&self) -> Option<&[Token]> {
        self.spelling().tokens()
    }

    /// The condition it parses to in a tree with no named constants, spans from line 1.
    pub(crate) fn cond(&self) -> Option<ast::Condition> {
        self.spelling().cond().cloned()
    }

    /// It is in the modelled subset ([`crate::v2::mir::line_modelled`], and no `;`, `{` or `}`).
    pub(crate) fn modelled(&self) -> bool {
        self.spelling().modelled_cond()
    }

    /// It holds only `.air`'s whitespace ([`crate::v2::mir::air_whitespace_only`]).
    pub(crate) fn air_whitespace(&self) -> bool {
        self.spelling().air_whitespace()
    }

    /// The primitive call and whether a `!` swaps its exits, for a [`CondForm::Call`].
    pub(crate) fn as_call(&self) -> Option<(bool, &Call)> {
        match &self.0.form {
            CondForm::Call { not, call } => Some((*not, call)),
            CondForm::Text(t) => t.call().map(|(not, call)| (*not, call)),
            _ => None,
        }
    }

    /// Whether the condition is the one token `true`: `while true {` is `.air`'s condition-free
    /// loop, however the MIR holds it.
    pub(crate) fn is_true(&self) -> bool {
        matches!(&self.0.form, CondForm::Text(t)
            if matches!(t.tokens(), Some([t]) if matches!(&t.kind, TokenKind::Ident(w) if w == "true")))
    }
}

impl fmt::Display for CondForm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bang = |not: bool| if not { "!" } else { "" };
        match self {
            CondForm::Compare { not, lhs, op, rhs } => {
                write!(f, "{}{lhs} {} {rhs}", bang(*not), op.as_str())
            }
            CondForm::Call { not, call } => write!(f, "{}{call}", bang(*not)),
            CondForm::Text(t) => f.write_str(t.text()),
        }
    }
}

/// `.air`'s tokens of `text`, without the end marker (`None` when it does not lex).
pub(super) fn lex(text: &str) -> Option<Box<[Token]>> {
    let mut tokens = crate::lexer::tokenize(text).ok()?;
    if tokens.last().is_some_and(|t| t.kind == TokenKind::Eof) {
        tokens.pop();
    }
    Some(tokens.into())
}

pub(crate) fn air_trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\r', '\n'])
}

impl<T: AsRef<str> + ?Sized> From<&T> for Cond {
    fn from(text: &T) -> Self {
        Cond::new(air_trim(text.as_ref()))
    }
}

impl From<String> for Cond {
    fn from(text: String) -> Self {
        Cond::new(air_trim(&text))
    }
}

impl From<Call> for Cond {
    fn from(call: Call) -> Self {
        Cond::call(call)
    }
}

impl From<&Call> for Cond {
    fn from(call: &Call) -> Self {
        Cond::call(call.clone())
    }
}

impl From<&Cond> for Cond {
    fn from(cond: &Cond) -> Self {
        cond.clone()
    }
}
