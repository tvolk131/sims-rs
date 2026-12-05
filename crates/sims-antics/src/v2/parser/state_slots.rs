//! State declarations and initial values, sounds, slots, facings and number triples.

use super::*;

impl Parser {
    pub(super) fn parse_state_decl(
        &mut self,
        span: Span,
        slot: Option<(Span, i64)>,
    ) -> Result<StateDecl> {
        let (name, _) = self.expect_ident("state field name")?;
        let slot = if let Some((sspan, v)) = slot {
            let slot = u16::try_from(v)
                .ok()
                .filter(|&s| s <= MAX_STATE_SLOT)
                .ok_or_else(|| {
                    Error::at(
                        sspan,
                        format!(
                            "state '{name}' attribute slot {v} is out of range 0..={MAX_STATE_SLOT}"
                        ),
                    )
                })?;
            Some((sspan, slot))
        } else {
            None
        };
        self.expect(&TokenKind::Colon, "':'")?;
        let (ty_name, _ty_span) =
            self.expect_ident("state type ('bool', 'i16', 'ObjectId', enum, or bitflags)")?;
        let ty = match ty_name.as_str() {
            "bool" => StateType::Bool,
            "i16" => StateType::I16,
            "ObjectId" => StateType::ObjectId,
            other => StateType::Named(other.to_owned()),
        };
        let init = if self.eat(&TokenKind::Assign) {
            let ispan = self.span();
            let val = self.parse_state_init_value()?;
            match (&ty, &val) {
                (StateType::Bool, StateInitValue::Int(_)) => {
                    return Err(Error::at(
                        ispan,
                        format!("bool state '{name}' cannot initialize from an integer literal"),
                    ));
                }
                (StateType::I16 | StateType::ObjectId, StateInitValue::Bool(_)) => {
                    return Err(Error::at(
                        ispan,
                        format!(
                            "integer/ObjectId state '{name}' cannot initialize from a bool literal"
                        ),
                    ));
                }
                _ => {}
            }
            Some(val)
        } else {
            None
        };
        self.eat_member_terminator();
        Ok(StateDecl {
            span,
            name,
            slot,
            ty,
            init,
        })
    }

    pub(super) fn parse_state_init_value(&mut self) -> Result<StateInitValue> {
        let mut lhs = self.parse_state_init_primary()?;
        while self.peek().kind == TokenKind::Pipe {
            let pspan = self.bump().span;
            let rhs = self.parse_state_init_primary()?;
            lhs = StateInitValue::BitOr(pspan, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_state_init_primary(&mut self) -> Result<StateInitValue> {
        let ispan = self.span();
        match &self.peek().kind {
            TokenKind::Ident(s) if s == "true" => {
                self.bump();
                Ok(StateInitValue::Bool(true))
            }
            TokenKind::Ident(s) if s == "false" => {
                self.bump();
                Ok(StateInitValue::Bool(false))
            }
            TokenKind::Ident(s) => {
                let first = s.clone();
                self.bump();
                if self.peek().kind == TokenKind::ColonColon {
                    let mut segs = vec![first];
                    while self.eat(&TokenKind::ColonColon) {
                        let (seg, _) = self.expect_ident("enum/bitflags variant name")?;
                        segs.push(seg);
                    }
                    Ok(StateInitValue::Path(ispan, segs))
                } else {
                    Ok(StateInitValue::Param(first))
                }
            }
            TokenKind::Int(_) | TokenKind::Minus | TokenKind::Plus => {
                Ok(StateInitValue::Int(self.expect_i16("state initial value")?))
            }
            other => Err(Error::at(
                ispan,
                format!("expected state initial value, found {other:?}"),
            )),
        }
    }

    pub(super) fn parse_sound_rhs(&mut self, span: Span, name: String) -> Result<SoundDecl> {
        let mut preset = SoundPreset::UiClick;
        let mut wav_name = None;
        let mut explicit_id = None;
        let rhs_span = self.span();
        if !self.eat_ident("Sound") || !self.eat(&TokenKind::ColonColon) {
            return Err(Error::at(
                rhs_span,
                format!(
                    "expected 'Sound::preset(...)' or 'Sound::fwav(...)' for sound constant '{name}'"
                ),
            ));
        }
        let (ctor, cspan) = self.expect_ident("'preset' or 'fwav'")?;
        match ctor.as_str() {
            "fwav" => {
                // `Sound::fwav(N)` or `Sound::fwav(N, "name")`: the FWAV with ID N.
                self.expect(&TokenKind::LParen, "'('")?;
                explicit_id = Some(self.expect_u16("FWAV sound id")?);
                if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
                    wav_name = Some(self.expect_string("sound WAV name")?.0);
                    self.eat(&TokenKind::Comma);
                }
                self.expect(&TokenKind::RParen, "')'")?;
            }
            "preset" => {
                // `Sound::preset("preset" [, "wav" [, id]])` plus optional `.wav("...")` / `.id(N)`.
                self.expect(&TokenKind::LParen, "'('")?;
                let (pname, pspan) = self.expect_string("sound preset name")?;
                preset = parse_sound_preset(&pname, pspan)?;
                if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
                    wav_name = Some(self.expect_string("sound WAV name")?.0);
                    if self.eat(&TokenKind::Comma) && self.peek().kind != TokenKind::RParen {
                        explicit_id = Some(self.expect_u16("FWAV sound id")?);
                        self.eat(&TokenKind::Comma);
                    }
                }
                self.expect(&TokenKind::RParen, "')'")?;
                while self.eat(&TokenKind::Dot) {
                    let (opt, ospan) = self.expect_ident("sound builder method ('wav' or 'id')")?;
                    self.expect(&TokenKind::LParen, "'('")?;
                    match opt.as_str() {
                        "wav" | "name" => {
                            wav_name = Some(self.expect_string("sound WAV name")?.0);
                        }
                        "id" => {
                            explicit_id = Some(self.expect_u16("FWAV sound id")?);
                        }
                        other => {
                            return Err(Error::at(
                                ospan,
                                format!(
                                    "unknown Sound builder method '.{other}()' (expected '.wav(...)' or '.id(...)')"
                                ),
                            ));
                        }
                    }
                    self.eat(&TokenKind::Comma);
                    self.expect(&TokenKind::RParen, "')'")?;
                }
            }
            other => {
                return Err(Error::at(
                    cspan,
                    format!(
                        "unknown Sound constructor 'Sound::{other}' (expected 'Sound::preset' or 'Sound::fwav')"
                    ),
                ));
            }
        }
        Ok(SoundDecl {
            span,
            name,
            preset,
            wav_name,
            explicit_id,
        })
    }

    pub(super) fn parse_slot_rhs(&mut self, span: Span, name: String) -> Result<SlotDecl> {
        let rhs_span = self.span();
        if !self.eat_ident("Slot") {
            return Err(Error::at(
                rhs_span,
                format!(
                    "expected 'Slot::routing(...)', 'Slot::container(...)', or 'Slot {{ ... }}' for slot constant '{name}'"
                ),
            ));
        }
        if self.eat(&TokenKind::ColonColon) {
            let (ctor, cspan) = self.expect_ident("slot constructor ('routing' or 'container')")?;
            let mut slot = match ctor.as_str() {
                "routing" => default_routing_slot(span, name),
                "container" => default_container_slot(span, name),
                other => {
                    return Err(Error::at(
                        cspan,
                        format!(
                            "unknown Slot constructor 'Slot::{other}' (expected 'Slot::routing' or 'Slot::container')"
                        ),
                    ));
                }
            };
            self.expect(&TokenKind::LParen, "'('")?;
            slot.offset = self.parse_f32_3()?;
            self.eat(&TokenKind::Comma);
            self.expect(&TokenKind::RParen, "')'")?;
            while self.eat(&TokenKind::Dot) {
                let (key, kspan) = self.expect_ident("slot builder method")?;
                self.expect(&TokenKind::LParen, "'('")?;
                if matches!(key.as_str(), "sitting" | "standing" | "ground")
                    && self.eat(&TokenKind::RParen)
                {
                    match key.as_str() {
                        "sitting" => slot.sitting = 1,
                        "standing" => slot.standing = 1,
                        "ground" => slot.ground = 1,
                        _ => unreachable!(),
                    }
                    continue;
                }
                self.parse_slot_field(&mut slot, &key, kspan, false)?;
                self.eat(&TokenKind::Comma);
                self.expect(&TokenKind::RParen, "')'")?;
            }
            return Ok(slot);
        }
        if !self.eat(&TokenKind::LBrace) {
            return Err(Error::at(
                self.span(),
                format!(
                    "expected '::routing(...)', '::container(...)', or '{{ ... }}' after 'Slot' for slot constant '{name}'"
                ),
            ));
        }
        let mut slot = default_routing_slot(span, name);
        while !self.eat(&TokenKind::RBrace) {
            let (key, kspan) = self.expect_ident("slot field name")?;
            self.expect(&TokenKind::Colon, "':'")?;
            self.parse_slot_field(&mut slot, &key, kspan, true)?;
            if !self.eat(&TokenKind::Comma) && !self.eat(&TokenKind::Semicolon) {
                self.expect(&TokenKind::RBrace, "'}'")?;
                break;
            }
        }
        Ok(slot)
    }

    fn parse_slot_field(
        &mut self,
        slot: &mut SlotDecl,
        key: &str,
        kspan: Span,
        allow_kind_offset: bool,
    ) -> Result<()> {
        match key {
            "kind" if allow_kind_offset => {
                slot.kind = match &self.peek().kind {
                    TokenKind::Int(_) | TokenKind::Minus | TokenKind::Plus => {
                        self.expect_u16("slot kind")?
                    }
                    TokenKind::Ident(_) => {
                        let (kname, s) = self.expect_ident("slot kind")?;
                        match kname.as_str() {
                            "container" => 0,
                            "routing" => 3,
                            other => {
                                return Err(Error::at(
                                    s,
                                    format!(
                                        "unknown slot kind '{other}' (expected 'routing', 'container', or u16)"
                                    ),
                                ));
                            }
                        }
                    }
                    other => {
                        return Err(Error::at(
                            kspan,
                            format!("expected slot kind, found {other:?}"),
                        ));
                    }
                };
            }
            "offset" if allow_kind_offset => {
                slot.offset = self.parse_f32_3()?;
            }
            "standing" => {
                slot.standing = self.parse_bool_or_i32("slot standing")?;
            }
            "sitting" => {
                slot.sitting = self.parse_bool_or_i32("slot sitting")?;
            }
            "ground" => {
                slot.ground = self.parse_bool_or_i32("slot ground")?;
            }
            "flags" => {
                slot.flags = self.expect_u32("slot flags")?;
            }
            "snap_target" => {
                slot.snap_target = self.expect_i32("slot snap_target")?;
            }
            "proximity" => {
                slot.proximity = self.parse_i32_3()?;
            }
            "min_dist" => {
                slot.proximity[0] = self.expect_i32("slot min_dist")?;
            }
            "max_dist" => {
                slot.proximity[1] = self.expect_i32("slot max_dist")?;
            }
            "optimal_dist" => {
                slot.proximity[2] = self.expect_i32("slot optimal_dist")?;
            }
            "max_size" => {
                slot.max_size = self.expect_i32("slot max_size")?;
            }
            "gradient" => {
                slot.gradient = self.parse_signed_float("slot gradient")?.0 as f32;
            }
            "height" => {
                slot.height = self.expect_i32("slot height")?;
            }
            "facing" => {
                slot.facing = self.parse_facing()?;
            }
            "resolution" => {
                slot.resolution = self.expect_i32("slot resolution")?;
            }
            other => {
                return Err(Error::at(kspan, format!("unknown slot field '{other}'")));
            }
        }
        Ok(())
    }

    fn parse_bool_or_i32(&mut self, desc: &str) -> Result<i32> {
        match &self.peek().kind {
            TokenKind::Ident(s) if s == "true" => {
                self.bump();
                Ok(1)
            }
            TokenKind::Ident(s) if s == "false" => {
                self.bump();
                Ok(0)
            }
            _ => self.expect_i32(desc),
        }
    }

    fn parse_facing(&mut self) -> Result<i32> {
        match &self.peek().kind {
            TokenKind::Ident(_) => {
                let (mut dir, mut span) = self.expect_ident("slot facing direction")?;
                if dir == "Direction" && self.eat(&TokenKind::ColonColon) {
                    (dir, span) = self.expect_ident("Direction variant")?;
                }
                match dir.to_ascii_lowercase().as_str() {
                    "north" | "n" => Ok(0),
                    "ne" | "northeast" => Ok(1),
                    "east" | "e" => Ok(2),
                    "se" | "southeast" => Ok(3),
                    "south" | "s" => Ok(4),
                    "sw" | "southwest" => Ok(5),
                    "west" | "w" => Ok(6),
                    "nw" | "northwest" => Ok(7),
                    "any" => Ok(-1),
                    other => Err(Error::at(
                        span,
                        format!(
                            "unknown slot facing '{other}' (expected north/ne/east/se/south/sw/west/nw/any, Direction::*, or integer)"
                        ),
                    )),
                }
            }
            _ => self.expect_i32("slot facing"),
        }
    }

    fn parse_f32_3(&mut self) -> Result<[f32; 3]> {
        self.expect(&TokenKind::LBracket, "'['")?;
        let x = self.parse_signed_float("offset x")?.0 as f32;
        self.expect(&TokenKind::Comma, "','")?;
        let y = self.parse_signed_float("offset y")?.0 as f32;
        self.expect(&TokenKind::Comma, "','")?;
        let z = self.parse_signed_float("offset z")?.0 as f32;
        self.eat(&TokenKind::Comma);
        self.expect(&TokenKind::RBracket, "']'")?;
        Ok([x, y, z])
    }

    fn parse_i32_3(&mut self) -> Result<[i32; 3]> {
        self.expect(&TokenKind::LBracket, "'['")?;
        let a = self.expect_i32("proximity[0]")?;
        self.expect(&TokenKind::Comma, "','")?;
        let b = self.expect_i32("proximity[1]")?;
        self.expect(&TokenKind::Comma, "','")?;
        let c = self.expect_i32("proximity[2]")?;
        self.eat(&TokenKind::Comma);
        self.expect(&TokenKind::RBracket, "']'")?;
        Ok([a, b, c])
    }
}
