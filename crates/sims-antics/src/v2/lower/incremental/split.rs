//! Splitting the source of a single object into its members.

use super::*;

/// Fast byte-level scanner splitting a single-object file into `(preamble, object_header,
/// members)` without lexing or parsing unchanged tree bodies.
#[derive(Clone)]
struct Scanner<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    line: usize,
    col: usize,
}

impl<'a> Scanner<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
            line: 1,
            col: 1,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let b = self.peek()?;
        self.pos += 1;
        if b == b'\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(b)
    }

    fn skip_ws_and_comments(&mut self) -> bool {
        loop {
            while let Some(b) = self.peek() {
                if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                    self.bump();
                } else {
                    break;
                }
            }
            if self.bytes[self.pos..].starts_with(b"//") {
                while let Some(b) = self.bump() {
                    if b == b'\n' {
                        break;
                    }
                }
                continue;
            }
            if self.bytes[self.pos..].starts_with(b"/*") {
                self.bump();
                self.bump();
                let mut depth = 1usize;
                while depth > 0 {
                    if self.bytes[self.pos..].starts_with(b"/*") {
                        self.bump();
                        self.bump();
                        depth += 1;
                    } else if self.bytes[self.pos..].starts_with(b"*/") {
                        self.bump();
                        self.bump();
                        depth -= 1;
                    } else if self.bump().is_none() {
                        return false;
                    }
                }
                continue;
            }
            break;
        }
        true
    }

    fn skip_string(&mut self) -> bool {
        if self.bump() != Some(b'"') {
            return false;
        }
        while let Some(b) = self.bump() {
            if b == b'\\' {
                if self.bump().is_none() {
                    return false;
                }
            } else if b == b'"' {
                return true;
            }
        }
        false
    }

    /// Skips a `raw { ... }` block using `.air` comment/string rules (matching `v2/lexer.rs`).
    fn skip_raw_block(&mut self) -> bool {
        if self.bump() != Some(b'{') {
            return false;
        }
        let mut depth = 1usize;
        while depth > 0 {
            let Some(b) = self.peek() else {
                return false;
            };
            if b == b'"' {
                if !self.skip_string() {
                    return false;
                }
                continue;
            }
            if b == b'#' || self.bytes[self.pos..].starts_with(b"//") {
                while let Some(c) = self.bump() {
                    if c == b'\n' {
                        break;
                    }
                }
                continue;
            }
            if self.bytes[self.pos..].starts_with(b"/*") {
                self.bump();
                self.bump();
                while !self.bytes[self.pos..].starts_with(b"*/") {
                    if self.bump().is_none() {
                        return false;
                    }
                }
                self.bump();
                self.bump();
                continue;
            }
            self.bump();
            if b == b'{' {
                depth += 1;
            } else if b == b'}' {
                depth -= 1;
            }
        }
        true
    }

    fn read_ident(&mut self) -> Option<&'a str> {
        let start = self.pos;
        let first = self.peek()?;
        if !(first.is_ascii_alphabetic() || first == b'_') {
            return None;
        }
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b == b'_' {
                self.bump();
            } else {
                break;
            }
        }
        Some(&self.src[start..self.pos])
    }

    /// Skips a balanced `[...]`, `(...)`, or `{...}` group starting at its opening delimiter.
    fn skip_balanced(&mut self, open: u8, close: u8) -> bool {
        if self.bump() != Some(open) {
            return false;
        }
        let mut depth = 1usize;
        while depth > 0 {
            if !self.skip_ws_and_comments() {
                return false;
            }
            let Some(b) = self.peek() else {
                return false;
            };
            if b == b'"' {
                if !self.skip_string() {
                    return false;
                }
                continue;
            }
            if b == b'\'' {
                // Label `'ident` (not a char literal).
                self.bump();
                while let Some(c) = self.peek() {
                    if c.is_ascii_alphanumeric() || c == b'_' {
                        self.bump();
                    } else {
                        break;
                    }
                }
                continue;
            }
            if b.is_ascii_alphabetic() || b == b'_' {
                if let Some(ident) = self.read_ident()
                    && ident == "raw"
                {
                    let saved = (self.pos, self.line, self.col);
                    if self.skip_ws_and_comments() && self.peek() == Some(b'{') {
                        if !self.skip_raw_block() {
                            return false;
                        }
                        continue;
                    }
                    (self.pos, self.line, self.col) = saved;
                }
                continue;
            }
            self.bump();
            if b == open {
                depth += 1;
            } else if b == close {
                depth -= 1;
            }
        }
        true
    }
}

/// Skips one top-level item at its keyword: up to its terminating `;` or `{ ... }` at depth 0.
/// `use std::engine::{A, B};` has a braced group followed by `;`, so `use` and `const` items
/// always end at `;`.
fn skip_item(sc: &mut Scanner<'_>, kw: &str) -> Option<()> {
    let ends_at_semi_only = kw == "use" || kw == "const";
    loop {
        if !sc.skip_ws_and_comments() {
            return None;
        }
        match sc.peek()? {
            b';' => {
                sc.bump();
                return Some(());
            }
            b'{' => {
                if !sc.skip_balanced(b'{', b'}') {
                    return None;
                }
                if !ends_at_semi_only {
                    return Some(());
                }
            }
            b'(' => {
                if !sc.skip_balanced(b'(', b')') {
                    return None;
                }
            }
            b'[' => {
                if !sc.skip_balanced(b'[', b']') {
                    return None;
                }
            }
            b'"' => {
                if !sc.skip_string() {
                    return None;
                }
            }
            _ => {
                sc.bump();
            }
        }
    }
}

/// Skips the attributes leading a top-level item; `Some(true)` when there were any.
fn skip_item_attrs(sc: &mut Scanner<'_>) -> Option<bool> {
    let mut has_attrs = false;
    while sc.bytes[sc.pos..].starts_with(b"#[") {
        has_attrs = true;
        sc.bump();
        if !sc.skip_balanced(b'[', b']') || !sc.skip_ws_and_comments() {
            return None;
        }
    }
    Some(has_attrs)
}

/// Splits a single-object file: `struct Name { .. }`, its `impl Object for Name { .. }` (and
/// any other trait impl) and, last, its inherent `impl Name { .. }` (its attributes are header
/// text). The preamble is the text
/// before the struct; the header runs from the struct to the inherent impl's `{` (so a trial
/// that edits a field, a catalog const, a trait header or a hook's attributes or signature
/// builds in full), with the lifecycle hooks of its `impl Object for` block sliced out (a trial
/// that edits only their bodies relowers them), and the members are the inherent impl's.
pub(super) fn split_single_object(source: &str) -> Option<SplitObject<'_>> {
    let mut sc = Scanner::new(source);
    // Walk top-level items until the `struct`.
    let (obj_start, ty) = loop {
        if !sc.skip_ws_and_comments() {
            return None;
        }
        sc.peek()?;
        let item_start = sc.pos;
        skip_item_attrs(&mut sc)?;
        let kw = sc.read_ident()?;
        if kw == "struct" {
            if !sc.skip_ws_and_comments() {
                return None;
            }
            let ty = sc.read_ident()?;
            skip_item(&mut sc, kw)?;
            break (item_start, ty);
        }
        if kw == "impl" || kw == "trait" {
            return None;
        }
        skip_item(&mut sc, kw)?;
    };
    // The trait impls, up to the inherent `impl Name {`.
    let mut hooks: Option<Vec<SplitHook<'_>>> = None;
    let mut object_impl_seen = false;
    loop {
        if !sc.skip_ws_and_comments() {
            return None;
        }
        // Attributes (an interaction table of library trees) may lead the inherent impl
        // alone: they are header text, so a trial that edits them builds in full.
        let has_attrs = skip_item_attrs(&mut sc)?;
        if sc.read_ident()? != "impl" || !sc.skip_ws_and_comments() {
            return None;
        }
        let first = sc.read_ident()?;
        if !sc.skip_ws_and_comments() {
            return None;
        }
        if first == ty && sc.peek() == Some(b'{') {
            break;
        }
        if has_attrs
            || sc.read_ident() != Some("for")
            || !sc.skip_ws_and_comments()
            || sc.read_ident() != Some(ty)
            || !sc.skip_ws_and_comments()
            || sc.peek() != Some(b'{')
        {
            return None;
        }
        if first == "Object" && !object_impl_seen {
            object_impl_seen = true;
            // Its lifecycle hooks, when the block scans as consts and hooks alone.
            let mut probe = sc.clone();
            if let Some(found) = scan_lifecycle_hooks(&mut probe, obj_start) {
                hooks = Some(found);
                sc = probe;
                continue;
            }
        }
        if !sc.skip_balanced(b'{', b'}') {
            return None;
        }
    }
    let body_open = sc.pos;
    sc.bump(); // consume `{`

    let mut members = Vec::new();
    loop {
        if !sc.skip_ws_and_comments() {
            return None;
        }
        if sc.peek()? == b'}' {
            sc.bump();
            break;
        }
        let m_start = sc.pos;
        let start_line = sc.line;
        let start_col = sc.col;

        // Scan leading attributes, noting whether `#[bhav...]` or `#[bcon...]` appears.
        let mut has_bhav_attr = false;
        let mut has_bcon_attr = false;
        while sc.bytes[sc.pos..].starts_with(b"#[") {
            let attr_start = sc.pos;
            sc.bump();
            if !sc.skip_balanced(b'[', b']') {
                return None;
            }
            let attr_text = &source[attr_start + 2..sc.pos.saturating_sub(1)].trim_start();
            if attr_text.starts_with("bhav")
                && attr_text
                    .as_bytes()
                    .get(4)
                    .is_none_or(|&b| !(b.is_ascii_alphanumeric() || b == b'_'))
            {
                has_bhav_attr = true;
            }
            if attr_text.starts_with("bcon")
                && attr_text
                    .as_bytes()
                    .get(4)
                    .is_none_or(|&b| !(b.is_ascii_alphanumeric() || b == b'_'))
            {
                has_bcon_attr = true;
            }
            if !sc.skip_ws_and_comments() {
                return None;
            }
        }

        let kw1 = sc.read_ident()?;
        let is_pub = kw1 == "pub";
        let kw = if is_pub {
            if !sc.skip_ws_and_comments() {
                return None;
            }
            sc.read_ident()?
        } else {
            kw1
        };

        let is_extern_mod = if kw == "extern" && !has_bcon_attr {
            let saved = (sc.pos, sc.line, sc.col);
            let mut ok = sc.skip_ws_and_comments();
            if ok && sc.peek() == Some(b'"') {
                ok = sc.skip_string() && sc.skip_ws_and_comments();
            }
            ok = ok && sc.read_ident() == Some("mod");
            (sc.pos, sc.line, sc.col) = saved;
            ok
        } else {
            false
        };
        // A `pub` tree is one another object may run by name, which only a pack build's
        // visibility check reads: its bytes are a private tree's.
        let is_standalone_bhav = has_bhav_attr && kw == "fn";

        // Scan forward to member terminator: `;` or matching `{ ... }` at depth 0.
        let mut sig_end: Option<usize> = None;
        loop {
            if !sc.skip_ws_and_comments() {
                return None;
            }
            let b = sc.peek()?;
            match b {
                b';' => {
                    sc.bump();
                    break;
                }
                b'{' => {
                    if is_standalone_bhav && sig_end.is_none() {
                        sig_end = Some(sc.pos - m_start);
                    }
                    if !sc.skip_balanced(b'{', b'}') {
                        return None;
                    }
                    // Handle optional `dead_nodes { ... }` footer after a standalone `#[bhav] fn`
                    // or `impl` block (actually `dead_nodes` is inside `#[bhav]` fn after `}`!).
                    let saved = (sc.pos, sc.line, sc.col);
                    if sc.skip_ws_and_comments()
                        && sc.read_ident() == Some("dead_nodes")
                        && sc.skip_ws_and_comments()
                        && sc.peek() == Some(b'{')
                    {
                        if !sc.skip_balanced(b'{', b'}') {
                            return None;
                        }
                    } else {
                        (sc.pos, sc.line, sc.col) = saved;
                    }
                    // Handle optional trailing `;` after `const ... = { ... };` (not typical in
                    // object members, but safe).
                    let saved2 = (sc.pos, sc.line, sc.col);
                    if sc.skip_ws_and_comments() && sc.peek() == Some(b';') {
                        sc.bump();
                    } else {
                        (sc.pos, sc.line, sc.col) = saved2;
                    }
                    break;
                }
                b'(' => {
                    if !sc.skip_balanced(b'(', b')') {
                        return None;
                    }
                }
                b'[' => {
                    if !sc.skip_balanced(b'[', b']') {
                        return None;
                    }
                }
                b'"' => {
                    if !sc.skip_string() {
                        return None;
                    }
                }
                _ => {
                    sc.bump();
                }
            }
        }
        let kind = if is_standalone_bhav {
            let sig_end = sig_end?;
            SplitMemberKind::StandaloneBhav { sig_end }
        } else if is_extern_mod {
            SplitMemberKind::ExternMod
        } else {
            SplitMemberKind::Other
        };
        members.push(SplitMember {
            slice: &source[m_start..sc.pos],
            start_line,
            start_col,
            kind,
        });
    }

    // Must have no trailing items after the inherent impl.
    if !sc.skip_ws_and_comments() || sc.peek().is_some() {
        return None;
    }

    Some(SplitObject {
        preamble: &source[..obj_start],
        object_header: &source[obj_start..body_open],
        hooks,
        members,
    })
}

/// The lifecycle hooks of the `impl Object for Name { .. }` block whose `{` `sc` is at, each
/// from its attributes through its body's `}` (with offsets into the header that starts at
/// `header_start`), consuming the block; `None` when the block holds anything but associated
/// consts and the five hooks.
fn scan_lifecycle_hooks<'a>(
    sc: &mut Scanner<'a>,
    header_start: usize,
) -> Option<Vec<SplitHook<'a>>> {
    sc.bump(); // `{`
    let mut hooks = Vec::new();
    loop {
        if !sc.skip_ws_and_comments() {
            return None;
        }
        if sc.peek()? == b'}' {
            sc.bump();
            return Some(hooks);
        }
        let start = sc.pos;
        let (start_line, start_col) = (sc.line, sc.col);
        skip_item_attrs(sc)?;
        match sc.read_ident()? {
            "const" => skip_item(sc, "const")?,
            "fn" => {
                if !sc.skip_ws_and_comments() {
                    return None;
                }
                let name = sc.read_ident()?;
                if !matches!(name, "init" | "run" | "load" | "reset" | "cleanup") {
                    return None;
                }
                // The signature, up to the body's `{`.
                loop {
                    if !sc.skip_ws_and_comments() {
                        return None;
                    }
                    match sc.peek()? {
                        b'{' => break,
                        b'(' => {
                            if !sc.skip_balanced(b'(', b')') {
                                return None;
                            }
                        }
                        b'[' => {
                            if !sc.skip_balanced(b'[', b']') {
                                return None;
                            }
                        }
                        b';' | b'}' | b'"' => return None,
                        _ => {
                            sc.bump();
                        }
                    }
                }
                let sig_end = sc.pos - start;
                if !sc.skip_balanced(b'{', b'}') {
                    return None;
                }
                hooks.push(SplitHook {
                    name,
                    offset: start - header_start,
                    slice: &sc.src[start..sc.pos],
                    start_line,
                    start_col,
                    sig_end,
                });
            }
            _ => return None,
        }
    }
}
