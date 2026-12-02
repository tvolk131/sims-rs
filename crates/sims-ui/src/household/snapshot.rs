//! Reading a [`Snapshot`] from the simulation, money text and US English
//! string decoding.

use super::*;

impl Snapshot {
    /// Reads the snapshot. `members` is the family's member GUIDs in the
    /// order the neighborhood keeps them (`Family::members`): the world
    /// does not keep that list, and the portraits follow it. A member with
    /// no person object on the lot is left out.
    pub fn read(world: &World, members: &[u32]) -> Self {
        let global = |n: usize| world.globals.get(n).copied().unwrap_or(0);
        let mut residents = Vec::new();
        for &guid in members {
            // The first person of the type in person-registry order
            // (`0x4e9608` scanning `[registry + 0x84]`).
            if let Some(object) = first_person_for_guid(world, guid) {
                let person = object.person.as_ref();
                let data =
                    |word: usize| person.and_then(|p| p.data.get(word).copied()).unwrap_or(0);
                let age = data(AGE);
                let child = age < GROWN;
                let school_age = age != 0 && age < GROWN;
                let kind = data(sims_sim::neighbors::KIND);
                residents.push(Resident {
                    object: object.id,
                    guid,
                    motives: person.map(|p| p.motives).unwrap_or_default(),
                    personality: PERSONALITY.map(data),
                    zodiac: zodiac(data),
                    skills: SKILLS.map(data),
                    job: JOB.map(data),
                    has_career: false,
                    needs: [0; 6],
                    child,
                    school_age,
                    female: kind & 1 == 1,
                    pet: kind > 1,
                    pet_kind: PetKind::from_kind(kind),
                    performance: data(if child { JOB[1] } else { PERFORMANCE }),
                    school_grade: String::new(),
                    fame_score: data(FAME_SCORE),
                    fame_level: data(FAME),
                    fame_title: String::new(),
                    fame_needs: [0; 6],
                    fame_friends_text: String::new(),
                    work: Work::default(),
                    interests: INTEREST_WORDS.map(data),
                    portrait_words: PORTRAIT_WORDS.map(data),
                    sign_word: data(ZODIAC),
                });
            }
        }
        let selected_obj = world
            .objects
            .values()
            .find(|o| o.selected && o.person.is_some());
        let selected = selected_obj.map(|o| o.id);
        let selected_guid = selected_obj.map(|o| o.guid);
        let lot_friends = lot_family(world).map_or(0, |f| f.friends);
        Self {
            hour: global(HOURS),
            minute: global(MINUTES),
            funds: world.budget.funds,
            show_money: global(BUDGET_MODE) != 1,
            paused: global(PAUSED) != 0,
            idle_speed: world.return_speed() >= 0 && world.speed() == sims_sim::speed::IDLE,
            residential: true,
            emergency_active: !world.fires.is_empty(),
            residents,
            selected,
            selected_guid,
            family_friends: lot_friends,
            cluster_friends: lot_friends,
            relations: Vec::new(),
            superstar: false,
            house: House::default(),
            inventory: Vec::new(),
        }
    }

    /// Overrides [`Snapshot::idle_speed`] with the host control panel's
    /// tracked idle-blink flag (`[control_panel + 0x1ec]`, set by `0x109(1)`,
    /// cleared by `0x109(0)` or manual speed click `0x53a5e3..0x53a6e1`, and
    /// preserved across Special Effect `0x10c` speed resets at
    /// `0x4f6856..0x4f687a`).
    #[must_use]
    pub fn with_idle_speed(mut self, idle_speed: bool) -> Self {
        self.idle_speed = idle_speed;
        self
    }

    /// Sets whether the lot is residential (`0x40745f`) and reads both
    /// family-friends counts (`0x410260` → `0x427219`):
    /// - [`Snapshot::family_friends`] (Job panel, `0x4ea8ed`, `0x531095`)
    ///   from the lot's family (global 9);
    /// - [`Snapshot::cluster_friends`] (cluster counter, `0x4cfcdb`) from
    ///   the lot's family on residential lots or the selected Sim's family
    ///   (`person.data[61]`, `0x425d69`) on non-residential lots.
    ///
    /// Either count is recomputed with `friendship` if its family is stale.
    #[must_use]
    pub fn with_zoning(mut self, world: &World, residential: bool, friendship: i32) -> Self {
        self.residential = residential;
        let count = |family: Option<&sims_sim::neighbors::Family>| {
            family.map_or(0, |f| {
                if f.stale {
                    world.count_family_friends(f, friendship)
                } else {
                    f.friends
                }
            })
        };
        self.family_friends = count(lot_family(world));
        self.cluster_friends = count(friends_family(world, self.selected, residential));
        self
    }

    /// Fills in each resident's [`Resident::needs`] from `careers`, as
    /// the original's 0x4ea823 works them out: the value of the level
    /// after the person's own, where it is more than the person's skill.
    /// A person with no career, or at its top level, needs nothing.
    ///
    /// Fills in each resident's [`Resident::work`] too, from the career
    /// and level the job panel reads (0x4ea722: a child's is school, level
    /// 0) and the next level of the person's own career (0x4ea7cc).
    #[must_use]
    pub fn with_careers(mut self, careers: &Careers) -> Self {
        for resident in &mut self.residents {
            let [career, level] = resident.job;
            let next = careers.level(career, i32::from(level) + 1);
            let (shown, at) = if resident.child {
                (SCHOOL, 0)
            } else {
                (career, i32::from(level))
            };
            resident.has_career = career != 0 && careers.has(career);
            let shown_level = careers.level(shown, at);
            resident.school_grade = if shown_level.is_some() {
                careers.grade(resident.performance).to_owned()
            } else {
                NO_JOB_OBJECT.to_owned()
            };
            resident.work = Work {
                icon: if careers.has(career) { career } else { 0 },
                level: shown_level.map(|l| WorkLevel {
                    title: careers
                        .title(shown, at, resident.female)
                        .unwrap_or_default()
                        .to_owned(),
                    salary: l.values[SALARY],
                    hours: SHIFT_HOURS.map(|n| l.values[n]),
                    description: careers
                        .description(shown, at)
                        .unwrap_or_default()
                        .to_owned(),
                }),
                friends: next.map_or(0, |l| l.values[FRIENDS_NEEDED]),
                promotes: next.is_some(),
            };
            resident.needs = std::array::from_fn(|n| {
                let need = next
                    .and_then(|l| l.values.get(SKILL_NEEDS[n]).copied())
                    .unwrap_or(0);
                if need > i32::from(resident.skills[n]) {
                    need
                } else {
                    0
                }
            });
        }
        self
    }

    /// Populates [`Snapshot::inventory`] for the selected Sim from
    /// `world.neighbors.inventories` (`0x51e375..0x51e3a7`), resolving each
    /// token's display name via `resolve_name`.
    #[must_use]
    pub fn with_inventory(
        mut self,
        world: &World,
        mut resolve_name: impl FnMut(u32) -> String,
    ) -> Self {
        let selected_guid = self.selected_guid.or_else(|| {
            self.selected
                .and_then(|id| world.objects.get(&id))
                .map(|o| o.guid)
        });
        let Some(guid) = selected_guid else {
            self.inventory.clear();
            return self;
        };
        let neighbor_id = world
            .neighbors
            .slots
            .iter()
            .flatten()
            .find(|n| n.guid == guid)
            .map(|n| n.id);
        let Some(neighbor_id) = neighbor_id else {
            self.inventory.clear();
            return self;
        };
        self.inventory = world
            .neighbors
            .inventories
            .iter()
            .find(|inv| inv.neighbor == neighbor_id)
            .map(|inv| {
                inv.items
                    .iter()
                    .filter(|item| item.count > 0)
                    .map(|item| {
                        let mut name = resolve_name(item.guid);
                        if name.is_empty() {
                            name = format!("0x{:08X}", item.guid);
                        }
                        InventoryEntry {
                            kind: item.kind,
                            guid: item.guid,
                            count: item.count,
                            name,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        self
    }

    /// Works out [`Snapshot::house`] from `world` ([`House::read`]).
    #[must_use]
    pub fn with_house(
        mut self,
        world: &World,
        tuning: &house::Tuning,
        kinds: &house::Kinds,
    ) -> Self {
        self.house = House::read(world, tuning, kinds);
        self
    }

    /// Reads the selected Sim's [`Snapshot::relations`] from `world`,
    /// and [`Snapshot::superstar`]. `members` is as for
    /// [`Snapshot::read`].
    ///
    /// Works [`Snapshot::family_friends`] out again too where the count
    /// is out of date, as reading it does in the original (0x427219).
    #[must_use]
    pub fn with_relations(mut self, world: &World, members: &[u32], known: &Acquaintances) -> Self {
        if let Some(family) = lot_family(world).filter(|f| f.stale) {
            self.family_friends = world.count_family_friends(family, known.friendship);
        }
        if let Some(family) =
            friends_family(world, self.selected, self.residential).filter(|f| f.stale)
        {
            self.cluster_friends = world.count_family_friends(family, known.friendship);
        }
        let selected = self.selected.and_then(|id| world.objects.get(&id));
        self.relations = selected
            .map(|o| relations(world, o.guid, members, known))
            .unwrap_or_default();
        self.superstar = known.superstar;
        self
    }

    /// Populates [`Relation::surname`] for each relation whose
    /// [`Relation::surname_family`] matches a neighborhood family name
    /// (`0x4e9af8` -> `0x425d69`).
    #[must_use]
    pub fn with_relation_surnames<'a>(mut self, lookup: impl Fn(i32) -> Option<&'a str>) -> Self {
        for relation in &mut self.relations {
            if let Some(fam_id) = relation.surname_family
                && let Some(name) = lookup(i32::from(fam_id))
            {
                relation.surname = name.to_owned();
            }
        }
        self
    }

    /// Populates [`Snapshot::superstar`] and each resident's Superstar / Fame
    /// subpanel fields (`fame_title`, `fame_needs`, `fame_friends_text`) from
    /// `world`, `known`, and `fame` (`0x4cfe2c`, `0x405190`, `0x40520b`,
    /// `0x427237`, `0x52d1af`, `0x52d3e6`).
    #[must_use]
    pub fn with_fame(mut self, world: &World, known: &Acquaintances, fame: &Fame) -> Self {
        self.superstar = known.superstar;
        for resident in &mut self.residents {
            resident.fame_title = fame.level_title(resident.fame_level).to_owned();
            resident.fame_needs = fame.skill_needs(resident.fame_level, &resident.skills);
            let raw_half_stars = friend_star_power(world, resident.guid, known);
            resident.fame_friends_text =
                fame.format_friend_star_power(resident.fame_level, raw_half_stars);
        }
        self
    }

    /// Populates [`Snapshot::superstar`] and the selected resident's Superstar
    /// / Fame subpanel fields only when the selected resident is currently
    /// displaying `JobPanel::Fame`.
    #[must_use]
    pub fn with_selected_fame(mut self, world: &World, known: &Acquaintances, fame: &Fame) -> Self {
        self.superstar = known.superstar;
        let selected_guid = self.selected_guid;
        let selected = self.selected;
        let resident = if let Some(guid) = selected_guid {
            self.residents.iter_mut().find(|r| r.guid == guid)
        } else {
            selected.and_then(|s| self.residents.iter_mut().find(|r| r.object == s))
        };
        if let Some(resident) = resident
            && resident.job_panel(self.superstar) == JobPanel::Fame
        {
            resident.fame_title = fame.level_title(resident.fame_level).to_owned();
            resident.fame_needs = fame.skill_needs(resident.fame_level, &resident.skills);
            let raw_half_stars = friend_star_power(world, resident.guid, known);
            resident.fame_friends_text =
                fame.format_friend_star_power(resident.fame_level, raw_half_stars);
        }
        self
    }

    /// The selected Sim, if one of the household's: what the live panel
    /// counts as someone selected (the original's +0xe8, the selected
    /// Sim's place among the members, matched by neighbor/GUID at
    /// `0x51c5ef` → `0x4e97dc`, `0x4e986d`, `0x4e9608`).
    pub fn selected_resident(&self) -> Option<&Resident> {
        if let Some(guid) = self.selected_guid {
            return self.residents.iter().find(|r| r.guid == guid);
        }
        self.selected.and_then(|s| self.resident(s))
    }

    pub fn resident(&self, object: u16) -> Option<&Resident> {
        self.residents.iter().find(|r| r.object == object)
    }

    /// The clock as the panel writes it (`0x5fe51e`, format `0x6d84a4`
    /// `"%s %2u:%.2u"` with `"AM"` at `0x6d84b4` and `"PM"` at `0x6d84b0`):
    /// `AM  6:30` for single-digit hours and `PM 12:00` for two-digit hours.
    /// Midnight and noon are 12.
    pub fn clock(&self) -> String {
        let hour = self.hour.rem_euclid(24);
        let twelve = match hour % 12 {
            0 => 12,
            h => h,
        };
        let half = if hour < 12 { "AM" } else { "PM" };
        format!("{half} {twelve:2}:{:02}", self.minute.clamp(0, 59))
    }

    /// The funds as the panel writes them: `$2,542`, checked against the
    /// original for that value. A debt is `-$5`: the original's locale
    /// currency formatter (0x6007df, [`crate::currency`]) writes the minus
    /// before the symbol in US English.
    pub fn money(&self) -> String {
        money(self.funds)
    }
}

/// An amount as the panel writes money: `$2,542`, `-$5`
/// ([`crate::currency::simoleons`], 0x6007df).
pub fn money(amount: i32) -> String {
    crate::currency::simoleons(i64::from(amount))
}

/// US English (`language == 1`) entries of a string table in the original's
/// loader order (`0x46ffcc`, `0x470482`), matching `sims_vm::loaded_order`.
pub(crate) fn loaded_us_english(entries: &[sims_formats::strings::TextEntry]) -> Vec<String> {
    loaded_us_english_entries(entries)
        .into_iter()
        .map(|e| e.text.clone())
        .collect()
}

/// US English (`language == 1`) entry references in 1.91 loader order
/// (`0x46ffcc`, `0x470482`), preserving `raw_text` for fixed-buffer copies.
pub(super) fn loaded_us_english_entries(
    entries: &[sims_formats::strings::TextEntry],
) -> Vec<&sims_formats::strings::TextEntry> {
    let mut loaded = Vec::new();
    let mut run = None;
    let mut place = 0;
    for entry in entries {
        if run != Some(entry.language) {
            run = Some(entry.language);
            place = 0;
        }
        if entry.language == sims_content::ui_graphics::US_ENGLISH {
            loaded.insert(place.min(loaded.len()), entry);
            place += 1;
        }
    }
    loaded
}

/// Decodes a `STR#` entry truncated to at most `max_bytes` bytes in its
/// source single-byte encoding, matching 1.91's bounded string copies
/// (`0x46f748`, e.g. 127 bytes for 128-byte career title buffers at
/// `0x40413b` and `0x4041d4..0x404310`).
pub(super) fn decode_bounded_entry(
    entry: &sims_formats::strings::TextEntry,
    max_bytes: usize,
) -> String {
    if entry.raw_text.len() <= max_bytes {
        entry.text.clone()
    } else {
        sims_formats::strings::decode(&entry.raw_text[..max_bytes], entry.language)
    }
}

/// The lot's family: the first whose ID is global 9, as the lot's
/// family panel finds it (`refresh_family_panel` in sims-vm).
fn lot_family(world: &World) -> Option<&sims_sim::neighbors::Family> {
    let id = i32::from(world.globals.get(9).copied().unwrap_or(0));
    (id != 0).then(|| world.families.iter().find(|f| f.id == id))?
}

/// The family whose friends count the control panel displays (`0x4cfcdb`):
/// on residential lots (`0x40745f`), the lot's family (global 9); on
/// non-residential lots, the family named by the selected Sim's person
/// data word 61 (`sims_sim::neighbors::FAMILY`, `[person + 0x606]`),
/// matched linearly against `world.families` (`0x425d69`).
fn friends_family(
    world: &World,
    selected: Option<u16>,
    residential: bool,
) -> Option<&sims_sim::neighbors::Family> {
    if residential {
        return lot_family(world);
    }
    let person = selected.and_then(|id| {
        let obj = world.objects.get(&id)?;
        world
            .people
            .iter()
            .filter_map(|pid| world.objects.get(pid))
            .find(|o| o.guid == obj.guid && o.person.is_some())
            .unwrap_or(obj)
            .person
            .as_ref()
    })?;
    let family_id = i32::from(
        person
            .data
            .get(sims_sim::neighbors::FAMILY)
            .copied()
            .unwrap_or(0),
    );
    world.families.iter().find(|f| f.id == family_id)
}
