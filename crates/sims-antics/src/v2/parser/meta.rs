//! String tables, meta fields, multi-tile blocks, categories, sprites, colours and constant integer
//! expressions.

use super::*;

impl Parser {
    pub(super) fn parse_strings_decl(
        &mut self,
        span: Span,
        attr: &StringsAttr,
        mac_resource: Option<Span>,
    ) -> Result<StringsDecl> {
        let (name, nspan) = self.expect_ident("strings const name")?;
        if name == "self" {
            return Err(Error::at(
                nspan,
                "'self' always names the running object and cannot name a constant",
            ));
        }
        if self.eat(&TokenKind::Colon) {
            let tspan = self.span();
            let ok = self.eat(&TokenKind::Amp)
                && self.eat(&TokenKind::LBracket)
                && self.eat(&TokenKind::Amp)
                && self.eat_ident("str")
                && self.eat(&TokenKind::RBracket);
            if !ok {
                return Err(Error::at(
                    tspan,
                    "'#[strings(..)] const' must have type '&[&str]'",
                ));
            }
        }
        self.expect(&TokenKind::Assign, "'='")?;
        let vspan = self.span();
        if !(self.eat(&TokenKind::Amp) && self.eat(&TokenKind::LBracket)) {
            return Err(Error::at(
                vspan,
                "expected '&[...]' string slice for '#[strings(..)] const'",
            ));
        }
        let mut entries = Vec::new();
        while !self.eat(&TokenKind::RBracket) {
            let (text, espan) =
                self.expect_string("string literal in '#[strings(..)] const' slice")?;
            let air_name = format!("s{}_{}", attr.id, entries.len());
            entries.push((espan, air_name, text));
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBracket, "']'")?;
                break;
            }
        }
        self.expect(&TokenKind::Semicolon, "';'")?;
        Ok(StringsDecl {
            span,
            name,
            id: attr.id,
            label: attr.label.clone(),
            mac_resource,
            entries,
        })
    }

    pub(super) fn parse_meta_field(&mut self, key: &str, span: Span) -> Result<MetaField> {
        if !self.eat(&TokenKind::Colon) && !self.eat(&TokenKind::Assign) {
            return Err(Error::at(
                self.span(),
                format!("expected ':' or '=' after '{key}'"),
            ));
        }
        let kind = self.parse_meta_value(key)?;
        self.eat_member_terminator();
        Ok(MetaField { span, kind })
    }

    /// A meta field's value, after its `:` / `=`.
    pub(super) fn parse_meta_value(&mut self, key: &str) -> Result<MetaFieldKind> {
        Ok(match key {
            "guid" => MetaFieldKind::Guid(self.parse_guid_value("guid")?),
            "price" => MetaFieldKind::Price(self.expect_u16("price")?),
            "description" => MetaFieldKind::Description(self.expect_string("description")?.0),
            "category" => MetaFieldKind::Category(self.parse_category()?),
            "object_type" | "type" => MetaFieldKind::ObjectType(self.expect_u16("object_type")?),
            "objd_id" => MetaFieldKind::ObjdId(self.expect_u16("objd_id")?),
            "ttab_id" => MetaFieldKind::TtabId(self.expect_u16("ttab_id")?),
            "slot_id" => MetaFieldKind::SlotId(self.expect_u16("slot_id")?),
            "ctss_id" => MetaFieldKind::CtssId(self.expect_u16("ctss_id")?),
            "dgrp_id" => MetaFieldKind::DgrpId(self.expect_u16("dgrp_id")?),
            "spr2_id" => MetaFieldKind::Spr2Id(self.expect_u16("spr2_id")?),
            "palt_id" => MetaFieldKind::PaltId(self.expect_u16("palt_id")?),
            "master_id" => MetaFieldKind::MasterId(self.expect_u16("master_id")?),
            "interaction_group" => {
                MetaFieldKind::InteractionGroup(self.expect_i16("interaction_group")?)
            }
            "data_58" => MetaFieldKind::Data58(self.expect_i16("data_58")?),
            "attributes" => MetaFieldKind::Attributes(self.expect_u16("attributes")?),
            "sprite" => MetaFieldKind::Sprite(self.parse_sprite_decl()?),
            "graphics" => {
                self.expect(&TokenKind::LBracket, "'['")?;
                let mut list = Vec::new();
                while !self.eat(&TokenKind::RBracket) {
                    list.push(self.parse_sprite_decl()?);
                    if !self.eat(&TokenKind::Comma) {
                        self.expect(&TokenKind::RBracket, "']'")?;
                        break;
                    }
                }
                MetaFieldKind::Graphics(list)
            }
            "tiles" => MetaFieldKind::Tiles(self.parse_tiles_array()?),
            "semi_global" => {
                let (name, nspan) = self.expect_string("semi_global library name")?;
                crate::compile::check_semi_global_name(&name).map_err(|e| Error::at(nspan, e))?;
                MetaFieldKind::SemiGlobal(name)
            }
            _ => unreachable!("guarded by is_meta_field_name"),
        })
    }

    pub(super) fn parse_multi_tile_block(
        &mut self,
        span: Span,
        members: &mut Vec<ObjectMember>,
    ) -> Result<()> {
        self.expect(&TokenKind::LBrace, "'{'")?;
        while !self.eat(&TokenKind::RBrace) {
            let (key, kspan) = self.expect_ident("multi_tile field ('master_id' or 'tiles')")?;
            if !self.eat(&TokenKind::Colon) && !self.eat(&TokenKind::Assign) {
                return Err(Error::at(
                    self.span(),
                    format!("expected ':' or '=' after '{key}'"),
                ));
            }
            match key.as_str() {
                "master_id" => {
                    let id = self.expect_u16("master_id")?;
                    members.push(ObjectMember::Meta(MetaField {
                        span: kspan,
                        kind: MetaFieldKind::MasterId(id),
                    }));
                }
                "tiles" => {
                    let tiles = self.parse_tiles_array()?;
                    members.push(ObjectMember::Meta(MetaField {
                        span: kspan,
                        kind: MetaFieldKind::Tiles(tiles),
                    }));
                }
                other => {
                    return Err(Error::at(
                        kspan,
                        format!("unknown multi_tile field '{other}'"),
                    ));
                }
            }
            if !self.eat(&TokenKind::Comma) && !self.eat(&TokenKind::Semicolon) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                break;
            }
        }
        let _ = span;
        self.eat(&TokenKind::Semicolon);
        Ok(())
    }

    fn parse_tiles_array(&mut self) -> Result<Vec<TileDecl>> {
        self.expect(&TokenKind::LBracket, "'['")?;
        let mut tiles = Vec::new();
        while !self.eat(&TokenKind::RBracket) {
            let tspan = self.span();
            let _ = self.eat_ident("tile") || self.eat_ident("Tile");
            self.expect(&TokenKind::LBrace, "'{'")?;
            let mut guid: Option<u32> = None;
            let mut name: Option<String> = None;
            let mut objd_id: Option<u16> = None;
            let mut sub_index: i16 = 0;
            let mut level: i16 = 0;
            let mut lead = false;
            let mut interaction_group: Option<i16> = None;
            let mut dgrp_id: Option<u16> = None;
            let mut shape: Option<FurnitureShape> = None;
            let mut slot_id: Option<u16> = None;
            let mut ttab_id: Option<u16> = None;
            let mut attributes: Option<u16> = None;
            while !self.eat(&TokenKind::RBrace) {
                let (key, kspan) = self.expect_ident("tile field")?;
                self.expect(&TokenKind::Colon, "':'")?;
                match key.as_str() {
                    "guid" => guid = Some(self.expect_u32("tile guid")?),
                    "name" => name = Some(self.expect_string("tile name")?.0),
                    "objd_id" => objd_id = Some(self.expect_u16("tile objd_id")?),
                    "offset" | "sub_index" => {
                        sub_index = self.parse_tile_sub_index(kspan)?;
                    }
                    "level" => level = self.expect_i16("tile level")?,
                    "lead" => lead = self.expect_bool("tile lead")?,
                    "interaction_group" => {
                        interaction_group = Some(self.expect_i16("tile interaction_group")?);
                    }
                    "dgrp_id" => dgrp_id = Some(self.expect_u16("tile dgrp_id")?),
                    "shape" => {
                        let (sname, sspan) = self.expect_string("tile shape")?;
                        shape = Some(parse_furniture_shape(&sname, sspan)?);
                    }
                    "slot_id" => slot_id = Some(self.expect_u16("tile slot_id")?),
                    "ttab_id" => ttab_id = Some(self.expect_u16("tile ttab_id")?),
                    "attributes" => attributes = Some(self.expect_u16("tile attributes")?),
                    other => {
                        return Err(Error::at(kspan, format!("unknown tile field '{other}'")));
                    }
                }
                if !self.eat(&TokenKind::Comma) && !self.eat(&TokenKind::Semicolon) {
                    self.expect(&TokenKind::RBrace, "'}'")?;
                    break;
                }
            }
            let guid = guid.ok_or_else(|| Error::at(tspan, "tile requires 'guid'"))?;
            tiles.push(TileDecl {
                span: tspan,
                guid,
                name,
                objd_id,
                sub_index,
                level,
                lead,
                interaction_group,
                dgrp_id,
                shape,
                slot_id,
                ttab_id,
                attributes,
            });
            if !self.eat(&TokenKind::Comma) {
                self.expect(&TokenKind::RBracket, "']'")?;
                break;
            }
        }
        Ok(tiles)
    }

    fn parse_tile_sub_index(&mut self, span: Span) -> Result<i16> {
        if self.eat(&TokenKind::LBracket) {
            let dx_i64 = self.parse_signed_int("tile offset dx")?.0;
            self.expect(&TokenKind::Comma, "','")?;
            let dy_i64 = self.parse_signed_int("tile offset dy")?.0;
            self.eat(&TokenKind::Comma);
            self.expect(&TokenKind::RBracket, "']'")?;
            let dx = i8::try_from(dx_i64)
                .map_err(|_| Error::at(span, format!("tile offset dx {dx_i64} out of i8 range")))?;
            let dy = u8::try_from(dy_i64)
                .map_err(|_| Error::at(span, format!("tile offset dy {dy_i64} out of u8 range")))?;
            let encoded = (i16::from(dx) << 8) | i16::from(dy);
            if encoded == -1 {
                return Err(Error::at(
                    span,
                    "tile offset [-1, 255] collides with master sentinel -1",
                ));
            }
            Ok(encoded)
        } else {
            let val = self.expect_i16("tile sub_index")?;
            if val == -1 {
                return Err(Error::at(
                    span,
                    "tile sub_index cannot be -1 (reserved for master OBJD)",
                ));
            }
            Ok(val)
        }
    }

    fn parse_category(&mut self) -> Result<u16> {
        match &self.peek().kind {
            TokenKind::Int(_) | TokenKind::Minus | TokenKind::Plus => self.expect_u16("category"),
            TokenKind::Ident(_) => {
                let (cat, span) = self.expect_ident("category name")?;
                match cat.as_str() {
                    "seating" => Ok(1),
                    "surfaces" => Ok(2),
                    "appliances" => Ok(4),
                    "electronics" => Ok(8),
                    "plumbing" => Ok(16),
                    "decorative" => Ok(32),
                    "misc" | "general" => Ok(64),
                    "lighting" => Ok(128),
                    other => Err(Error::at(
                        span,
                        format!(
                            "unknown category '{other}' (expected seating/surfaces/appliances/electronics/plumbing/decorative/misc/lighting or u16)"
                        ),
                    )),
                }
            }
            other => Err(Error::at(
                self.span(),
                format!("expected category name or u16, found {other:?}"),
            )),
        }
    }

    fn parse_sprite_decl(&mut self) -> Result<SpriteDecl> {
        let span = self.span();
        let (head, hspan) = self.expect_ident("'Sprite'")?;
        if head != "Sprite" {
            return Err(Error::at(
                hspan,
                format!("expected 'Sprite::procedural(...)', found '{head}'"),
            ));
        }
        self.expect(&TokenKind::ColonColon, "'::'")?;
        let (ctor, cspan) = self.expect_ident("'procedural'")?;
        if ctor != "procedural" {
            return Err(Error::at(
                cspan,
                format!("unknown Sprite constructor '{ctor}' (expected 'procedural')"),
            ));
        }
        self.expect(&TokenKind::LParen, "'('")?;
        let (shape_str, sspan) = self.expect_string("sprite shape name")?;
        let shape = parse_furniture_shape(&shape_str, sspan)?;
        let mut primary_rgb = [152u8, 112, 76];
        let mut accent_rgb = [204u8, 172, 132];
        let mut trim_rgb = [84u8, 58, 38];
        if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
            primary_rgb = self.parse_color_value()?;
            if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
                accent_rgb = self.parse_color_value()?;
                if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
                    trim_rgb = self.parse_color_value()?;
                    self.eat(&TokenKind::Comma);
                }
            }
        }
        self.expect(&TokenKind::RParen, "')'")?;
        while self.eat(&TokenKind::Dot) {
            let (field, fspan) =
                self.expect_ident("sprite color method ('primary', 'accent', 'trim')")?;
            self.expect(&TokenKind::LParen, "'('")?;
            let rgb = self.parse_color_value()?;
            self.eat(&TokenKind::Comma);
            self.expect(&TokenKind::RParen, "')'")?;
            match field.as_str() {
                "primary" | "primary_rgb" => primary_rgb = rgb,
                "accent" | "accent_rgb" => accent_rgb = rgb,
                "trim" | "trim_rgb" => trim_rgb = rgb,
                other => {
                    return Err(Error::at(
                        fspan,
                        format!("unknown Sprite::procedural method '.{other}()'"),
                    ));
                }
            }
        }
        Ok(SpriteDecl {
            span,
            shape,
            primary_rgb,
            accent_rgb,
            trim_rgb,
        })
    }

    fn parse_color_value(&mut self) -> Result<[u8; 3]> {
        let span = self.span();
        match self.peek().kind {
            TokenKind::Color(rgb) => {
                self.bump();
                Ok(rgb)
            }
            TokenKind::LBracket => {
                self.bump();
                let r = self.parse_u8_channel("red channel")?;
                self.expect(&TokenKind::Comma, "','")?;
                let g = self.parse_u8_channel("green channel")?;
                self.expect(&TokenKind::Comma, "','")?;
                let b = self.parse_u8_channel("blue channel")?;
                self.eat(&TokenKind::Comma);
                self.expect(&TokenKind::RBracket, "']'")?;
                Ok([r, g, b])
            }
            ref other => Err(Error::at(
                span,
                format!("expected #RRGGBB color or [r, g, b] array, found {other:?}"),
            )),
        }
    }

    fn parse_u8_channel(&mut self, desc: &str) -> Result<u8> {
        let (v, span) = self.parse_signed_int(desc)?;
        u8::try_from(v).map_err(|_| Error::at(span, format!("{desc} {v} out of 0..=255 range")))
    }

    pub(super) fn parse_const_int_expr(&mut self) -> Result<ConstIntExpr> {
        let span = self.span();
        let negate = self.eat(&TokenKind::Minus);
        let _ = self.eat(&TokenKind::Plus);
        match &self.peek().kind {
            TokenKind::Int(v) => {
                let v = *v;
                self.bump();
                let signed = if negate { -v } else { v };
                let val = i16::try_from(signed)
                    .map_err(|_| Error::at(span, format!("constant {signed} out of i16 range")))?;
                Ok(ConstIntExpr::Literal(val))
            }
            TokenKind::Ident(name) => {
                let name = name.clone();
                self.bump();
                Ok(ConstIntExpr::Param { name, negate })
            }
            other => Err(Error::at(
                span,
                format!("expected integer literal or parameter name, found {other:?}"),
            )),
        }
    }
}
