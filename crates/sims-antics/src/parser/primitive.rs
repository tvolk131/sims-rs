//! Primitive calls.

use super::*;

impl Parser {
    pub(super) fn parse_primitive_call(&mut self) -> Result<PrimitiveCall> {
        let (name, span) = self.expect_ident("primitive name")?;
        self.expect(&TokenKind::LParen, "'('")?;
        let prim = match name.as_str() {
            "sleep" => {
                let op = self.parse_operand()?;
                let OperandRef::Direct(direct) = op else {
                    return Err(Error::at(
                        span,
                        "sleep() expects a parameter index (param[N] or integer N)",
                    ));
                };
                if direct.scope != 9 && direct.scope != 7 {
                    return Err(Error::at(
                        span,
                        "sleep() expects a parameter index (param[N] or integer N)",
                    ));
                }
                PrimitiveCall::Sleep {
                    param_index: direct.index,
                }
            }
            "generic_call" => {
                let routine = self.expect_u16("generic sims call routine")?;
                PrimitiveCall::GenericCall { routine }
            }
            "expr" => {
                let lhs_const = self.peek_const_name();
                let lhs = self.parse_operand()?;
                let operator = self.parse_any_expr_op()?;
                // Comparisons and `flag_test` read the left side; every other operator writes it.
                if let Some(name) = lhs_const
                    && !matches!(operator, 0 | 1 | 2 | 8 | 14 | 15 | 16)
                {
                    return Err(Error::at(
                        span,
                        format!("'{name}' is a constant, so it cannot be assigned"),
                    ));
                }
                let rhs = self.parse_operand()?;
                PrimitiveCall::ExprRaw { lhs, operator, rhs }
            }
            "find_best_interaction" => PrimitiveCall::FindBestInteraction,
            "grab" => PrimitiveCall::Grab,
            "drop" => PrimitiveCall::Drop,
            "change_suit" => {
                let mut index = 0u8;
                let mut scope = 1u8;
                let mut remove = false;
                self.parse_args("change_suit", &["index", "scope", "remove"], |p, key| {
                    match key {
                        "index" => index = p.expect_u8("change_suit index")?,
                        "scope" => scope = p.expect_u8("change_suit scope")?,
                        "remove" | "off" => remove = p.parse_bool()?,
                        _ => return Ok(false),
                    }
                    Ok(true)
                })?;
                PrimitiveCall::ChangeSuit {
                    index,
                    scope,
                    remove,
                }
            }
            "refresh" => {
                let mut target = 0u16;
                let mut mode = 0u16;
                self.parse_args("refresh", &["target", "mode"], |p, key| {
                    match key {
                        "target" => target = p.parse_refresh_target()?,
                        "mode" => mode = p.expect_u16("refresh mode")?,
                        _ => return Ok(false),
                    }
                    Ok(true)
                })?;
                PrimitiveCall::Refresh { target, mode }
            }
            "random" => {
                let dst = self.parse_target_operand()?;
                self.expect(&TokenKind::Comma, "','")?;
                let range = self.parse_operand()?;
                PrimitiveCall::Random { dst, range }
            }
            "burn" => {
                let mut mode = 0u8;
                let mut flags = 0u8;
                self.parse_args("burn", &["mode", "flags"], |p, key| {
                    match key {
                        "mode" | "where" => mode = p.expect_u8("burn mode")?,
                        "in_front" => mode = u8::from(p.parse_bool()?),
                        "flags" => flags |= p.expect_u8("burn flags")?,
                        "any_state" => {
                            if p.parse_bool()? {
                                flags |= 1;
                            }
                        }
                        _ => return Ok(false),
                    }
                    Ok(true)
                })?;
                PrimitiveCall::Burn { mode, flags }
            }
            "tutorial" => {
                let mut mode = 0u8;
                if self.peek().kind != TokenKind::RParen {
                    if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "mode")
                        && self.peek_at(1).kind == TokenKind::Colon
                    {
                        self.bump();
                        self.bump();
                    }
                    mode = match &self.peek().kind {
                        TokenKind::Int(_) => self.expect_u8("tutorial mode")?,
                        TokenKind::Ident(s) => {
                            let name = s.clone();
                            let mspan = self.span();
                            self.bump();
                            match name.as_str() {
                                "take" => 0,
                                "release" | "give_up" => 1,
                                other => {
                                    return Err(Error::at(
                                        mspan,
                                        format!("unknown tutorial mode '{other}'"),
                                    ));
                                }
                            }
                        }
                        other => {
                            return Err(Error::at(
                                self.span(),
                                format!("expected tutorial mode, found {other:?}"),
                            ));
                        }
                    };
                }
                PrimitiveCall::Tutorial { mode }
            }
            "get_distance_to" => {
                let temp = self.parse_temp_slot(span)?;
                let mut flags = 0u8;
                let mut from = None;
                let mut saw_named = false;
                while self.eat(&TokenKind::Comma) {
                    if matches!(&self.peek().kind, TokenKind::Ident(_))
                        && self.peek_at(1).kind == TokenKind::Colon
                    {
                        saw_named = true;
                        let (k, kspan) = self.expect_ident("get_distance_to option")?;
                        self.expect(&TokenKind::Colon, "':'")?;
                        match k.as_str() {
                            "flags" => flags |= self.expect_u8("get_distance_to flags")?,
                            "from" => from = Some(self.parse_operand()?),
                            other => {
                                return Err(Error::at(
                                    kspan,
                                    format!("unknown get_distance_to parameter '{other}'"),
                                ));
                            }
                        }
                    } else {
                        if saw_named {
                            return Err(Error::at(
                                self.span(),
                                "positional argument cannot follow named arguments in get_distance_to()",
                            ));
                        }
                        from = Some(self.parse_operand()?);
                    }
                }
                if from.is_some() {
                    flags |= 1;
                }
                PrimitiveCall::GetDistanceTo { temp, flags, from }
            }
            "get_direction_to" => {
                let dst = self.parse_target_operand()?;
                let mut flags = 0u8;
                let mut from = None;
                let mut saw_named = false;
                while self.eat(&TokenKind::Comma) {
                    if matches!(&self.peek().kind, TokenKind::Ident(_))
                        && self.peek_at(1).kind == TokenKind::Colon
                    {
                        saw_named = true;
                        let (k, kspan) = self.expect_ident("get_direction_to option")?;
                        self.expect(&TokenKind::Colon, "':'")?;
                        match k.as_str() {
                            "flags" => flags |= self.expect_u8("get_direction_to flags")?,
                            "from" => from = Some(self.parse_operand()?),
                            other => {
                                return Err(Error::at(
                                    kspan,
                                    format!("unknown get_direction_to parameter '{other}'"),
                                ));
                            }
                        }
                    } else {
                        if saw_named {
                            return Err(Error::at(
                                self.span(),
                                "positional argument cannot follow named arguments in get_direction_to()",
                            ));
                        }
                        from = Some(self.parse_operand()?);
                    }
                }
                if from.is_some() {
                    flags |= 1;
                }
                PrimitiveCall::GetDirectionTo { dst, flags, from }
            }
            "breakpoint"
                if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "invalid_scope")
                    && self.peek_at(1).kind == TokenKind::Colon =>
            {
                self.bump();
                self.expect(&TokenKind::Colon, "':'")?;
                let scope = self.expect_u16("breakpoint scope word")?;
                self.expect(&TokenKind::Comma, "','")?;
                let (key, key_span) = self.expect_ident("'index'")?;
                if key != "index" {
                    return Err(Error::at(key_span, "expected 'index:'"));
                }
                self.expect(&TokenKind::Colon, "':'")?;
                let index = self.expect_i16("breakpoint index")?;
                PrimitiveCall::BreakpointInvalidScope { scope, index }
            }
            "breakpoint" => {
                let cond = if self.peek().kind == TokenKind::RParen {
                    OperandRef::Direct(Operand::literal(1))
                } else {
                    self.parse_operand()?
                };
                PrimitiveCall::Breakpoint { cond }
            }
            "make_new_character" => {
                let mut skin = LocalRef::Index(0);
                let mut age = LocalRef::Index(0);
                let mut sex = LocalRef::Index(0);
                let mut species = 0u8;
                self.parse_args(
                    "make_new_character",
                    &["skin", "age", "sex", "species"],
                    |p, key| {
                        match key {
                            "skin" => skin = p.parse_local_ref("make_new_character skin local")?,
                            "age" => age = p.parse_local_ref("make_new_character age local")?,
                            "sex" => sex = p.parse_local_ref("make_new_character sex local")?,
                            "species" | "template" => {
                                species = p.expect_u8("make_new_character species")?;
                            }
                            _ => return Ok(false),
                        }
                        Ok(true)
                    },
                )?;
                PrimitiveCall::MakeNewCharacter {
                    skin,
                    age,
                    sex,
                    species,
                }
            }
            "show_string" => {
                let mut table = 0u16;
                let mut index = 0u16;
                self.parse_args("show_string", &["table", "index"], |p, key| {
                    match key {
                        "table" => table = p.expect_u16("show_string table")?,
                        "index" => index = p.expect_u16("show_string index")?,
                        _ => return Ok(false),
                    }
                    Ok(true)
                })?;
                PrimitiveCall::ShowString { table, index }
            }
            "look_towards" => {
                let mut mode = 0i16;
                if self.peek().kind != TokenKind::RParen {
                    if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "mode")
                        && self.peek_at(1).kind == TokenKind::Colon
                    {
                        self.bump();
                        self.bump();
                    }
                    mode = match &self.peek().kind {
                        TokenKind::Int(_) => self.expect_i16("look_towards mode")?,
                        TokenKind::Ident(s) => {
                            let name = s.clone();
                            let mspan = self.span();
                            self.bump();
                            match name.as_str() {
                                "head" => 0,
                                "camera" => 1,
                                "towards" => 2,
                                "away" => 3,
                                other => {
                                    return Err(Error::at(
                                        mspan,
                                        format!("unknown look_towards mode '{other}'"),
                                    ));
                                }
                            }
                        }
                        other => {
                            return Err(Error::at(
                                self.span(),
                                format!("expected look_towards mode, found {other:?}"),
                            ));
                        }
                    };
                }
                PrimitiveCall::LookTowards { mode }
            }
            "old_relationship" => {
                let mut write = false;
                let mut column = 0u8;
                let mut param = 0i8;
                let mut direction = 0u8;
                let mut flags = 0u8;
                self.parse_args(
                    "old_relationship",
                    &["write", "column", "param", "dir", "flags"],
                    |p, key| {
                        match key {
                            "write" => write = p.parse_bool()?,
                            "column" | "col" => {
                                column = p.expect_u8("old_relationship column")?;
                            }
                            "param" => param = p.parse_i8_param("old_relationship param")?,
                            "dir" | "direction" => {
                                direction = p.expect_u8("old_relationship direction")?;
                            }
                            "flags" => flags = p.expect_u8("old_relationship flags")?,
                            _ => return Ok(false),
                        }
                        Ok(true)
                    },
                )?;
                PrimitiveCall::OldRelationship {
                    write,
                    column,
                    param,
                    direction,
                    flags,
                }
            }
            "gosub_found_action" => PrimitiveCall::GosubFoundAction,
            "find_worst_motives" => {
                let mut target = 0u16;
                let mut mode = 0u16;
                self.parse_args("find_worst_motives", &["target", "mode"], |p, key| {
                    match key {
                        "target" => target = p.parse_refresh_target()?,
                        "mode" => mode = p.expect_u16("find_worst_motives mode")?,
                        _ => return Ok(false),
                    }
                    Ok(true)
                })?;
                PrimitiveCall::FindWorstMotives { target, mode }
            }
            "ui_effect" => {
                let mut mode = 0u8;
                let mut target: Option<OperandRef> = None;
                let mut flags = 0u8;
                self.parse_args("ui_effect", &["mode", "target", "flags"], |p, key| {
                    match key {
                        "mode" => mode = p.expect_u8("ui_effect mode")?,
                        "target" => target = Some(p.parse_operand()?),
                        "flags" => flags |= p.expect_u8("ui_effect flags")?,
                        "highlight" => {
                            if p.parse_bool()? {
                                flags |= 1;
                            }
                        }
                        _ => return Ok(false),
                    }
                    Ok(true)
                })?;
                PrimitiveCall::UiEffect {
                    mode,
                    target,
                    flags,
                }
            }
            "special_effect" => {
                let mut duration = 0i16;
                let mut kind = 0u8;
                let mut size = 0u8;
                let mut flags = 0u8;
                let mut str_index = 0u8;
                self.parse_args(
                    "special_effect",
                    &["duration", "kind", "size", "flags", "str_index"],
                    |p, key| {
                        match key {
                            "duration" => duration = p.expect_i16("special_effect duration")?,
                            "kind" => kind = p.expect_u8("special_effect kind")?,
                            "size" => size = p.expect_u8("special_effect size")?,
                            "flags" => flags = p.expect_u8("special_effect flags")?,
                            "str_index" | "string" => {
                                str_index = p.expect_u8("special_effect str_index")?;
                            }
                            _ => return Ok(false),
                        }
                        Ok(true)
                    },
                )?;
                PrimitiveCall::SpecialEffect {
                    duration,
                    kind,
                    size,
                    flags,
                    str_index,
                }
            }
            "reach" => {
                let mut mode = 0i16;
                let mut moves = false;
                let mut slot_param = 0i16;
                self.parse_args("reach", &["mode", "moves", "param"], |p, key| {
                    match key {
                        "mode" => mode = p.expect_i16("reach mode")?,
                        "moves" => moves = p.parse_bool()?,
                        "param" | "slot_param" => {
                            slot_param = p.parse_i16_param("reach slot param")?;
                        }
                        _ => return Ok(false),
                    }
                    Ok(true)
                })?;
                PrimitiveCall::Reach {
                    mode,
                    moves,
                    slot_param,
                }
            }
            "push_interaction" => {
                let mut menu = 0u8;
                let mut object_slot = LocalRef::Index(0);
                let mut priority = 0u8;
                let mut flags = 0u8;
                let mut icon_local = LocalRef::Index(0);
                // Where `object` is spelled as a local (`local[N]` or a local's name): the
                // VM reads a local only under flag 0x02, else param N.
                let mut object_local = None;
                self.parse_args(
                    "push_interaction",
                    &["menu", "object", "priority", "flags", "icon"],
                    |p, key| {
                        match key {
                            "menu" => menu = p.expect_u8("push_interaction menu")?,
                            "object" => {
                                let span = p.span();
                                let indexed =
                                    matches!(&p.peek().kind, TokenKind::Ident(s) if s == "local");
                                object_slot = p.parse_local_ref("push_interaction object")?;
                                object_local = (indexed
                                    || matches!(object_slot, LocalRef::Named(_)))
                                .then_some(span);
                            }
                            "priority" => priority = p.expect_u8("push_interaction priority")?,
                            "flags" => flags = p.expect_u8("push_interaction flags")?,
                            "icon" => {
                                icon_local = p.parse_local_ref("push_interaction icon local")?
                            }
                            _ => return Ok(false),
                        }
                        Ok(true)
                    },
                )?;
                if let Some(span) = object_local
                    && flags & 0x02 == 0
                {
                    return Err(Error::at(
                        span,
                        "push_interaction object names a local, which the VM reads only with \
                         flag 0x02 (without it, it reads the param of that number)",
                    ));
                }
                PrimitiveCall::PushInteraction {
                    menu,
                    object_slot,
                    priority,
                    flags,
                    icon_local,
                }
            }
            "find_best_object" => {
                let function = self.parse_function_index()?;
                let mut flags = 0u8;
                let mut origin = None;
                let mut saw_named = false;
                while self.eat(&TokenKind::Comma) {
                    if matches!(&self.peek().kind, TokenKind::Ident(_))
                        && self.peek_at(1).kind == TokenKind::Colon
                    {
                        saw_named = true;
                        let (k, kspan) = self.expect_ident("find_best_object option")?;
                        self.expect(&TokenKind::Colon, "':'")?;
                        match k.as_str() {
                            "flags" => flags = self.expect_u8("find_best_object flags")?,
                            "origin" => origin = Some(self.parse_operand()?),
                            other => {
                                return Err(Error::at(
                                    kspan,
                                    format!("unknown find_best_object parameter '{other}'"),
                                ));
                            }
                        }
                    } else {
                        if saw_named {
                            return Err(Error::at(
                                self.span(),
                                "positional argument cannot follow named arguments in find_best_object()",
                            ));
                        }
                        flags = self.expect_u8("find_best_object flags")?;
                    }
                }
                if origin.is_some() {
                    flags |= 8;
                }
                PrimitiveCall::FindBestObject {
                    function,
                    flags,
                    origin,
                }
            }
            "find_location" => {
                let mut mode = 0u8;
                let mut local = LocalRef::Index(0);
                let mut flags = 0u8;
                self.parse_args("find_location", &["mode", "flags", "local"], |p, key| {
                    match key {
                        "mode" => mode = p.expect_u8("find_location mode")?,
                        "local" => local = p.parse_local_ref("find_location local")?,
                        "flags" => flags = p.expect_u8("find_location flags")?,
                        _ => return Ok(false),
                    }
                    Ok(true)
                })?;
                PrimitiveCall::FindLocation { mode, local, flags }
            }
            "idle_for_input" => {
                let op = self.parse_operand()?;
                let OperandRef::Direct(direct) = op else {
                    return Err(Error::at(
                        span,
                        "idle_for_input() expects a parameter index (param[N] or integer N)",
                    ));
                };
                if direct.scope != 9 && direct.scope != 7 {
                    return Err(Error::at(
                        span,
                        "idle_for_input() expects a parameter index (param[N] or integer N)",
                    ));
                }
                let allow_push = if self.eat(&TokenKind::Comma) {
                    self.expect_u16("allow_push flag")?
                } else {
                    0
                };
                PrimitiveCall::IdleForInput {
                    param_index: direct.index,
                    allow_push,
                }
            }
            "remove_object" => {
                let target = match &self.peek().kind {
                    TokenKind::Int(_) => self.expect_u16("remove_object target")?,
                    TokenKind::Ident(s) => {
                        let name = s.clone();
                        let tspan = self.span();
                        self.bump();
                        match name.as_str() {
                            "me" | "self" => 0,
                            "stack_obj" => 1,
                            other => {
                                return Err(Error::at(
                                    tspan,
                                    format!(
                                        "unknown remove_object target '{other}' (expected me, stack_obj, 0, 1, or 2)"
                                    ),
                                ));
                            }
                        }
                    }
                    other => {
                        return Err(Error::at(
                            self.span(),
                            format!("expected remove_object target, found {other:?}"),
                        ));
                    }
                };
                let mut flags = 0u8;
                while self.eat(&TokenKind::Comma) {
                    if matches!(&self.peek().kind, TokenKind::Ident(_))
                        && self.peek_at(1).kind == TokenKind::Colon
                    {
                        let (k, kspan) = self.expect_ident("remove_object option")?;
                        self.expect(&TokenKind::Colon, "':'")?;
                        match k.as_str() {
                            "flags" => flags |= self.expect_u8("remove_object flags")?,
                            "no_yield" => {
                                if self.parse_bool()? {
                                    flags |= 1;
                                }
                            }
                            "skip_resets" => {
                                if self.parse_bool()? {
                                    flags |= 2;
                                }
                            }
                            other => {
                                return Err(Error::at(
                                    kspan,
                                    format!("unknown remove_object parameter '{other}'"),
                                ));
                            }
                        }
                    } else {
                        flags = self.expect_u8("remove_object flags")?;
                    }
                }
                PrimitiveCall::RemoveObject { target, flags }
            }
            "run_functional_tree" => {
                let function = self.parse_function_index()?;
                let mut change_icon = false;
                if self.eat(&TokenKind::Comma) {
                    if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "change_icon")
                        && self.peek_at(1).kind == TokenKind::Colon
                    {
                        self.bump();
                        self.bump();
                    }
                    change_icon = self.parse_bool()?;
                }
                PrimitiveCall::RunFunctionalTree {
                    function,
                    change_icon,
                }
            }
            "play_sound" => {
                let sound_id = self.expect_u16("FWAV sound id")?;
                let mut flags = 0u8;
                if self.eat(&TokenKind::Comma) {
                    if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "flags")
                        && self.peek_at(1).kind == TokenKind::Colon
                    {
                        self.bump();
                        self.bump();
                        flags = self.expect_u8("play_sound flags")?;
                    } else if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "stack_obj") {
                        self.bump();
                        if self.eat(&TokenKind::Colon) {
                            flags = if self.parse_bool()? { 2 } else { 0 };
                        } else {
                            flags = 2;
                        }
                    } else {
                        flags = if self.parse_bool()? { 2 } else { 0 };
                    }
                }
                PrimitiveCall::PlaySound { sound_id, flags }
            }
            "alter_budget" => {
                let amount = self.parse_operand()?;
                let mut category = 0u8;
                let mut flags = 0u8;
                while self.eat(&TokenKind::Comma) {
                    let (k, kspan) = self.expect_ident("alter_budget option")?;
                    self.expect(&TokenKind::Colon, "':'")?;
                    match k.as_str() {
                        "category" => category = self.expect_u8("budget category")?,
                        "flags" => flags |= self.expect_u8("alter_budget flags")?,
                        "test_only" => {
                            if self.parse_bool()? {
                                flags |= 1;
                            }
                        }
                        "income" => {
                            if self.parse_bool()? {
                                flags |= 2;
                            }
                        }
                        other => {
                            return Err(Error::at(
                                kspan,
                                format!("unknown alter_budget parameter '{other}'"),
                            ));
                        }
                    }
                }
                PrimitiveCall::AlterBudget {
                    amount,
                    category,
                    flags,
                }
            }
            "relationship" => {
                let mut column = 0u8;
                let mut direction = 0u8;
                let mut flags = 0u8;
                let mut local = LocalRef::Index(0);
                let mut value: Option<OperandRef> = None;
                let mut value_const: Option<String> = None;
                self.parse_args(
                    "relationship",
                    &["column", "dir", "flags", "value", "local"],
                    |p, key| {
                        match key {
                            "column" | "col" => column = p.expect_u8("relationship column")?,
                            "dir" | "direction" => {
                                direction = p.expect_u8("relationship direction")?;
                            }
                            "flags" => flags = p.expect_u8("relationship flags")?,
                            "local" => local = p.parse_local_ref("relationship local")?,
                            "value" => {
                                value_const = p.peek_const_name();
                                value = Some(p.parse_operand()?);
                            }
                            _ => return Ok(false),
                        }
                        Ok(true)
                    },
                )?;
                let value = value
                    .ok_or_else(|| Error::at(span, "relationship() requires a 'value' operand"))?;
                // Without flag 4 the primitive stores the number into `value:`.
                if let Some(name) = value_const
                    && flags & 4 == 0
                {
                    return Err(Error::at(
                        span,
                        format!("'{name}' is a constant, so it cannot be assigned"),
                    ));
                }
                PrimitiveCall::Relationship {
                    column,
                    direction,
                    flags,
                    local,
                    value,
                }
            }
            "go_to_relative" => {
                let mut location = 0i8;
                let mut facing = 0u8;
                let mut options = 0u8;
                self.parse_args(
                    "go_to_relative",
                    &["location", "facing", "options"],
                    |p, key| {
                        match key {
                            "location" => location = p.expect_i8("go_to_relative location")?,
                            "facing" => facing = p.expect_u8("go_to_relative facing")?,
                            "options" | "flags" => {
                                options = p.expect_u8("go_to_relative options")?;
                            }
                            _ => return Ok(false),
                        }
                        Ok(true)
                    },
                )?;
                PrimitiveCall::GoToRelative {
                    location,
                    facing,
                    options,
                }
            }
            "run_tree_by_name" => {
                let mut table = 303u16;
                let mut index = 0u8;
                let mut mode = 2u8;
                let mut global = false;
                self.parse_args(
                    "run_tree_by_name",
                    &["table", "index", "mode", "global"],
                    |p, key| {
                        match key {
                            "table" => table = p.expect_u16("run_tree_by_name table")?,
                            "index" => index = p.expect_u8("run_tree_by_name string index")?,
                            "mode" => mode = p.expect_u8("run_tree_by_name mode")?,
                            "global" => global = p.parse_bool()?,
                            _ => return Ok(false),
                        }
                        Ok(true)
                    },
                )?;
                PrimitiveCall::RunTreeByName {
                    table,
                    index,
                    mode,
                    global,
                }
            }
            "stop_all_sounds" => {
                let use_stack_object = if self.peek().kind != TokenKind::RParen {
                    self.parse_bool()?
                } else {
                    false
                };
                PrimitiveCall::StopAllSounds { use_stack_object }
            }
            "set_motive_change" => {
                let motive = self.parse_motive_id()?;
                self.expect(&TokenKind::Comma, "','")?;
                let delta_per_hour = self.parse_operand()?;
                self.expect(&TokenKind::Comma, "','")?;
                let stop_at = self.parse_operand()?;
                PrimitiveCall::SetMotiveChange {
                    motive,
                    delta_per_hour,
                    stop_at,
                }
            }
            "clear_motive_changes" => PrimitiveCall::ClearMotiveChanges,
            "set_to_next" => {
                let mode = self.parse_set_to_next_mode()?;
                let mut guid = 0u32;
                let mut dest = None;
                let mut local = LocalRef::Index(0);
                let mut saw_named = false;
                while self.eat(&TokenKind::Comma) {
                    if matches!(&self.peek().kind, TokenKind::Ident(_))
                        && self.peek_at(1).kind == TokenKind::Colon
                    {
                        saw_named = true;
                        let (k, kspan) = self.expect_ident("set_to_next option")?;
                        self.expect(&TokenKind::Colon, "':'")?;
                        match k.as_str() {
                            "guid" => guid = self.expect_u32("GUID")?,
                            "dest" | "into" => dest = Some(self.parse_target_operand()?),
                            "local" => local = self.parse_local_ref("set_to_next local")?,
                            other => {
                                return Err(Error::at(
                                    kspan,
                                    format!("unknown set_to_next parameter '{other}'"),
                                ));
                            }
                        }
                    } else {
                        if saw_named {
                            return Err(Error::at(
                                self.span(),
                                "positional argument cannot follow named arguments in set_to_next()",
                            ));
                        }
                        guid = self.expect_u32("GUID")?;
                    }
                }
                PrimitiveCall::SetToNext {
                    mode,
                    guid,
                    dest,
                    local,
                }
            }
            "create_object" => {
                let guid = self.expect_u32("object GUID")?;
                let mut mode = 5u8;
                let mut flags = 0u8;
                let mut local = LocalRef::Index(0);
                let mut positional = 0usize;
                let mut saw_named = false;
                while self.eat(&TokenKind::Comma) {
                    if matches!(&self.peek().kind, TokenKind::Ident(_))
                        && self.peek_at(1).kind == TokenKind::Colon
                    {
                        saw_named = true;
                        let (k, kspan) = self.expect_ident("create_object option")?;
                        self.expect(&TokenKind::Colon, "':'")?;
                        match k.as_str() {
                            "mode" => mode = self.parse_create_mode()?,
                            "flags" => flags = self.expect_u8("create_object flags")?,
                            "local" => local = self.parse_local_ref("create_object local")?,
                            other => {
                                return Err(Error::at(
                                    kspan,
                                    format!("unknown create_object parameter '{other}'"),
                                ));
                            }
                        }
                    } else {
                        if saw_named {
                            return Err(Error::at(
                                self.span(),
                                "positional argument cannot follow named arguments in create_object()",
                            ));
                        }
                        match positional {
                            0 => mode = self.parse_create_mode()?,
                            1 => flags = self.expect_u8("create_object flags")?,
                            2 => local = self.parse_local_ref("create_object local")?,
                            _ => {
                                return Err(Error::at(
                                    self.span(),
                                    "too many positional arguments to create_object()",
                                ));
                            }
                        }
                        positional += 1;
                    }
                }
                PrimitiveCall::CreateObject {
                    guid,
                    mode,
                    flags,
                    local,
                }
            }
            "dialog" => {
                let mut kind = 0u8;
                let mut message = StringRef::Index(0);
                let mut title = StringRef::Index(0);
                let mut button1 = StringRef::Index(0);
                let mut button2 = StringRef::Index(0);
                let mut button3 = StringRef::Index(0);
                let mut mode4_str = StringRef::Index(0);
                let mut flags = 0u8;
                self.parse_args(
                    "dialog",
                    &[
                        "kind", "message", "flags", "title", "button1", "button2", "button3",
                    ],
                    |p, key| {
                        match key {
                            "kind" => kind = p.parse_dialog_kind()?,
                            "message" | "text" => {
                                message = p.parse_string_ref("dialog message index")?;
                            }
                            "title" => title = p.parse_string_ref("dialog title index")?,
                            "button1" => button1 = p.parse_string_ref("dialog button1 index")?,
                            "button2" => button2 = p.parse_string_ref("dialog button2 index")?,
                            "button3" => button3 = p.parse_string_ref("dialog button3 index")?,
                            "mode4_str" | "icon_str" => {
                                mode4_str = p.parse_string_ref("dialog mode4 string index")?;
                            }
                            "flags" => flags |= p.expect_u8("dialog flags")?,
                            "inform" => {
                                if p.parse_bool()? {
                                    flags |= 1;
                                }
                            }
                            "non_modal" => {
                                if p.parse_bool()? {
                                    flags |= 0x80;
                                }
                            }
                            "icon_mode" => {
                                let value_span = p.span();
                                let mode = p.expect_u8("dialog icon_mode")?;
                                if mode > 7 {
                                    return Err(Error::at(
                                        value_span,
                                        "dialog icon_mode must be in 0..=7",
                                    ));
                                }
                                flags = (flags & !(7 << 1)) | (mode << 1);
                            }
                            "temp" => {
                                let value_span = p.span();
                                let t = p.expect_u8("dialog temp index")?;
                                if t > 7 {
                                    return Err(Error::at(
                                        value_span,
                                        "dialog temp must be in 0..=7",
                                    ));
                                }
                                flags = (flags & !(7 << 4)) | (t << 4);
                            }
                            _ => return Ok(false),
                        }
                        Ok(true)
                    },
                )?;
                PrimitiveCall::Dialog {
                    kind,
                    message,
                    title,
                    button1,
                    button2,
                    button3,
                    mode4_str,
                    flags,
                }
            }
            "animate" => {
                let mut clip_id = 0u16;
                let mut table = 0u8;
                let mut flags = 0u8;
                let mut events = 0i8;
                let mut local_index = LocalRef::Index(0);
                let mut positional = 0usize;
                while self.peek().kind != TokenKind::RParen {
                    if matches!(&self.peek().kind, TokenKind::Ident(_))
                        && self.peek_at(1).kind == TokenKind::Colon
                    {
                        let (k, kspan) = self.expect_ident("animate option")?;
                        self.expect(&TokenKind::Colon, "':'")?;
                        match k.as_str() {
                            "clip" => clip_id = self.expect_u16("clip id")?,
                            "table" => table = self.expect_u8("animation table")?,
                            "flags" => flags = self.expect_u8("animation flags")?,
                            "events" => events = self.expect_i8("animation event count")?,
                            "local" => local_index = self.parse_local_ref("event local")?,
                            other => {
                                return Err(Error::at(
                                    kspan,
                                    format!("unknown animate parameter '{other}'"),
                                ));
                            }
                        }
                    } else {
                        match positional {
                            0 => clip_id = self.expect_u16("clip id")?,
                            1 => table = self.expect_u8("animation table")?,
                            2 => flags = self.expect_u8("animation flags")?,
                            3 => events = self.expect_i8("animation event count")?,
                            4 => local_index = self.parse_local_ref("event local")?,
                            _ => {
                                return Err(Error::at(
                                    self.span(),
                                    "too many positional arguments to animate()",
                                ));
                            }
                        }
                        positional += 1;
                    }
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                PrimitiveCall::Animate {
                    clip_id,
                    table,
                    flags,
                    events,
                    local_index,
                }
            }
            "test_object_type" => {
                let mut guid = None;
                let mut object = None;
                self.parse_args("test_object_type", &["guid", "object"], |p, key| {
                    match key {
                        "guid" => guid = Some(p.expect_u32("GUID")?),
                        "object" => object = Some(p.parse_operand()?),
                        _ => return Ok(false),
                    }
                    Ok(true)
                })?;
                let guid =
                    guid.ok_or_else(|| Error::at(span, "test_object_type() requires a GUID"))?;
                let object = object.ok_or_else(|| {
                    Error::at(span, "test_object_type() requires an object operand")
                })?;
                PrimitiveCall::TestObjectType { guid, object }
            }
            "test_sim_interacting_with" => {
                let person = if self.peek().kind == TokenKind::RParen {
                    None
                } else if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "person")
                    && self.peek_at(1).kind == TokenKind::Colon
                {
                    self.bump();
                    self.bump();
                    Some(self.parse_operand()?)
                } else {
                    Some(self.parse_operand()?)
                };
                PrimitiveCall::TestSimInteractingWith { person }
            }
            "set_headline" => {
                let mut use_stack_object = false;
                let mut local = LocalRef::Index(0);
                let mut index = 0u8;
                let mut kind = 0u8;
                let mut duration = 0i16;
                let mut options = 0u16;
                self.parse_args(
                    "set_headline",
                    &["kind", "index", "duration", "options"],
                    |p, key| {
                        match key {
                            "kind" => kind = p.expect_u8("set_headline kind")?,
                            "index" => index = p.expect_u8("set_headline index")?,
                            "duration" => duration = p.expect_i16("set_headline duration")?,
                            "options" => options = p.expect_u16("set_headline options")?,
                            "stack_obj" => use_stack_object = p.parse_bool()?,
                            "local" => local = p.parse_local_ref("set_headline local")?,
                            _ => return Ok(false),
                        }
                        Ok(true)
                    },
                )?;
                PrimitiveCall::SetHeadline {
                    use_stack_object,
                    local,
                    index,
                    kind,
                    duration,
                    options,
                }
            }
            "drop_onto" => {
                let mut src = None;
                let mut dst = None;
                self.parse_args("drop_onto", &["src", "dst"], |p, key| {
                    match key {
                        "src" => src = Some(p.parse_slot_spec()?),
                        "dst" => dst = Some(p.parse_slot_spec()?),
                        _ => return Ok(false),
                    }
                    Ok(true)
                })?;
                let src = src.unwrap_or(SlotSpec::Literal(0));
                let dst = dst.unwrap_or(SlotSpec::Literal(0));
                PrimitiveCall::DropOnto { src, dst }
            }
            "notify_idle" => PrimitiveCall::NotifyIdle,
            "action_string" => {
                let mut table = 300u16;
                let mut index = 0u8;
                self.parse_args("action_string", &["table", "index"], |p, key| {
                    match key {
                        "table" => table = p.expect_u16("action_string table")?,
                        "index" => index = p.expect_u8("action_string index")?,
                        _ => return Ok(false),
                    }
                    Ok(true)
                })?;
                PrimitiveCall::ActionString { table, index }
            }
            "manage_inventory" => {
                let mut operation = 0u8;
                let mut kind = 0u8;
                let mut flags = 0u16;
                let mut guid = 0u32;
                self.parse_args(
                    "manage_inventory",
                    &["op", "kind", "flags", "guid"],
                    |p, key| {
                        match key {
                            "op" | "operation" => {
                                operation = p.expect_u8("manage_inventory operation")?;
                            }
                            "kind" => kind = p.expect_u8("manage_inventory kind")?,
                            "flags" => flags = p.expect_u16("manage_inventory flags")?,
                            "guid" => guid = p.expect_u32("manage_inventory guid")?,
                            _ => return Ok(false),
                        }
                        Ok(true)
                    },
                )?;
                PrimitiveCall::ManageInventory {
                    operation,
                    kind,
                    flags,
                    guid,
                }
            }
            "route" | "route_to" => {
                let mut slot = 0u16;
                let mut source = 1u16;
                let mut flags = 0u8;
                let mut positional = 0usize;
                while self.peek().kind != TokenKind::RParen {
                    if matches!(&self.peek().kind, TokenKind::Ident(_))
                        && self.peek_at(1).kind == TokenKind::Colon
                    {
                        let (k, kspan) = self.expect_ident("route option")?;
                        self.expect(&TokenKind::Colon, "':'")?;
                        match k.as_str() {
                            "slot" => slot = self.expect_u16("routing slot")?,
                            "source" => source = self.parse_route_source()?,
                            "flags" => flags = self.expect_u8("routing flags")?,
                            other => {
                                return Err(Error::at(
                                    kspan,
                                    format!("unknown route parameter '{other}'"),
                                ));
                            }
                        }
                    } else {
                        match positional {
                            0 => slot = self.expect_u16("routing slot")?,
                            1 => flags = self.expect_u8("routing flags")?,
                            2 => source = self.parse_route_source()?,
                            _ => {
                                return Err(Error::at(
                                    self.span(),
                                    "too many positional arguments to route_to()",
                                ));
                            }
                        }
                        positional += 1;
                    }
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                PrimitiveCall::RouteTo {
                    slot,
                    source,
                    flags,
                }
            }
            "snap" => {
                let mut slot = 0u16;
                let mut mode = 3u16;
                let mut flags = 0u8;
                self.parse_args("snap", &["slot", "flags", "mode"], |p, key| {
                    match key {
                        "slot" => slot = p.expect_u16("snap slot")?,
                        "mode" => mode = p.parse_snap_mode()?,
                        "flags" => flags = p.expect_u8("snap flags")?,
                        _ => return Ok(false),
                    }
                    Ok(true)
                })?;
                PrimitiveCall::Snap { slot, mode, flags }
            }
            other => {
                return Err(Error::at(span, format!("unknown primitive '{other}'")));
            }
        };
        self.expect(&TokenKind::RParen, "')'")?;
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "pad") {
            self.bump();
            let pad = self.parse_operand_pad()?;
            return Ok(PrimitiveCall::Padded {
                call: Box::new(prim),
                pad,
            });
        }
        Ok(prim)
    }
}
