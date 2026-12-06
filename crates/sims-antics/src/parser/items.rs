//! Module items: `bcon`, `str` tables, trees and constants.

use super::*;

impl Parser {
    pub(super) fn parse_module(&mut self) -> Result<Module> {
        let mut items = Vec::new();
        while self.peek().kind != TokenKind::Eof {
            let (kw, span) =
                self.expect_ident("top-level keyword ('tree', 'interaction', 'bcon', 'str')")?;
            match kw.as_str() {
                "tree" => items.push(Item::Tree(self.parse_tree(span, false)?)),
                "interaction" => items.push(Item::Tree(self.parse_tree(span, true)?)),
                "bcon" => items.push(Item::Bcon(self.parse_bcon(span)?)),
                "str" => items.push(Item::Str(self.parse_str_table(span)?)),
                other => {
                    return Err(Error::at(
                        span,
                        format!("unknown top-level declaration '{other}'"),
                    ));
                }
            }
        }
        Ok(Module { items })
    }

    fn parse_bcon(&mut self, span: Span) -> Result<BconDecl> {
        let id = self.expect_u16("BCON chunk id")?;
        let label = if let TokenKind::Str(s) = &self.peek().kind {
            let s = s.clone();
            self.bump();
            s
        } else {
            format!("BCON_{id}")
        };
        let mut flags = 0u8;
        if self.eat(&TokenKind::LParen) {
            while !self.eat(&TokenKind::RParen) {
                let (key, kspan) = self.expect_ident("BCON header key")?;
                self.expect(&TokenKind::Colon, "':'")?;
                match key.as_str() {
                    "flags" => flags = self.expect_u8("BCON flags")?,
                    other => {
                        return Err(Error::at(kspan, format!("unknown BCON option '{other}'")));
                    }
                }
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RParen, "')'")?;
                    break;
                }
            }
        }
        let mut values = Vec::new();
        let mut entry_names = Vec::new();
        if self.eat(&TokenKind::LBrace) {
            while !self.eat(&TokenKind::RBrace) {
                let (name, _nspan) = self.expect_ident("named BCON constant")?;
                self.expect(&TokenKind::Assign, "'='")?;
                let val = self.expect_i16("BCON constant value")?;
                values.push(val);
                entry_names.push(Some(name));
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RBrace, "'}'")?;
                    break;
                }
            }
            self.eat(&TokenKind::Semicolon);
        } else {
            self.expect(&TokenKind::Assign, "'='")?;
            self.expect(&TokenKind::LBracket, "'['")?;
            while !self.eat(&TokenKind::RBracket) {
                values.push(self.expect_i16("BCON constant value")?);
                entry_names.push(None);
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RBracket, "']'")?;
                    break;
                }
            }
            self.eat(&TokenKind::Semicolon);
        }
        Ok(BconDecl {
            span,
            id,
            label,
            flags,
            values,
            entry_names,
        })
    }

    fn parse_str_table(&mut self, span: Span) -> Result<StrDecl> {
        let id = self.expect_u16("STR# chunk id")?;
        let label = if let TokenKind::Str(s) = &self.peek().kind {
            let s = s.clone();
            self.bump();
            s
        } else {
            format!("STR_{id}")
        };
        let mac_resource =
            matches!(&self.peek().kind, TokenKind::Ident(word) if word == "mac_resource");
        if mac_resource {
            self.bump();
        }
        let mut entries = Vec::new();
        if self.eat(&TokenKind::LBrace) {
            while !self.eat(&TokenKind::RBrace) {
                if let TokenKind::Str(_) = &self.peek().kind {
                    let (text, espan) = self.expect_string("string table entry")?;
                    entries.push(StrEntryDecl {
                        span: espan,
                        name: None,
                        text,
                        comment: String::new(),
                    });
                } else {
                    let (name, nspan) = self.expect_ident("named string entry")?;
                    self.expect(&TokenKind::Assign, "'='")?;
                    let (text, _) = self.expect_string("string entry value")?;
                    entries.push(StrEntryDecl {
                        span: nspan,
                        name: Some(name),
                        text,
                        comment: String::new(),
                    });
                }
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RBrace, "'}'")?;
                    break;
                }
            }
            self.eat(&TokenKind::Semicolon);
        } else {
            self.expect(&TokenKind::Assign, "'='")?;
            self.expect(&TokenKind::LBracket, "'['")?;
            while !self.eat(&TokenKind::RBracket) {
                let (text, espan) = self.expect_string("string table entry")?;
                entries.push(StrEntryDecl {
                    span: espan,
                    name: None,
                    text,
                    comment: String::new(),
                });
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RBracket, "']'")?;
                    break;
                }
            }
            self.eat(&TokenKind::Semicolon);
        }
        Ok(StrDecl {
            span,
            id,
            label,
            mac_resource,
            entries,
        })
    }

    fn parse_tree(&mut self, span: Span, is_interaction: bool) -> Result<TreeDecl> {
        let id = self.expect_u16("BHAV tree id")?;
        let label = if let TokenKind::Str(s) = &self.peek().kind {
            let s = s.clone();
            self.bump();
            s
        } else {
            format!("Tree_{id}")
        };
        let mut header = TreeHeader::default();
        let mut seen_dead_nodes = false;
        if self.eat(&TokenKind::LParen) {
            while !self.eat(&TokenKind::RParen) {
                let (key, kspan) = self.expect_ident("tree header field")?;
                self.expect(&TokenKind::Colon, "':'")?;
                match key.as_str() {
                    "format" => header.format = self.expect_u16("BHAV format")?,
                    "kind" => header.kind = self.expect_u8("BHAV kind")?,
                    "args" => header.args = Some(self.expect_u8("BHAV args")?),
                    "locals" => header.locals = Some(self.expect_u16("BHAV locals")?),
                    "min_locals" => header.min_locals = self.expect_u16("BHAV min_locals")?,
                    "flags" => header.flags = self.expect_u16("BHAV flags")?,
                    "revision" => header.revision = self.expect_u32("BHAV revision")?,
                    "trailing" => {
                        self.expect(&TokenKind::LBracket, "'['")?;
                        let mut bytes = Vec::new();
                        while !self.eat(&TokenKind::RBracket) {
                            bytes.push(self.expect_u8("BHAV trailing byte")?);
                            if !self.eat(&TokenKind::Comma) {
                                self.expect(&TokenKind::RBracket, "']'")?;
                                break;
                            }
                        }
                        header.trailing = bytes;
                    }
                    "packed" => {
                        header.packed = match &self.peek().kind {
                            TokenKind::Ident(v) if v == "true" => true,
                            TokenKind::Ident(v) if v == "false" => false,
                            _ => {
                                return Err(Error::at(
                                    self.peek().span,
                                    "expected 'true' or 'false' after 'packed:'",
                                ));
                            }
                        };
                        self.bump();
                    }
                    "share_tails" => {
                        header.share_tails = match &self.peek().kind {
                            TokenKind::Ident(v) if v == "true" => true,
                            TokenKind::Ident(v) if v == "false" => false,
                            _ => {
                                return Err(Error::at(
                                    self.peek().span,
                                    "expected 'true' or 'false' after 'share_tails:'",
                                ));
                            }
                        };
                        self.bump();
                    }
                    "node_order" => {
                        header.node_order = Some(self.parse_u16_list("node_order entry")?);
                    }
                    "keep_layout" => {
                        header.keep_layout = match &self.peek().kind {
                            TokenKind::Ident(v) if v == "true" => true,
                            TokenKind::Ident(v) if v == "false" => false,
                            _ => {
                                return Err(Error::at(
                                    self.peek().span,
                                    "expected 'true' or 'false' after 'keep_layout:'",
                                ));
                            }
                        };
                        self.bump();
                    }
                    "no_trailing_return" => {
                        header.no_trailing_return = match &self.peek().kind {
                            TokenKind::Ident(v) if v == "true" => true,
                            TokenKind::Ident(v) if v == "false" => false,
                            _ => {
                                return Err(Error::at(
                                    self.peek().span,
                                    "expected 'true' or 'false' after 'no_trailing_return:'",
                                ));
                            }
                        };
                        self.bump();
                    }
                    "dead_false" => {
                        if header.dead_false_error {
                            return Err(Error::at(kspan, "duplicate header field 'dead_false'"));
                        }
                        if !matches!(&self.peek().kind, TokenKind::Ident(v) if v == "error") {
                            return Err(Error::at(
                                self.peek().span,
                                "expected 'error' after 'dead_false:' (without it, a statement's \
                                 dead false branch goes to the next node)",
                            ));
                        }
                        self.bump();
                        header.dead_false_error = true;
                    }
                    "loop_draws" => {
                        if header.loop_draws_break {
                            return Err(Error::at(kspan, "duplicate header field 'loop_draws'"));
                        }
                        if !matches!(&self.peek().kind, TokenKind::Ident(v) if v == "break") {
                            return Err(Error::at(
                                self.peek().span,
                                "expected 'break' after 'loop_draws:' (without it, a loop's \
                                 leading draw sends its dead false branch to the next node)",
                            ));
                        }
                        self.bump();
                        header.loop_draws_break = true;
                    }
                    "narrow_callees" => {
                        header.narrow_callees = self.parse_u16_list("narrow_callees entry")?;
                    }
                    "dead_nodes" => {
                        if std::mem::replace(&mut seen_dead_nodes, true) {
                            return Err(Error::at(kspan, "duplicate header field 'dead_nodes'"));
                        }
                        self.expect(&TokenKind::LBracket, "'['")?;
                        while !self.eat(&TokenKind::RBracket) {
                            header.dead_nodes.push(self.parse_dead_node()?);
                            if !self.eat(&TokenKind::Semicolon) {
                                self.expect(&TokenKind::RBracket, "']'")?;
                                break;
                            }
                        }
                    }
                    "id" => {
                        let explicit = self.expect_u16("BHAV id")?;
                        if explicit != id {
                            return Err(Error::at(
                                kspan,
                                format!("header id {explicit} disagrees with tree id {id}"),
                            ));
                        }
                    }
                    other => {
                        return Err(Error::at(
                            kspan,
                            format!("unknown tree header option '{other}'"),
                        ));
                    }
                }
                if !self.eat(&TokenKind::Comma) {
                    self.expect(&TokenKind::RParen, "')'")?;
                    break;
                }
            }
        }
        self.consts.clear();
        self.tree_locals = self.scan_tree_locals();
        let body = self.parse_block()?;
        self.consts.clear();
        self.tree_locals.clear();
        Ok(TreeDecl {
            span,
            is_interaction,
            id,
            label,
            header,
            body,
        })
    }

    /// The names the tree body starting at the current `{` declares as locals (`let x`,
    /// `local x`), found by scanning its tokens up to the matching `}`.
    fn scan_tree_locals(&self) -> std::collections::BTreeSet<String> {
        let mut names = std::collections::BTreeSet::new();
        let mut depth = 0usize;
        for (i, tok) in self.tokens.iter().enumerate().skip(self.pos) {
            match &tok.kind {
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        break;
                    }
                }
                TokenKind::Ident(kw) if kw == "let" || kw == "local" => {
                    if let Some(Token {
                        kind: TokenKind::Ident(name),
                        ..
                    }) = self.tokens.get(i + 1)
                    {
                        names.insert(name.clone());
                    }
                }
                TokenKind::Eof => break,
                _ => {}
            }
        }
        names
    }

    /// `const NAME = value;`: a named constant for the rest of the tree, where `value` is an
    /// integer or a read-only operand. It emits no node.
    pub(super) fn parse_const_decl(&mut self) -> Result<()> {
        self.expect_ident("'const'")?;
        let (name, nspan) = self.expect_ident("constant name")?;
        if is_reserved_ident(&name) {
            return Err(Error::at(
                nspan,
                format!("cannot use reserved keyword '{name}' as a constant name"),
            ));
        }
        // `Table.entry`: a tuning entry spelled as in the source.
        let name = if self.eat(&TokenKind::Dot) {
            let (entry, _) = self.expect_ident("constant entry name")?;
            format!("{name}.{entry}")
        } else {
            name
        };
        self.expect(&TokenKind::Assign, "'='")?;
        let value = if let TokenKind::Int(v) = self.peek().kind {
            self.bump();
            ConstValue::Int(v)
        } else {
            // Read-only operands only (a literal or a `bcon[..]` entry): a constant naming a
            // cell would let an out-operand or a dotted assignment write through it.
            match self.parse_operand()? {
                OperandRef::Direct(op) if matches!(op.scope, 7 | 26) => ConstValue::Operand(op),
                _ => {
                    return Err(Error::at(
                        nspan,
                        format!(
                            "constant '{name}' must be an integer, a literal or a bcon[..] entry"
                        ),
                    ));
                }
            }
        };
        self.expect(&TokenKind::Semicolon, "';'")?;
        // Declaring a name again with the same value (a raw block inlined twice) is harmless.
        if self
            .consts
            .insert(name.clone(), value)
            .is_some_and(|old| old != value)
        {
            return Err(Error::at(nspan, format!("duplicate constant '{name}'")));
        }
        Ok(())
    }
}
