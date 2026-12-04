//! Registering modules: which module owns each track, patch, entry point and
//! hit list.

use super::*;

/// The registry of patch and track objects as the original fills it at
/// startup: the base game's tables, then the station patches, then the
/// expansions' and the downloads' tables ([`Registry::rank`]), each
/// module's in file order. Modules of one rank keep their order here.
pub(super) fn registry(modules: &[Module], station_patches: &[(u32, String)]) -> Registry {
    let mut registry = Registry::new();
    let mut stations = Some(station_patches);
    for m in registration_order(modules) {
        if Registry::rank(&modules[m].name) > 0
            && let Some(ids) = stations.take()
        {
            ids.iter().for_each(|(id, _)| registry.insert(*id));
        }
        for &(id, _) in &modules[m].hot.registered {
            registry.insert(id);
        }
    }
    if let Some(ids) = stations {
        ids.iter().for_each(|(id, _)| registry.insert(*id));
    }
    registry
}

/// The modules in the original's order of registration
/// ([`Registry::rank`]), as indices: the order it loads them in, too
/// (0x5715fa, 0x414392..0x414477).
pub(super) fn registration_order(modules: &[Module]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..modules.len()).collect();
    order.sort_by_key(|&m| Registry::rank(&modules[m].name));
    order
}

/// *(code)* Each event's module, by its name in lower case: the one whose
/// `[EventMapping]` line named it last. The manager keeps one map of
/// events (+0x24) for every module. Each line (0x57124a → 0x5723a1)
/// lowers its name (0x5d4e71), erases any entry of that name (0x59b536,
/// 0x576c66) and inserts its own (0x5758ab); a play looks the name up
/// there (0x573295). The modules load in [`registration_order`], each
/// with its `.hot` file read through (0x572470 → 0x571278).
///
/// Downloads of one rank go in the order the modules come in: 1.91's
/// content list order when the caller arranged them with
/// [`Module::arrange_downloads`] (0x43bdc5, 0x41446c..0x41447c; see
/// [`Registry::rank`]), otherwise by directory and name, where two
/// downloads that name one event could win the other way round.
pub(super) fn event_owners(modules: &[Module], order: &[usize]) -> BTreeMap<String, usize> {
    let mut events = BTreeMap::new();
    for &m in order {
        for (name, _) in &modules[m].hot.events {
            events.insert(name.to_ascii_lowercase(), m);
        }
    }
    events
}

/// *(code)* Each track's and each patch's module: the one whose line
/// registered it last. The registry holds one object per ID, and an ID
/// registered again replaces its object (0x57ce04 to 0x57ce32), so every
/// start of a track looks up that object (0x573312) and runs from its
/// descriptor (0x57db7a to 0x57db91), whichever module asked.
///
/// Patches and tracks share the registry, so an ID registered again as
/// the other kind is that kind only: it is left out of the other map. In
/// the install, track 68262's `[Track]` line comes before a `[Patch]` line
/// of the same ID in its file, and patches 6401 and 6402 are replaced by
/// tracks of a download registered later. A start that finds a patch
/// object starts nothing (its slot returns at once, 0x57bf80), and a note
/// whose patch is a track object fails (0x57f6ac to 0x57f703).
///
/// The station patches ([`Registrant::Station`]) register through the same routine
/// (0x5750dc calls 0x57cdd5), after the base game's tables and before the
/// expansions', with numbers their allocator hands out without looking
/// at the registry (0x57d386): one replaces a base game object of its
/// number, and an expansion's or a download's replaces it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PatchMeta {
    registrant: Registrant,
    pub(super) path: String,
    pub(super) is_streamed: bool,
    pub(super) is_3d: bool,
}

pub(super) fn owners(
    modules: &[Module],
    station_patches: &[(u32, String)],
) -> (BTreeMap<u32, usize>, BTreeMap<u32, PatchMeta>) {
    let mut tracks = BTreeMap::new();
    let mut patches = BTreeMap::new();
    let mut stations = Some(station_patches);
    let add_stations = |tracks: &mut BTreeMap<u32, usize>,
                        patches: &mut BTreeMap<u32, PatchMeta>,
                        stations: &mut Option<&[(u32, String)]>| {
        for (at, (id, path)) in stations.take().into_iter().flatten().enumerate() {
            // *(code)* 0x5750b8..0x5750c5: station patches pass 0 for all
            // five flags (including IsStreamed and Is3d).
            patches.insert(
                *id,
                PatchMeta {
                    registrant: Registrant::Station(at),
                    path: path.clone(),
                    is_streamed: false,
                    is_3d: false,
                },
            );
            tracks.remove(id);
        }
    };
    for m in registration_order(modules) {
        if Registry::rank(&modules[m].name) > 0 {
            add_stations(&mut tracks, &mut patches, &mut stations);
        }
        let hot = &modules[m].hot;
        for &(id, object) in &hot.registered {
            match object {
                Object::Track => {
                    tracks.insert(id, m);
                    patches.remove(&id);
                }
                Object::Patch => {
                    let patch = &hot.patches[&id];
                    patches.insert(
                        id,
                        PatchMeta {
                            registrant: Registrant::Module(m),
                            path: patch.path.clone(),
                            is_streamed: patch.is_streamed,
                            is_3d: patch.is_3d,
                        },
                    );
                    tracks.remove(&id);
                }
            }
        }
    }
    add_stations(&mut tracks, &mut patches, &mut stations);
    (tracks, patches)
}

/// Whose line registered a patch: a module's, by index, or the station
/// patch made `n`th ([`Player::add_stations`]). Each registration makes a
/// new object (0x5750a0 to 0x5750c5), so two are never the same object,
/// whatever their samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Registrant {
    Module(usize),
    Station(usize),
}

/// A place in a module's program: the module and the address.
pub(super) type Place = (usize, u32);

/// *(code)* Each track data ID's place: the module whose `[TrackData]`
/// line registered it last, and the address there. The original keeps one
/// table of them for every module (manager +0x168): each line stores the
/// address in the program being loaded (0x57ce70 to 0x57ce98), so an ID
/// registered again points into the later module's program. A track's
/// entry point (0x57dd8d, 0x57dbe2), and every `jump`, `call` and `if`
/// (0x57e3b5, 0x57e3d4), look an ID up in it, whichever module's program
/// is running, so a thread can go on in another module's program.
pub(super) fn entry_points(modules: &[Module]) -> BTreeMap<u32, Place> {
    let mut places = BTreeMap::new();
    for m in registration_order(modules) {
        for (&id, &address) in &modules[m].hot.track_data {
            places.insert(id, (m, address));
        }
    }
    places
}

/// *(code)* The hit lists, each from the module whose line registered it
/// last: the HOT reader makes a new list for each `[GlobalHitList]` line
/// (0x57ba20) and the table keeps the newest for its ID (0x57d261). The
/// stations add to the lists there are when they are built (0x574c9e to
/// 0x574cb7, 0x574e74), after the base game's tables and before the
/// expansions', so an expansion's list of the same ID replaces what they
/// added. Each is a smart list of its items, added one by one
/// ([`SmartList::from_items`]).
pub(super) fn hit_lists(
    modules: &[Module],
    stations: &BTreeMap<u32, Vec<u32>>,
) -> BTreeMap<u32, SmartList> {
    let mut lists: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    let mut pending = Some(stations);
    for m in registration_order(modules) {
        if Registry::rank(&modules[m].name) > 0
            && let Some(stations) = pending.take()
        {
            add_station_lists(&mut lists, stations);
        }
        for (&id, list) in &modules[m].hot.hit_lists {
            lists.insert(id, list.clone());
        }
    }
    if let Some(stations) = pending {
        add_station_lists(&mut lists, stations);
    }
    lists
        .into_iter()
        .map(|(id, items)| (id, SmartList::from_items(&items)))
        .collect()
}

pub(super) fn add_station_lists(
    lists: &mut BTreeMap<u32, Vec<u32>>,
    stations: &BTreeMap<u32, Vec<u32>>,
) {
    for (&id, list) in stations {
        lists.entry(id).or_default().extend(list);
    }
}
