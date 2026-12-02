//! Special panels in the end-of-update pass: drawing an open panel's preview, and the modal dispatch by panel kind.

use super::*;

impl Interpreter<'_> {
    /// The C runtime draws a special panel makes as it is built, answered
    /// or not, from [`World::crt_rng`] on the game thread:
    ///
    /// - A neighborhood lot picker picks its title: `rand() % 3 + 1` into
    ///   `UIText.iff` `STR# 212` (Downtown `0x54ab7d`, Old Town
    ///   `0x55796b`, Studio Town `0x56504f`, Magic Town `0x551dfb`) or
    ///   `STR# 213` (Vacation `0x569555`), through `rand` (`0x636c74`).
    ///   The original draws only when it reads the table (`0x4fff1b`),
    ///   which an install with the expansion that owns the picker has. A
    ///   Downtown map shown on lot 21 draws it
    ///   (`goth-downtown-date-outfit-20261127`, seg3g update 267).
    /// - The wardrobe (kind 6, `0x508f22`) shows the person in a preview
    ///   (`0x509803` -> `0x56d3d9`) and Pet Adoption (kind 9, `0x521fd8` ->
    ///   `0x56d3d9`) both show the target person/pet in a preview: a copy of
    ///   the person, created in the lot's registry from the person's type
    ///   (`0x440b2d`), whose avatar builds its own copy of the skeleton (the
    ///   avatar's method `0x584a0d`, vtable `0x671d70`, through `0x5a06d4` to
    ///   `0x598da3`; [`crate::objects::build_skeleton`]). The copy's
    ///   constructor (`0x45962b`) and construction reset (`0x4598e8`) then
    ///   each make default interests when the type's neighborhood record holds
    ///   none or low interests (`0x459a9c`,
    ///   [`crate::objects::draws_default_interests`]); a type without a
    ///   record makes none. Both wardrobes the Scenario 2 recording opens on
    ///   lot 26 (seg3p update 269, seg3t update 431) move the stream by one
    ///   adult's copy, 1,392 draws, with nothing else drawing in the update;
    ///   both Pet Adoption previews the Scenario 3B recording opens on lot 70
    ///   (seg8k update 39: 1,776 + 31 + 32 = 1,839; seg8l update 401:
    ///   1,776 + 33 + 33 = 1,842) move the stream by one pet's copy plus both
    ///   default-trait passes. The copy takes the lowest unused object ID, as
    ///   any creation does, and closing the panel deletes it (`0x56d231`): its
    ///   slot stays in the registry's table ([`World::free_slot`]), so the
    ///   scheduler's next pass reaches it. A person who is gone (a stale
    ///   panel slot) or whose skeleton the port cannot resolve (a type
    ///   `people` holds no skeleton for, which only a test fixture has) gets
    ///   no preview and draws nothing.
    pub(super) fn draw_panel_open(
        &self,
        world: &mut World,
        request: &SpecialPanelRequest,
    ) -> Result<(), TickError> {
        match *request {
            SpecialPanelRequest::DowntownLotPicker
            | SpecialPanelRequest::VacationLotPicker { .. }
            | SpecialPanelRequest::OldTownLotPicker { .. }
            | SpecialPanelRequest::StudioTownLotPicker { .. }
            | SpecialPanelRequest::MagicTownLotPicker { .. } => {
                world.crt_rng.next_u15();
            }
            SpecialPanelRequest::WardrobeShop { person, .. }
            | SpecialPanelRequest::PetPicker { pet: person } => {
                let fail = |trap| {
                    TickError::Fault(Fault {
                        object: person,
                        at: None,
                        trap,
                    })
                };
                let Some(guid) = world.objects.get(&person).map(|object| object.guid) else {
                    return Ok(());
                };
                let Ok(skeleton) =
                    crate::people::resolve_skeleton(&self.program.people, world, guid, None)
                else {
                    return Ok(());
                };
                if let Some(copy) = (1..=i16::MAX as u16).find(|id| !world.objects.contains_key(id))
                {
                    world.free_slot(copy);
                }
                // A type without a neighborhood record makes no interests
                // here (only a test fixture has one on a lot). When the record
                // has low interests, `0x440b2d` draws default traits twice:
                // once in `0x45962b` (constructor) and once in `0x4598e8`
                // (construction reset, which clears person data and re-attaches
                // the same low-interest record before calling `0x459a9c`).
                let defaults = crate::objects::draws_default_interests(guid, &world.neighbors)
                    .unwrap_or(false);
                let World {
                    crt_rng,
                    skeleton_files,
                    ..
                } = world;
                let mut draws = crate::objects::Draws {
                    stream: crt_rng,
                    count: 0,
                };
                crate::objects::build_skeleton(skeleton, &mut draws, skeleton_files)
                    .map_err(fail)?;
                if defaults {
                    draws.default_traits();
                    draws.default_traits();
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Special panel modal dispatch in `end_of_update` (`0x4413e1..0x442320`):
    ///
    /// 1. Kind 10 (`reg+0xe8`, Call Neighbor, `0x4413e1..0x4414cd`) — falls through;
    /// 2. Kind 5 (`reg+0xea`, Downtown lot picker, `0x4414cd..0x4415fd`) — falls through;
    /// 3. Mutually exclusive chain (`jmp 0x442320` after the first one that fires):
    ///    - Kind 8 (`reg+0xf2`, Old Town / Community lot picker, `0x4415fd..0x4417ae`);
    ///    - Kind 6 (`reg+0xf8`, Wardrobe / Clothing Shop, `0x4417b3..0x4419a1`);
    ///    - Kind 14 (`reg+0xfc`, Magic Charm Transform, `0x4419a6..0x441b86`);
    ///    - Kind 9 (`reg+0x104`, Pet Adoption picker, `0x441b8b..0x441df2`);
    ///    - Kind 7 (`reg+0xec`, Vacation Island lot picker, `0x441df2..0x441f6d`);
    ///    - Kind 11 (`reg+0xee`, Studio Town lot picker, `0x441f72..0x442169`);
    ///    - Kind 13 (`reg+0xf0`, Magic Town lot picker, `0x44216e..0x442320`).
    pub(super) fn end_of_update_special_panels(
        &self,
        world: &mut World,
        player: &mut dyn Player,
        update: &mut Update,
    ) -> Result<(), TickError> {
        let Some(panels) = self.special_panels else {
            return Ok(());
        };
        let ask = |world: &mut World,
                   player: &mut dyn Player,
                   update: &mut Update,
                   request: SpecialPanelRequest|
         -> Result<SpecialPanelResponse, TickError> {
            let shown = ShownSpecialPanel {
                tick: world.ticks,
                request: request.clone(),
            };
            self.draw_panel_open(world, &request)?;
            self.refresh_family_panel(world);
            match player.special_panel(&shown) {
                Some(resp) if request.accepts(&resp) => {
                    update.special_panels_answered.push((request, resp.clone()));
                    Ok(resp)
                }
                other => Err(TickError::UnansweredSpecialPanel {
                    shown,
                    given: other,
                }),
            }
        };

        // 1. Kind 10: Call Neighbor (`0x4413e1..0x4414cd`, falls through).
        let call_neighbor = panels.borrow().call_neighbor;
        if call_neighbor < 0 && call_neighbor != CALL_NEIGHBOR_CANCELLED {
            let req = SpecialPanelRequest::CallNeighbor {
                caller_neighbor: call_neighbor.wrapping_neg(),
            };
            let resp = ask(world, player, update, req)?;
            let mut sp = panels.borrow_mut();
            sp.call_neighbor = match resp {
                SpecialPanelResponse::Neighbor(Some(id)) if id > 0 => id,
                _ => CALL_NEIGHBOR_CANCELLED,
            };
        }

        // 2. Kind 5: Downtown lot picker (`0x4414cd..0x4415fd`, falls through).
        if panels.borrow().downtown_lot < 0 {
            let resp = ask(
                world,
                player,
                update,
                SpecialPanelRequest::DowntownLotPicker,
            )?;
            let mut sp = panels.borrow_mut();
            sp.downtown_lot = match resp {
                SpecialPanelResponse::Lot(Some(lot)) if (21..=30).contains(&lot) => lot,
                _ => 0,
            };
        }

        // 3. Mutually exclusive chain (`0x4415fd..0x442320`).
        let snapshot = panels.borrow().clone();
        if snapshot.old_town_lot < 0 {
            // Kind 8: Old Town / Community lot picker (`0x4415fd..0x4417ae`).
            let req = SpecialPanelRequest::OldTownLotPicker {
                unleashed: self.program.expansions & 0x20 != 0,
            };
            let resp = ask(world, player, update, req)?;
            let mut sp = panels.borrow_mut();
            sp.old_town_lot = match resp {
                SpecialPanelResponse::Lot(Some(lot))
                    if lot > 0 && self.program.zoning.get(&lot) == Some(&2) =>
                {
                    lot
                }
                _ => 0,
            };
        } else if let Some(person) = snapshot.wardrobe_caller {
            // Kind 6: Wardrobe / Clothing Shop picker (`0x4417b3..0x4419a1`).
            let req = SpecialPanelRequest::WardrobeShop {
                person,
                mode: snapshot.wardrobe_status,
            };
            panels.borrow_mut().wardrobe_index = 0;
            let resp = ask(world, player, update, req)?;
            if let SpecialPanelResponse::Selection { accepted, index } = resp {
                let mut sp = panels.borrow_mut();
                sp.wardrobe_index = index;
                sp.wardrobe_status = if accepted {
                    SPECIAL_PANEL_ACCEPTED
                } else {
                    SPECIAL_PANEL_CANCELLED
                };
            }
        } else if let Some(person) = snapshot.charm_caller {
            // Kind 14: Magic Charm Transform picker (`0x4419a6..0x441b86`).
            let req = SpecialPanelRequest::CharmTransform { person };
            panels.borrow_mut().wardrobe_index = 0;
            let resp = ask(world, player, update, req)?;
            if let SpecialPanelResponse::Selection { accepted, index } = resp {
                let mut sp = panels.borrow_mut();
                sp.wardrobe_index = index;
                sp.wardrobe_status = if accepted {
                    SPECIAL_PANEL_ACCEPTED
                } else {
                    SPECIAL_PANEL_CANCELLED
                };
            }
        } else if let Some(pet) = snapshot.pet_target {
            // Kind 9: Pet Adoption / Buy Pet picker (`0x441b8b..0x441df2`).
            // `0x441bb2..0x441bd7`: saves current speed (`0x46d78b`), sets speed
            // to `760` (`0x4425a2` -> `0x46d697`), then `0x441de8` restores the
            // saved speed through `0x46d697` (updating `return_speed` if idle
            // speed was active).
            let saved_speed = i32::from(world.speed());
            world.set_speed(760);
            let req = SpecialPanelRequest::PetPicker { pet };
            // `0x441d52`: clears reg+0xf6 before opening the modal.
            panels.borrow_mut().wardrobe_index = 0;
            let resp = ask(world, player, update, req)?;
            if let SpecialPanelResponse::Selection { accepted, index } = resp {
                world.dialogs.declined = index;
                panels.borrow_mut().pet_status = if accepted {
                    SPECIAL_PANEL_ACCEPTED
                } else {
                    SPECIAL_PANEL_CANCELLED
                };
            }
            world.set_speed(saved_speed);
        } else if snapshot.vacation_lot < 0 {
            // Kind 7: Vacation Island lot picker (`0x441df2..0x441f6d`).
            let current_lot = world.globals.get(LOT).copied().unwrap_or(0);
            let on_residential =
                current_lot == 0 || self.program.zoning.get(&current_lot) == Some(&1);
            let req = SpecialPanelRequest::VacationLotPicker { on_residential };
            let resp = ask(world, player, update, req)?;
            let mut sp = panels.borrow_mut();
            sp.vacation_lot = match resp {
                SpecialPanelResponse::Lot(Some(lot)) if (40..=48).contains(&lot) => lot,
                _ => 0,
            };
        } else if snapshot.studio_lot < 0 {
            // Kind 11: Studio Town lot picker (`0x441f72..0x442169`).
            let star_limo = snapshot
                .studio_caller
                .and_then(|id| world.objects.get(&id))
                .and_then(|o| o.person.as_ref())
                .is_some_and(|p| {
                    p.data.get(80).copied().unwrap_or(0) > 0
                        && p.data.get(56).copied().unwrap_or(0) == 0
                });
            let req = SpecialPanelRequest::StudioTownLotPicker { star_limo };
            let resp = ask(world, player, update, req)?;
            let mut sp = panels.borrow_mut();
            match resp {
                SpecialPanelResponse::Lot(Some(lot)) if (81..=89).contains(&lot) => {
                    sp.studio_lot = lot;
                    sp.studio_caller = None;
                }
                _ => {
                    sp.studio_lot = 0;
                }
            }
        } else if snapshot.magic_lot < 0 {
            // Kind 13: Magic Town lot picker (`0x44216e..0x442320`).
            // `0x4421e3..0x442219`: writes `world.globals[34] != 0` to `[dialog + 0xec]`
            // (`false` for Magic Hole `ClownPortal.iff` node 64, `true` for Magic Blimp
            // `phonepluginmagiclots.iff` node 98).
            let via_blimp = world.globals.get(34).copied().unwrap_or(0) != 0;
            let req = SpecialPanelRequest::MagicTownLotPicker { via_blimp };
            let resp = ask(world, player, update, req)?;
            let mut sp = panels.borrow_mut();
            sp.magic_lot = match resp {
                SpecialPanelResponse::Lot(Some(lot)) if (90..=98).contains(&lot) => lot,
                _ => 0,
            };
        }
        Ok(())
    }
}
