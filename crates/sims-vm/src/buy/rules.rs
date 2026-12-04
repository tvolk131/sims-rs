//! Whether an object can be bought, picked up, deleted or sold, and for how much.

use super::*;

impl Interpreter<'_> {
    /// Starts placing a newly purchased catalog object of catalog master GUID
    /// `guid` (`0x486f5a` → `0x421986` → `0x4215e6` → `0x42231d` → `0x4226bc`).
    ///
    /// Returns `Ok(None)` without mutating `world` if the household cannot
    /// afford the item (`price > available_funds`). Otherwise creates the
    /// object (`0x440b2d`), wraps it in a `"Tile Cursor"` (`0x00000437`), and
    /// rotates the held object to `direction` (`0x422776`). Both start off
    /// the lot until [`Interpreter::buy_move`] places them under the pointer.
    ///
    /// The object is taken as armed from the Buy catalog
    /// ([`CatalogSource::Buy`]): [`Self::buy_start_from`] names the catalog.
    pub fn buy_start(
        &self,
        world: &mut World,
        guid: u32,
        level: i32,
        direction: i16,
    ) -> Result<Option<BuyCursor>, Fault> {
        self.buy_start_from(world, guid, level, direction, CatalogSource::Buy)
    }

    /// [`Self::buy_start`] for an object armed from `source`: its
    /// [`BuyCursor::keep_buying`] is [`Self::arm_class`]'s repeat flag, so
    /// an object armed from a Build Mode list always repeats.
    pub fn buy_start_from(
        &self,
        world: &mut World,
        guid: u32,
        level: i32,
        direction: i16,
        source: CatalogSource,
    ) -> Result<Option<BuyCursor>, Fault> {
        let fail = |object, trap| Fault {
            object,
            at: None,
            trap,
        };
        let words = self
            .machine(world, 0, 0, false)
            .definition_words(guid)
            .map_err(|trap| fail(0, trap))?;
        let price = i32::from(words[word::PRICE]);
        let budget_category = if words[BUILD_MODE_TYPE] != 0 { 7 } else { 6 };
        let facing_offset = words[FACING_OFFSET];
        let keep_buying = self.arm_class(world, guid, source)?.repeat;
        if price > 0 && price > available_funds(world) {
            return Ok(None);
        }
        let held = self.create(world, guid)?;
        let cursor = self.create_tile_cursor(world, held)?;
        let mut out = BuyCursor {
            cursor,
            held,
            guid,
            price,
            budget_category,
            facing_offset,
            keep_buying,
            valid: false,
            position: [-16, -16, level],
            container: None,
            origin: None,
            token: 0,
            placed_via_override: false,
        };
        self.buy_rotate(world, &mut out, direction)?;
        Ok(Some(out))
    }

    /// Resolves any part of a multi-tile object to its group lead (`+0x190`).
    pub fn lead_object(&self, world: &World, id: u16) -> u16 {
        world
            .objects
            .get(&id)
            .and_then(|o| o.multipart.as_ref())
            .and_then(|m| u16::try_from(m.parent).ok())
            .filter(|&parent| parent != 0 && world.objects.contains_key(&parent))
            .unwrap_or(id)
    }

    /// Returns whether `id` is a reserved, sentinel, person, or global
    /// controller object that must never be picked up or deleted even when
    /// `move_objects` is enabled.
    fn is_reserved_or_unpickable(&self, world: &World, id: u16) -> Result<bool, Fault> {
        if id == 0 || world.indicators.contains(&id) {
            return Ok(true);
        }
        let Some(obj) = world.objects.get(&id) else {
            return Ok(true);
        };
        if obj.person.is_some()
            || obj.guid == TILE_CURSOR_GUID
            || obj.guid == crate::WALL_CURSOR_GUID
            || obj.guid == COMEANDSEE_GUID
        {
            return Ok(true);
        }
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let words = self.words(world, id).map_err(fail)?;
        // OBJD word 9 == 7 (system/controller) or word 42 != 0 (global controller).
        Ok(words[word::TYPE] == 7 || words[42] != 0)
    }

    /// Checks that `id` (or every part of its multi-tile group) lands strictly
    /// inside lot interior bounds (`1..size - 1`) on `level in 1..=2`.
    pub(super) fn all_parts_within_lot_bounds(
        &self,
        world: &World,
        id: u16,
        pos: [i32; 2],
        level: i32,
    ) -> Result<bool, Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        if !on_lot(pos) {
            return Ok(false);
        }
        let Some(selected) = world
            .objects
            .get(&id)
            .and_then(|o| o.multipart.as_ref())
            .map(|m| m.offset)
        else {
            return Ok((1..=2).contains(&level) && inside_placement_bounds(world, pos));
        };
        let origin = [
            pos[0].wrapping_sub(selected[0].wrapping_mul(16)),
            pos[1].wrapping_sub(selected[1].wrapping_mul(16)),
        ];
        let origin_level = level.wrapping_sub(selected[2]);
        for part in self.parts(world, id).map_err(fail)? {
            let Some(offset) = world
                .objects
                .get(&part)
                .and_then(|o| o.multipart.as_ref())
                .map(|m| m.offset)
            else {
                return Ok(false);
            };
            let at = [
                origin[0].wrapping_add(offset[0].wrapping_mul(16)),
                origin[1].wrapping_add(offset[1].wrapping_mul(16)),
            ];
            let part_level = origin_level.wrapping_add(offset[2]);
            if !(1..=2).contains(&part_level) || !inside_placement_bounds(world, at) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Cursor fit check for Buy Mode: delegates to [`Self::fits`] normally, or
    /// enforces strict lot interior bounds + valid floor level when
    /// `self.move_objects` is enabled.
    pub(super) fn cursor_fits_for_buy(
        &self,
        world: &mut World,
        cursor: u16,
        pos: [i32; 2],
        level: i32,
    ) -> Result<bool, Fault> {
        if self.move_objects {
            self.all_parts_within_lot_bounds(world, cursor, pos, level)
        } else {
            self.fits(world, cursor, pos, level)
        }
    }

    /// Returns whether `(tx, ty, level)` carries `PORTAL_TILE` due to another
    /// portal (or pre-existing flag) rather than only `exclude_parts` sitting
    /// on that tile in place (e.g. during `buy_put_if_fits`).
    fn tile_has_other_portal(
        &self,
        world: &World,
        exclude_parts: &[u16],
        tx: i8,
        ty: i8,
        level: i32,
    ) -> Result<bool, Fault> {
        let fail = |trap| Fault {
            object: exclude_parts.first().copied().unwrap_or(0),
            at: None,
            trap,
        };
        let flags = crate::placement::tile_flags(world, tx, ty, level).map_err(fail)?;
        if (flags & crate::placement::PORTAL_TILE) == 0 {
            return Ok(false);
        }
        let mut self_on_tile = false;
        for &part in exclude_parts {
            if let Some(obj) = world.objects.get(&part)
                && obj.position[0] >= 0
                && obj.position[1] >= 0
                && (obj.position[0] >> 4) == i32::from(tx)
                && (obj.position[1] >> 4) == i32::from(ty)
                && obj.position[2] == level
                && self.is_portal_object(world, part)?
            {
                self_on_tile = true;
                break;
            }
        }
        if !self_on_tile {
            return Ok(true);
        }
        for (&other_id, other) in &world.objects {
            if exclude_parts.contains(&other_id) || other.position[0] < 0 || other.position[1] < 0 {
                continue;
            }
            if (other.position[0] >> 4) == i32::from(tx)
                && (other.position[1] >> 4) == i32::from(ty)
                && other.position[2] == level
                && self.is_portal_object(world, other_id)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Bounds-checked ground placement fallback used only when
    /// `self.move_objects` is enabled: still requires tile-centred coordinates
    /// (`(x & 15) == 8 && (y & 15) == 8`), `level in 1..=2`, every part of the
    /// object strictly inside `1..size - 1`, and rejects overlapping two
    /// doors/portals onto the same tile so `PORTAL_TILE` invariants hold.
    pub(super) fn user_test_place_ground_override(
        &self,
        world: &World,
        id: u16,
        pos: [i32; 2],
        level: i32,
    ) -> Result<bool, Fault> {
        if (pos[0] & 0x0f) != 8 || (pos[1] & 0x0f) != 8 {
            return Ok(false);
        }
        if !self.all_parts_within_lot_bounds(world, id, pos, level)? {
            return Ok(false);
        }
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let is_group = world
            .objects
            .get(&id)
            .is_some_and(|o| o.multipart.is_some());
        if !is_group {
            if self.is_portal_object(world, id)?
                && self.tile_has_other_portal(
                    world,
                    &[id],
                    (pos[0] >> 4) as i8,
                    (pos[1] >> 4) as i8,
                    level,
                )?
            {
                return Ok(false);
            }
            return Ok(true);
        }
        let selected = world
            .objects
            .get(&id)
            .and_then(|o| o.multipart.as_ref())
            .map(|m| m.offset)
            .unwrap_or([0; 3]);
        let origin = [
            pos[0].wrapping_sub(selected[0].wrapping_mul(16)),
            pos[1].wrapping_sub(selected[1].wrapping_mul(16)),
        ];
        let origin_level = level.wrapping_sub(selected[2]);
        let parts = self.parts(world, id).map_err(fail)?;
        for &part in &parts {
            if !self.is_portal_object(world, part)? {
                continue;
            }
            let Some(offset) = world
                .objects
                .get(&part)
                .and_then(|o| o.multipart.as_ref())
                .map(|m| m.offset)
            else {
                return Ok(false);
            };
            let at = [
                origin[0].wrapping_add(offset[0].wrapping_mul(16)),
                origin[1].wrapping_add(offset[1].wrapping_mul(16)),
            ];
            let part_level = origin_level.wrapping_add(offset[2]);
            if self.tile_has_other_portal(
                world,
                &parts,
                (at[0] >> 4) as i8,
                (at[1] >> 4) as i8,
                part_level,
            )? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether `id` (or its multi-tile group) can be picked up with the Buy
    /// Mode Hand Tool: [`Self::pick_up_check`] without the reason.
    pub fn can_pick_up(&self, world: &World, id: u16) -> Result<bool, Fault> {
        Ok(self.pick_up_check(world, id)?.is_ok())
    }

    /// Checks `cTSObject::CanPickUp` (`0x4352e8`) on every part of `id`'s
    /// group (`cTSMultiTileObject::CanPickUp`, `0x422fc9`: from the lead
    /// `+0x190` along `+0x18c`, stopping at the first refusal), and returns
    /// the refusal with the code 1.91 leaves in `0x6e4acc`.
    ///
    /// Each part, in 1.91's order:
    ///
    /// 1. With the placement bypass flag at `0x6e4ad4`
    ///    ([`Interpreter::move_objects`]) set, passes at once: no flag, use,
    ///    child or tile check (`0x4352fa`, `0x435306`).
    /// 2. Data word 43 (`+0xa0`) bit `0x02` clear refuses with
    ///    [`BuyRefusal::NotMovable`] (`0x25`).
    /// 3. Data word 62 (`+0xc6`) above 0 or data word 8 (`+0x5a`) bit `0x20`
    ///    refuses with [`BuyRefusal::InUse`] (`0x26`).
    /// 4. The objects in its slots, last slot first down to slot 1 (slot 0
    ///    is never asked), must pass the same check (their virtual `+0x68`);
    ///    the first that refuses ends the check with its own reason.
    /// 5. A tile on the lot whose ground-level flags have bit `0x20` refuses
    ///    with [`BuyRefusal::LockedTile`] (`0x27`).
    ///
    /// Before 1.91's checks the port refuses persons, indicators, the
    /// cursors and controllers ([`BuyRefusal::Uncoded`]) even with the
    /// bypass set: 1.91 has no such test (persons use the base
    /// `0x4352e8`, vtable `0x667378`), but its Hand Tool never offers them.
    pub fn pick_up_check(&self, world: &World, id: u16) -> Result<Result<(), BuyRefusal>, Fault> {
        let mut visited = BTreeSet::new();
        self.pick_up_group(world, id, &mut visited)
    }

    fn pick_up_group(
        &self,
        world: &World,
        id: u16,
        visited: &mut BTreeSet<u16>,
    ) -> Result<Result<(), BuyRefusal>, Fault> {
        let lead = self.lead_object(world, id);
        if !visited.insert(lead) {
            return Ok(Ok(()));
        }
        let Some(lead_obj) = world.objects.get(&lead) else {
            return Ok(Err(BuyRefusal::Uncoded));
        };
        if self.is_reserved_or_unpickable(world, lead)? {
            return Ok(Err(BuyRefusal::Uncoded));
        }
        let fail = |trap| Fault {
            object: lead,
            at: None,
            trap,
        };
        let parts = if lead_obj.multipart.is_some() {
            self.parts(world, lead).map_err(fail)?
        } else {
            vec![lead]
        };
        for part in parts {
            if let Err(refusal) = self.pick_up_part(world, part, visited)? {
                return Ok(Err(refusal));
            }
        }
        Ok(Ok(()))
    }

    /// One part's `0x4352e8`, the port's reserved guard first.
    fn pick_up_part(
        &self,
        world: &World,
        part: u16,
        visited: &mut BTreeSet<u16>,
    ) -> Result<Result<(), BuyRefusal>, Fault> {
        let fail = |trap| Fault {
            object: part,
            at: None,
            trap,
        };
        let Some(obj) = world.objects.get(&part) else {
            return Ok(Err(BuyRefusal::Uncoded));
        };
        if self.is_reserved_or_unpickable(world, part)? {
            return Ok(Err(BuyRefusal::Uncoded));
        }
        // `0x4352fa`/`0x435306`: the bypass passes before every check.
        if self.move_objects {
            return Ok(Ok(()));
        }
        let data = |index: usize| obj.data.get(index).copied().unwrap_or(0);
        if data(DATA_BUY_FLAGS) & 0x02 == 0 {
            return Ok(Err(BuyRefusal::NotMovable));
        }
        if data(DATA_USE_COUNT) > 0 || data(DATA_PLACEMENT_FLAGS) & 0x20 != 0 {
            return Ok(Err(BuyRefusal::InUse));
        }
        // Slot `count - 1` down to slot 1.
        let children: Vec<u16> = occupants(world, obj).rev().collect();
        for child in children {
            if let Err(refusal) = self.pick_up_group(world, child, visited)? {
                return Ok(Err(refusal));
            }
        }
        let tx = obj.position[0] >> 4;
        let ty = obj.position[1] >> 4;
        let size = i32::from(world.size);
        if (0..size).contains(&tx) && (0..size).contains(&ty) {
            let flags = crate::placement::tile_flags(world, tx as i8, ty as i8, 1).map_err(fail)?;
            if flags & 0x20 != 0 {
                return Ok(Err(BuyRefusal::LockedTile));
            }
        }
        Ok(Ok(()))
    }

    /// Whether `id` (or its multi-tile group) can be sold or deleted in Buy
    /// Mode: [`Self::delete_check`] without the reason.
    pub fn can_delete(&self, world: &World, id: u16) -> Result<bool, Fault> {
        Ok(self.delete_check(world, id)?.is_ok())
    }

    /// Checks `cTSObject::CanDelete` (`0x435440`) on every part of `id`'s
    /// group (`cTSMultiTileObject::CanDelete`, `0x423122`), and returns the
    /// refusal with the code 1.91 leaves in `0x6e4acc`.
    ///
    /// Each part must pass [`Self::pick_up_check`]'s part check (whose
    /// refusal it returns), have data word 43 bit `0x08`, and have no
    /// object in slots 1 and up; the last two refuse with
    /// [`BuyRefusal::Uncoded`], as `0x435440` sets no code. With the
    /// placement bypass flag at `0x6e4ad4` set, 1.91 passes a part at once
    /// (`0x435440`, `0x43544c`), occupied slots included: the sale's
    /// record keeps the slot tree ([`Self::buy_sell`],
    /// [`Self::sell_wall_object`]), so Undo puts the occupants back. The
    /// port's reserved guard comes first, as in [`Self::pick_up_check`],
    /// and still refuses with the bypass on.
    pub fn delete_check(&self, world: &World, id: u16) -> Result<Result<(), BuyRefusal>, Fault> {
        let lead = self.lead_object(world, id);
        let Some(lead_obj) = world.objects.get(&lead) else {
            return Ok(Err(BuyRefusal::Uncoded));
        };
        if self.is_reserved_or_unpickable(world, lead)? {
            return Ok(Err(BuyRefusal::Uncoded));
        }
        let fail = |trap| Fault {
            object: lead,
            at: None,
            trap,
        };
        let parts = if lead_obj.multipart.is_some() {
            self.parts(world, lead).map_err(fail)?
        } else {
            vec![lead]
        };
        let mut visited = BTreeSet::new();
        for part in parts {
            if let Err(refusal) = self.pick_up_part(world, part, &mut visited)? {
                return Ok(Err(refusal));
            }
            let Some(obj) = world.objects.get(&part) else {
                return Ok(Err(BuyRefusal::Uncoded));
            };
            if !self.move_objects && obj.data.get(DATA_BUY_FLAGS).copied().unwrap_or(0) & 0x08 == 0
            {
                return Ok(Err(BuyRefusal::Uncoded));
            }
            if !self.move_objects && occupants(world, obj).next().is_some() {
                return Ok(Err(BuyRefusal::Uncoded));
            }
        }
        Ok(Ok(()))
    }

    /// Computes the resale/depreciation value of `id` (`0x43219a`, the same
    /// reading as the statistics' `crate::daily::value`): `data[41]`
    /// (`+0x9c`) of the object, or of its lead for a multi-tile group, halved
    /// toward zero when `data[15]` (`+0x68`, broken) is set on any tile of the
    /// group. A grouped definition (word 10 != 0) on an object that is not a
    /// multi-tile part is worth 0 (`0x4321c8`).
    pub fn resale_value(&self, world: &World, id: u16) -> Result<i32, Fault> {
        let Some(object) = world.objects.get(&id) else {
            return Ok(0);
        };
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let definition = crate::interpreter::object_definition(self.catalog, world, object.guid)
            .ok_or_else(|| Trap::invalid(format!("object {id} has no definition")))
            .map_err(fail)?;
        let words = self
            .program
            .definition(definition.resource, definition.chunk)
            .ok_or_else(|| Trap::invalid(format!("object {id} has no definition words")))
            .map_err(fail)?;
        crate::daily::value(world, words, id)
            .map(i32::from)
            .map_err(fail)
    }

    /// The catalog master definition words of object `id` (`0x45728d`), or
    /// `None` for a tile of a group without a master.
    pub(super) fn catalog_master_words(
        &self,
        world: &World,
        id: u16,
    ) -> Result<Option<&[i16; crate::program::DEFINITION_WORDS]>, Fault> {
        let fail = |trap| Fault {
            object: id,
            at: None,
            trap,
        };
        let guid = world
            .objects
            .get(&id)
            .map(|o| o.guid)
            .ok_or_else(|| Trap::invalid(format!("object {id} is gone")))
            .map_err(fail)?;
        let definition = crate::interpreter::object_definition(self.catalog, world, guid)
            .ok_or_else(|| Trap::invalid(format!("object {id} has no definition")))
            .map_err(fail)?;
        self.program
            .master_definition(definition.resource, definition.chunk)
            .map_err(|e| fail(Trap::invalid(e)))
    }

    /// The build-object list (`0x485870`) the catalog master of object `id`
    /// is in: its build type (`+0x8a`, 1..=7) when its room word (`+0x4e`) is
    /// 0, else `None`. Arming (`0x4878f3`) and pickup (`0x487ae6`) choose the
    /// tool's state from it; a tile without a catalog master is in no list.
    pub fn build_list(&self, world: &World, id: u16) -> Result<Option<i16>, Fault> {
        let Some(master) = self.catalog_master_words(world, id)? else {
            return Ok(None);
        };
        let kind = master[BUILD_MODE_TYPE];
        Ok((master[ROOM_SORT] == 0 && (1..=7).contains(&kind)).then_some(kind))
    }

    /// How selling the picked-up object `id` refunds its value
    /// ([`SellRefund`], `0x487ae6` with the lists of `0x485870`;
    /// [`ToolClass::picked_up`]).
    pub fn sell_refund_mode(&self, world: &World, id: u16) -> Result<SellRefund, Fault> {
        Ok(self.pick_up_class(world, id)?.sell_refund())
    }

    /// The class the tool takes the picked-up object `id` for (`0x487ae6`):
    /// by the build list its catalog master is in ([`Self::build_list`]).
    pub fn pick_up_class(&self, world: &World, id: u16) -> Result<ToolClass, Fault> {
        Ok(ToolClass::picked_up(self.build_list(world, id)?))
    }

    /// The words of the definition `guid` resolves to, as a tree's
    /// definition lookups find them.
    fn words_of(
        &self,
        world: &World,
        guid: u32,
    ) -> Result<&[i16; crate::program::DEFINITION_WORDS], Fault> {
        let fail = |trap| Fault {
            object: 0,
            at: None,
            trap,
        };
        let definition = crate::interpreter::object_definition(self.catalog, world, guid)
            .ok_or_else(|| {
                fail(Trap::invalid(format!(
                    "no definition for GUID 0x{guid:08X}"
                )))
            })?;
        self.program
            .definition(definition.resource, definition.chunk)
            .ok_or_else(|| {
                fail(Trap::invalid(format!(
                    "resource {} has no OBJD #{}",
                    definition.resource, definition.chunk
                )))
            })
    }

    /// The build list (`0x485870`) the definition of `guid` is in: its
    /// build type (`+0x8a`, 1..=7) when its room word (`+0x4e`) is 0.
    ///
    /// Only the definition `guid` resolves to is tested. The constructor
    /// adds the GUID of every qualifying registration, so for a GUID
    /// registered more than once the two can differ (as for
    /// [`Self::build_list`]).
    pub fn build_list_of(&self, world: &World, guid: u32) -> Result<Option<i16>, Fault> {
        let words = self.words_of(world, guid)?;
        let kind = words[BUILD_MODE_TYPE];
        Ok((words[ROOM_SORT] == 0 && (1..=7).contains(&kind)).then_some(kind))
    }

    /// The class the tool takes the catalog object `guid` for when armed
    /// from `source` (`0x4878f3`; [`ToolClass::armed`], then
    /// [`ToolClass::with_word_96`] with the tutorial global 26).
    ///
    /// From a build list, `guid` takes the list its definition is in
    /// ([`Self::build_list_of`]); one in no list is taken as a Buy catalog
    /// row, where 1.91, given an index outside every list, holds nothing.
    pub fn arm_class(
        &self,
        world: &World,
        guid: u32,
        source: CatalogSource,
    ) -> Result<ToolClass, Fault> {
        let words = self.words_of(world, guid)?;
        let list = match source {
            CatalogSource::Build => self.build_list_of(world, guid)?,
            CatalogSource::Buy => None,
        };
        let tutorial = world.globals.get(TUTORIAL_GLOBAL).copied().unwrap_or(0);
        Ok(ToolClass::armed(list, true).with_word_96(words[KEEP_BUYING], tutorial))
    }

    /// The money selling the picked-up object `id` returns: its
    /// [`Self::resale_value`] under its [`Self::sell_refund_mode`]
    /// (`0x487e71..0x487eac`).
    pub fn sell_refund(&self, world: &World, id: u16) -> Result<i32, Fault> {
        let raw = self.resale_value(world, id)?;
        Ok(self.sell_refund_mode(world, id)?.refund(raw))
    }

    /// Captures the placement snapshot of `id` and all recursively contained
    /// surface children (`0x48ba19`).
    pub(super) fn capture_placement(
        &self,
        world: &mut World,
        id: u16,
    ) -> Result<BuyPlacement, Fault> {
        let mut visited = BTreeSet::new();
        self.capture_placement_inner(world, id, &mut visited)
    }

    fn capture_placement_inner(
        &self,
        world: &mut World,
        id: u16,
        visited: &mut BTreeSet<u16>,
    ) -> Result<BuyPlacement, Fault> {
        let lead = self.lead_object(world, id);
        visited.insert(lead);
        let fail = |trap| Fault {
            object: lead,
            at: None,
            trap,
        };
        let place = capture(world, lead).map_err(fail)?;
        let (guid, facing, is_group) = {
            let obj = world
                .objects
                .get(&lead)
                .ok_or_else(|| fail(Trap::native(10, "missing object for placement capture")))?;
            (
                obj.guid,
                obj.data
                    .get(DATA_FACING)
                    .copied()
                    .unwrap_or(0)
                    .rem_euclid(8),
                obj.multipart.is_some(),
            )
        };
        let container = place.container.and_then(|cid| {
            (place.slot >= 0).then_some((cid, i16::try_from(place.slot).unwrap_or(0)))
        });
        let parts = if is_group {
            self.parts(world, lead).map_err(fail)?
        } else {
            vec![lead]
        };
        let mut child_ids = Vec::new();
        for part in parts {
            if let Some(obj) = world.objects.get(&part) {
                for slot in obj.slots.iter().skip(1) {
                    if let Ok(cid) = u16::try_from(slot.object)
                        && cid != 0
                        && world.objects.contains_key(&cid)
                    {
                        let child_lead = self.lead_object(world, cid);
                        if !visited.contains(&child_lead) {
                            child_ids.push(child_lead);
                        }
                    }
                }
            }
        }
        let mut children = Vec::with_capacity(child_ids.len());
        for cid in child_ids {
            if !visited.contains(&cid) {
                children.push(self.capture_placement_inner(world, cid, visited)?);
            }
        }
        Ok(BuyPlacement {
            object: lead,
            guid,
            position: [place.position[0], place.position[1], place.level],
            facing,
            container,
            children,
        })
    }
}

/// The registered objects in `obj`'s slots 1 and up, in slot order: the
/// occupant word (`+0x10`) of each 0x24-byte record looked up in the object
/// registry (`id > 0`, `0x40743b`). Slot 0 is never asked.
fn occupants<'a>(
    world: &'a World,
    obj: &'a sims_sim::Object,
) -> impl DoubleEndedIterator<Item = u16> + 'a {
    obj.slots.iter().skip(1).filter_map(move |slot| {
        u16::try_from(slot.object)
            .ok()
            .filter(|&id| id != 0 && world.objects.contains_key(&id))
    })
}
