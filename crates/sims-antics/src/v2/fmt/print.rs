//! The printer: separators between tokens, line breaks, comments and raw bodies.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sep {
    None,
    Space,
    Newline,
    /// A newline if the source had one here, otherwise a space.
    Preserve,
}

pub(super) struct Printer<'a> {
    toks: &'a [Tok],
    trailing: &'a [Comment],
    a: Analysis,
    out: String,
    /// Open indenting frames.
    indent: usize,
    at_line_start: bool,
    /// The last emitted item opened an indenting frame (no blank line may follow).
    after_opener: bool,
    /// The layout [`format_v2_source`] writes (not [`format_v2_source_expanded`]'s).
    compact: bool,
    /// The line being written holds code.
    line_has_code: bool,
    /// An own-line `// antics-lint: allow(..)` was written, and no code since.
    directive_pending: bool,
    /// The line being written is the one such a directive covers (its first code line).
    line_under_directive: bool,
}

impl<'a> Printer<'a> {
    pub(super) fn new(s: &'a Scanned, unsafe_openers: &BTreeSet<usize>, compact: bool) -> Self {
        Self {
            compact,
            toks: &s.tokens,
            trailing: &s.trailing,
            a: analyze(&s.tokens, unsafe_openers, compact),
            out: String::new(),
            indent: 0,
            at_line_start: true,
            after_opener: false,
            line_has_code: false,
            directive_pending: false,
            line_under_directive: false,
        }
    }

    fn text(&self, i: usize) -> &str {
        &self.toks[i].text
    }

    fn frame(&self, i: usize) -> Option<Frame> {
        self.a.frame[i]
    }

    fn is_opener(&self, i: usize) -> bool {
        self.toks[i].class == Class::Punct
            && matches!(self.text(i), "{" | "(" | "[" | "#[")
            && self.a.partner[i].is_some()
    }

    fn is_closer(&self, i: usize) -> bool {
        self.toks[i].class == Class::Punct
            && matches!(self.text(i), "}" | ")" | "]")
            && self.a.partner[i].is_some()
    }

    /// Frame enclosing token `i` (not counting `i` itself if it is an opener).
    fn inner_frame(&self, i: usize) -> Option<Frame> {
        self.a.enclosing[i].and_then(|o| self.a.frame[o])
    }

    fn newline(&mut self, blank: bool) {
        while self.out.ends_with(' ') {
            self.out.pop();
        }
        if self.out.is_empty() {
            self.at_line_start = true;
            return;
        }
        if !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        if blank && !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
        self.at_line_start = true;
        self.line_has_code = false;
    }

    /// Notes that code is about to be written on the current line.
    fn mark_code(&mut self) {
        if !self.line_has_code {
            self.line_has_code = true;
            self.line_under_directive = std::mem::take(&mut self.directive_pending);
        }
    }

    fn write(&mut self, s: &str) {
        if self.at_line_start {
            for _ in 0..self.indent {
                self.out.push_str("    ");
            }
            self.at_line_start = false;
        }
        self.out.push_str(s);
        self.after_opener = false;
    }

    fn space(&mut self) {
        if !self.at_line_start && !self.out.ends_with(' ') {
            self.out.push(' ');
        }
    }

    /// Separator required between tokens `i - 1` and `i` by the layout rules.
    fn sep(&self, i: usize) -> Sep {
        let p = i - 1;
        let pt = self.text(p);
        let nt = self.text(i);
        let p_punct = self.toks[p].class == Class::Punct;
        let n_punct = self.toks[i].class == Class::Punct;

        // Raw blocks are whole statements.
        if self.toks[p].class == Class::Raw {
            return Sep::Newline;
        }
        // A tree's `dead_nodes { .. }` footer starts its line, after a tail value too.
        if self.a.dead_footer[i] {
            return Sep::Newline;
        }

        // Inline expression braces: `{ a }`.
        if p_punct
            && pt == "{"
            && matches!(
                self.frame(p),
                Some(Frame::InlineBlock | Frame::InlineUnsafe | Frame::LineBlock)
            )
        {
            return Sep::Space;
        }
        if n_punct
            && nt == "}"
            && matches!(
                self.frame(i),
                Some(Frame::InlineBlock | Frame::InlineUnsafe | Frame::LineBlock)
            )
        {
            return Sep::Space;
        }
        if p_punct && pt == "}" && self.frame(p) == Some(Frame::InlineBlock) {
            return if n_punct && matches!(nt, ";" | "," | ")" | "]" | "." | "?") {
                Sep::None
            } else {
                Sep::Space
            };
        }
        if p_punct
            && pt == "}"
            && matches!(self.frame(p), Some(Frame::InlineUnsafe | Frame::ExprBlock))
            && n_punct
            && matches!(nt, "(" | "[")
            && self.frame(i) != Some(Frame::BrokenGroup)
        {
            return Sep::None;
        }
        // Block braces.
        if p_punct && pt == "{" && matches!(self.frame(p), Some(Frame::Block | Frame::ExprBlock)) {
            return if self.a.partner[p] == Some(i) {
                Sep::None
            } else {
                Sep::Newline
            };
        }
        if n_punct && nt == "}" && matches!(self.frame(i), Some(Frame::Block | Frame::ExprBlock)) {
            return Sep::Newline;
        }
        // Broken groups.
        if self.is_opener(p) && self.frame(p) == Some(Frame::BrokenGroup) {
            return Sep::Newline;
        }
        if self.is_closer(i) && self.frame(i) == Some(Frame::BrokenGroup) {
            return Sep::Newline;
        }
        if p_punct && pt == "}" && matches!(self.frame(p), Some(Frame::Block | Frame::LineBlock)) {
            if self.toks[i].class == Class::Ident && nt == "else" {
                return Sep::Space;
            }
            if n_punct && matches!(nt, ";" | "," | ")" | "]" | "." | "?") {
                return Sep::None;
            }
            return Sep::Newline;
        }
        if p_punct && pt == ";" {
            return match self.inner_frame(p) {
                None | Some(Frame::Block) => Sep::Newline,
                _ => Sep::Space,
            };
        }
        // `dead_nodes` entries: `op 0x0002(..)`, and both branches on the entry's line.
        if self.a.dead_entry[p] && p_punct && pt == "," {
            return Sep::Space;
        }
        if self.a.dead_entry[i] && n_punct && nt == "(" && self.toks[p].class == Class::Number {
            return Sep::None;
        }
        if p_punct && pt == "," {
            return match self.inner_frame(p) {
                Some(Frame::Block | Frame::BrokenGroup) => Sep::Newline,
                _ => Sep::Space,
            };
        }
        if self.toks[i].class == Class::Raw {
            return Sep::Newline;
        }
        if self.a.attr_close[p] {
            return if self.ends_item_attrs(i) {
                Sep::Newline
            } else {
                Sep::Preserve
            };
        }
        // Use-import braces.
        if (self.frame(i) == Some(Frame::UseBrace) || self.frame(p) == Some(Frame::UseBrace))
            && ((self.is_opener(p) && self.frame(p) == Some(Frame::UseBrace))
                || (self.is_closer(i) && self.frame(i) == Some(Frame::UseBrace))
                || (self.is_opener(i) && self.frame(i) == Some(Frame::UseBrace)))
        {
            return Sep::None;
        }
        // Closures `|event|`.
        if self.a.closure_open[i] {
            return if self.toks[p].text == "(" {
                Sep::None
            } else {
                Sep::Space
            };
        }
        if self.a.closure_open[p] || self.a.closure_close[i] {
            return Sep::None;
        }
        if self.a.closure_close[p] {
            return Sep::Space;
        }
        // Generics.
        if self.a.generic_open[i] || self.a.generic_open[p] || self.a.generic_close[i] {
            return Sep::None;
        }
        // Attributes.
        if self.a.attr_at[p] {
            return Sep::None;
        }
        // Macro bang `panic!()`.
        if n_punct
            && nt == "!"
            && self.toks[p].class == Class::Ident
            && !is_space_keyword(pt)
            && self
                .toks
                .get(i + 1)
                .is_some_and(|t| t.class == Class::Punct && t.text == "(")
        {
            return Sep::None;
        }
        // Tight punctuation.
        if n_punct && matches!(nt, "," | ";" | "." | "?" | ":" | "::" | ".." | "..=") {
            return Sep::None;
        }
        if n_punct && matches!(nt, ")" | "]") {
            return Sep::None;
        }
        if p_punct && matches!(pt, "(" | "[" | "." | "::" | ".." | "..=") {
            return Sep::None;
        }
        if p_punct && (self.a.unary[p] || self.a.sign_op[p]) {
            return Sep::None;
        }
        if n_punct
            && nt == "("
            && pt == "let"
            && self.a.partner[i]
                .is_some_and(|close| self.toks.get(close + 1).is_some_and(|t| t.text == "="))
        {
            return Sep::Space;
        }
        if n_punct && matches!(nt, "(" | "[") {
            let tight = match self.toks[p].class {
                Class::Ident => !is_space_keyword(pt),
                Class::Number => nt == "[",
                Class::Punct => matches!(pt, ")" | "]" | "?") || self.a.generic_close[p],
                _ => false,
            };
            return if tight { Sep::None } else { Sep::Space };
        }
        Sep::Space
    }

    /// Whether an attribute closing just before `i` is the last before a `fn` (or `pub fn`) at `i`
    /// that has a body: it ends its line, as an item's attributes do (a declaration's
    /// `#[id(..)] fn f();` keeps its one line).
    fn ends_item_attrs(&self, i: usize) -> bool {
        let word = |k: usize, w: &str| {
            self.toks
                .get(k)
                .is_some_and(|t| t.class == Class::Ident && t.text == w)
        };
        let at_fn = if word(i, "pub") { i + 1 } else { i };
        if !self.compact || !word(at_fn, "fn") {
            return false;
        }
        let mut k = at_fn + 1;
        while let Some(t) = self.toks.get(k) {
            if t.class == Class::Punct {
                match t.text.as_str() {
                    "{" => return true,
                    ";" | "}" => return false,
                    "(" | "[" | "#[" => {
                        let Some(c) = self.a.partner[k] else {
                            return false;
                        };
                        k = c;
                    }
                    _ => {}
                }
            }
            k += 1;
        }
        false
    }

    /// Whether the one-line block (`unsafe { stmt; }`, `pat => { stmt; }`) opening at `o` (the separator before
    /// it already written) ends its line within [`MAX_WIDTH`], counting the tokens that
    /// follow its `}` on the line (`,`, `;`, `)`).
    fn line_block_fits(&self, o: usize) -> bool {
        let Some(c) = self.a.partner[o] else {
            return false;
        };
        let line = self.out.rsplit('\n').next().unwrap_or("");
        let mut width = if self.at_line_start {
            self.indent * 4
        } else {
            line.chars().count()
        };
        width += self.toks[o].text.chars().count();
        let mut k = o + 1;
        while let Some(t) = self.toks.get(k) {
            let sep = self.sep(k);
            if k > c && (sep != Sep::None || !t.leading.is_empty()) {
                break;
            }
            match sep {
                Sep::None => {}
                Sep::Space => width += 1,
                Sep::Newline | Sep::Preserve => return false,
            }
            width += t.text.chars().count();
            k += 1;
        }
        width <= MAX_WIDTH
    }

    /// Whether the `let` at `i`, after its binding attributes on the line being written
    /// (`#[temp(k)]`, `#[slot(k)]`, `#[stack_obj]`), joins their line in the compact layout:
    /// the first line of the `let` fits there within [`MAX_WIDTH`] (a trailing line comment
    /// not counted), with no other comment in it, and no own-line `antics-lint:` directive
    /// covers the attributes' line (on one line it would cover the `let` too). Otherwise the
    /// `let` keeps the line the source gave it. The width and the directive depend only on the
    /// lines above and on the `let`'s own tokens, which no choice here changes, so a second
    /// pass makes the same choice.
    fn joins_let_attrs(&self, i: usize) -> bool {
        let tok = &self.toks[i];
        if !self.compact
            || i == 0
            || !self.a.attr_close[i - 1]
            || tok.class != Class::Ident
            || tok.text != "let"
        {
            return false;
        }
        // The attributes before `let`, back to the line's start: all binding attributes.
        let mut k = i;
        while k > 0 && self.a.attr_close[k - 1] {
            let Some(o) = self.a.partner[k - 1] else {
                return false;
            };
            let binding = self.toks.get(o + 1).is_some_and(|t| {
                t.class == Class::Ident && matches!(t.text.as_str(), "temp" | "slot" | "stack_obj")
            });
            if !binding || (o + 1..k).any(|j| !self.toks[j].leading.is_empty()) {
                return false;
            }
            k = o;
            if !self.toks[k].leading.is_empty() || self.toks[k].newlines_before > 0 {
                break;
            }
        }
        if k == 0 || self.sep(k) != Sep::Newline || self.under_lint_directive() {
            return false;
        }
        let line = self.out.rsplit('\n').next().unwrap_or("");
        let mut width = line.chars().count() + 1 + tok.text.chars().count();
        let mut j = i + 1;
        while let Some(t) = self.toks.get(j) {
            if let Some(c) = t.leading.first() {
                // A directive at the end of the `let`'s line would cover the attribute too.
                if c.newlines_before == 0 && c.is_line && is_allow_directive(&c.text) {
                    return false;
                }
                if c.newlines_before > 0 || c.is_line {
                    break;
                }
                return false;
            }
            match self.sep(j) {
                Sep::None => {}
                Sep::Space => width += 1,
                Sep::Newline => break,
                Sep::Preserve if t.newlines_before > 0 => break,
                Sep::Preserve => width += 1,
            }
            if t.class == Class::Raw {
                return false;
            }
            width += t.text.chars().count();
            j += 1;
        }
        width <= MAX_WIDTH
    }

    /// Whether the line being written is the one an own-line `// antics-lint: allow(..)`
    /// directive above it covers (the next line holding code, past comment-only lines, as
    /// the linter finds it). A one-line block there would put its statement under the
    /// directive, so it keeps its lines.
    fn under_lint_directive(&self) -> bool {
        self.line_under_directive
    }

    pub(super) fn print(mut self) -> String {
        let n = self.toks.len();
        for i in 0..n {
            let tsep = if i == 0 { Sep::Newline } else { self.sep(i) };
            let forced_blank = self.a.forced_blank[i];
            let closer = self.is_closer(i);
            let mut tok_newlines = self.toks[i].newlines_before;
            let mut leading = self.toks[i].leading.clone();
            // No blank line parts an item's attributes from its `fn`, comments or not.
            let glued = i > 0 && self.a.attr_close[i - 1] && self.ends_item_attrs(i);
            if glued {
                tok_newlines = tok_newlines.min(1);
                for c in &mut leading {
                    c.newlines_before = c.newlines_before.min(1);
                }
            }
            let emitted_comment =
                self.emit_comments(&leading, forced_blank && tsep == Sep::Newline && !glued);

            // Dedent before an indenting closer.
            if closer && self.frame(i).is_some_and(Frame::indents) {
                self.indent = self.indent.saturating_sub(1);
            }

            // A `let`'s `#[temp(k)]` (or `#[slot(k)]`, `#[stack_obj]`) shares its line.
            let tsep = if tsep == Sep::Preserve
                && tok_newlines > 0
                && emitted_comment.is_none()
                && self.joins_let_attrs(i)
            {
                Sep::Space
            } else {
                tsep
            };
            match emitted_comment {
                Some(last_is_line) => {
                    if last_is_line || tok_newlines > 0 || tsep == Sep::Newline {
                        let blank = tok_newlines >= 2 && !closer && !self.after_opener;
                        self.newline(blank);
                    } else if tsep != Sep::None || !matches!(self.text(i), ")" | "]" | "," | ";") {
                        self.space();
                    }
                }
                None => match tsep {
                    Sep::None => {}
                    Sep::Space => self.space(),
                    Sep::Preserve => {
                        if tok_newlines > 0 {
                            self.newline(false);
                        } else {
                            self.space();
                        }
                    }
                    Sep::Newline => {
                        let blank = i > 0
                            && (forced_blank || tok_newlines >= 2)
                            && !closer
                            && !self.after_opener
                            && !glued;
                        self.newline(blank);
                    }
                },
            }

            if self.frame(i) == Some(Frame::LineBlock)
                && self.is_opener(i)
                && (!self.line_block_fits(i) || self.under_lint_directive())
            {
                let c = self.a.partner[i].expect("an opener");
                self.a.frame[i] = Some(Frame::Block);
                self.a.frame[c] = Some(Frame::Block);
            }
            self.mark_code();
            if self.toks[i].class == Class::Raw {
                self.write_raw(i);
            } else {
                let t = self.toks[i].text.clone();
                self.write(&t);
            }

            if self.is_opener(i) && self.frame(i).is_some_and(Frame::indents) {
                self.indent += 1;
                self.after_opener = true;
            }
        }
        let trailing = self.trailing.to_vec();
        if !trailing.is_empty() {
            self.emit_comments(&trailing, false);
        }
        self.newline(false);
        if self.out.is_empty() {
            return String::new();
        }
        while self.out.ends_with("\n\n") {
            self.out.pop();
        }
        self.out
    }

    /// Emits comments preceding a token; returns `Some(last_is_line)` if any were written.
    fn emit_comments(&mut self, comments: &[Comment], forced_blank: bool) -> Option<bool> {
        let mut last_is_line = None;
        let mut first_own_line = true;
        for c in comments {
            let trailing = c.newlines_before == 0 && !self.at_line_start && !self.out.is_empty();
            let trailing = trailing && last_is_line != Some(true);
            if trailing {
                if !(self.out.ends_with('(') || self.out.ends_with('[')) {
                    self.space();
                }
                self.write(&c.text);
            } else if last_is_line == Some(false) && c.newlines_before == 0 {
                // Block comment followed by another comment on the same line.
                self.space();
                self.write(&c.text);
            } else {
                let blank = !self.out.is_empty()
                    && !self.after_opener
                    && (c.newlines_before >= 2 || (first_own_line && forced_blank));
                self.newline(blank);
                self.write(&c.text);
                first_own_line = false;
            }
            last_is_line = Some(c.is_line);
            if c.is_line {
                if !self.line_has_code && is_allow_directive(&c.text) {
                    self.directive_pending = true;
                }
                self.newline(false);
            }
        }
        last_is_line
    }

    fn write_raw(&mut self, i: usize) {
        let body = self.toks[i].text.clone();
        let prefix = self.toks[i].raw_prefix.clone();
        self.write("raw");
        // Comments between `raw` and `{`; a line comment puts `{` on the next line.
        for (text, is_line) in &prefix {
            if !self.at_line_start {
                self.write(" ");
            }
            self.write(text);
            if *is_line {
                self.newline(false);
            }
        }
        if !self.at_line_start {
            self.write(" ");
        }
        self.write("{");
        if !body.contains('\n') {
            let t = body.trim();
            if t.is_empty() {
                self.write("}");
            } else {
                self.write(" ");
                self.write(t);
                self.write(" }");
            }
            return;
        }
        let lines: Vec<&str> = body.lines().map(str::trim_end).collect();
        // The first line follows `{` directly; the others keep their relative indentation.
        // Indentation is counted in characters: it may hold any Unicode whitespace.
        let indent_of = |l: &str| l.chars().take_while(|c| c.is_whitespace()).count();
        let min_indent = lines
            .iter()
            .skip(1)
            .filter(|l| !l.trim().is_empty())
            .map(|l| indent_of(l))
            .min()
            .unwrap_or(0);
        let mut rendered: Vec<String> = Vec::new();
        for (k, line) in lines.iter().enumerate() {
            if line.trim().is_empty() {
                rendered.push(String::new());
            } else if k == 0 {
                rendered.push(line.trim().to_owned());
            } else {
                let kept: String = line
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .skip(min_indent)
                    .collect();
                rendered.push(format!("{kept}{}", line.trim_start()));
            }
        }
        // Drop leading/trailing empty lines and collapse runs of empty lines.
        while rendered.first().is_some_and(String::is_empty) {
            rendered.remove(0);
        }
        while rendered.last().is_some_and(String::is_empty) {
            rendered.pop();
        }
        self.indent += 1;
        let mut prev_empty = false;
        for line in rendered {
            if line.is_empty() {
                if !prev_empty {
                    self.newline(true);
                }
                prev_empty = true;
                continue;
            }
            prev_empty = false;
            self.newline(false);
            self.write(&line);
        }
        self.indent -= 1;
        self.newline(false);
        self.write("}");
    }
}
