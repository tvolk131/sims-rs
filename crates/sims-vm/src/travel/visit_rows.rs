//! The rows a visit wrote to the home lot's store, and committing a visit's outfit edits.

use super::*;

/// The saved lot `bytes` without the rows `outfits` supersedes. An
/// envelope's frozen home lot from before the rows went into the files can hold some, for a
/// person the trip leaves behind, whom no snapshot clears at the return;
/// the files' rows are newer. The person's other rows stay.
pub(super) fn without_persisted_rows(
    bytes: &[u8],
    outfits: &outfit_rows::OutfitWrites,
) -> Result<Vec<u8>, TravelError> {
    if outfits.persisted.is_empty() {
        return Ok(bytes.to_vec());
    }
    Saved::decode(bytes)
        .map_err(|e| TravelError::Lot(format!("decoding the frozen home lot: {e}")))?;
    Ok(outfits.cleaned_lot(bytes).unwrap_or_else(|| bytes.to_vec()))
}

/// The last save of `house`, the lot a trip visits, without the rows
/// `outfits` (the visit's) supersedes, when it holds one: the visit saves
/// nothing over it, so its next load would read the older row over the
/// file's. `fence` is the neighborhood's instance and revision the commit
/// expects.
pub(super) fn visited_lot_without_rows(
    store: &NeighborhoodStore,
    neighborhood_id: &str,
    house: u32,
    fence: (u128, u64),
    outfits: &outfit_rows::OutfitWrites,
) -> Result<Option<Vec<u8>>, TravelError> {
    if outfits.persisted.is_empty() {
        return Ok(None);
    }
    let snapshot = store
        .load_lot_snapshot(neighborhood_id, house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(neighborhood_id.to_owned()))?;
    if (
        snapshot.neighborhood.instance_id,
        snapshot.neighborhood.revision,
    ) != fence
    {
        return Err(TravelError::StaleNeighborhood {
            neighborhood: neighborhood_id.to_owned(),
            expected_revision: fence.1,
            current_revision: snapshot.neighborhood.revision,
        });
    }
    Ok(snapshot
        .saved_lot
        .as_deref()
        .and_then(|bytes| outfits.cleaned_lot(bytes)))
}

/// [`commit_outfit_edits`](crate::lifecycle::commit_outfit_edits) for the
/// lot a trip visits: writes the outfit rows `destination_lot` changed
/// into the character files of `session`'s neighborhood now, as the
/// original does at the edit, instead of when the trip next commits. The
/// visit itself stays uncommitted: an abort, or a restart that resumes the
/// trip, finds the rows in the files and nothing else changed.
///
/// The commit advances the neighborhood's revision, as every change of a
/// character file does. The trip's envelope is written again with it, so
/// a trip nothing else wrote beside still returns as one. A character
/// deleted from the neighborhood is passed over: its GUID may be another
/// character's by now. The rows written also go out of the frozen home
/// lot, the travelers' departure states and the visited lot's last save,
/// where one from before rows went into the files holds an older one.
///
/// Writes nothing and returns [`TravelError::StaleNeighborhood`] when a
/// file holds another row than the visit loaded or last wrote: another
/// writer changed it during the trip. Returns how many files it wrote.
pub fn commit_visit_outfit_edits(
    store: &NeighborhoodStore,
    session: &TravelSession,
    destination_lot: &mut Lot,
) -> Result<usize, TravelError> {
    let bound = session.trip_id != 0
        && session.store_id == store.store_id()
        && destination_lot.load.house == session.destination_house
        && destination_lot.loaded == trip_binding_tag(store.store_id(), session.trip_id);
    if !bound {
        return Err(TravelError::SessionMismatch(format!(
            "destination lot is not bound to session trip {:032x} of this store",
            session.trip_id
        )));
    }
    if !crate::lifecycle::has_uncommitted_outfit_edits(destination_lot) {
        return Ok(0);
    }
    let home = store
        .load_lot_snapshot(&session.neighborhood_id, session.home_house)?
        .ok_or_else(|| TravelError::NeighborhoodNotFound(session.neighborhood_id.clone()))?;
    let Some(envelope_bytes) = home.saved_lot.as_deref() else {
        return Err(TravelError::SessionMismatch(format!(
            "active trip envelope for home lot {} is missing from REDB",
            session.home_house
        )));
    };
    let mut persisted = decode_travel_envelope(envelope_bytes)?;
    verify_persisted_trip_against_snapshot(
        store.store_id(),
        &session.neighborhood_id,
        session.home_house,
        &home.neighborhood,
        &persisted,
        false,
    )?;
    if persisted.trip_id != session.trip_id
        || persisted.session.destination_house != session.destination_house
    {
        return Err(TravelError::SessionMismatch(format!(
            "stale or mismatched travel session (trip {:032x} vs active trip {:032x})",
            session.trip_id, persisted.trip_id
        )));
    }
    let stored = &home.neighborhood;
    // The next revision starts a new instance, which the trip is not of;
    // the rows go in when the trip commits.
    let Some(next_revision) = stored.revision.checked_add(1) else {
        return Ok(0);
    };
    let lives = |guid: &u32| {
        !stored.deleted_characters.contains(guid) && !stored.deleted_at_epoch.contains_key(guid)
    };
    let mut rows = destination_lot.world.made_outfits.clone();
    rows.retain(|guid, _| lives(guid));
    destination_lot
        .committed_outfits
        .retain(|guid, _| lives(guid));
    let writes = outfit_rows::outfit_writes(
        &home.character_files,
        &rows,
        &outfit_rows::Loaded {
            program: &destination_lot.program,
            world: &destination_lot.world,
            committed: &destination_lot.committed_outfits,
        },
    );
    if !writes.conflicts.is_empty() {
        return Err(TravelError::StaleNeighborhood {
            neighborhood: session.neighborhood_id.clone(),
            expected_revision: persisted.baseline.revision,
            current_revision: stored.revision,
        });
    }
    let fence = (stored.instance_id, stored.revision);
    let visited = visited_lot_without_rows(
        store,
        &session.neighborhood_id,
        session.destination_house,
        fence,
        &writes,
    )?;
    let frozen_home_bytes = without_persisted_rows(&persisted.frozen_home_bytes, &writes)?;
    let carries_older = persisted.departure_snapshots.iter().any(|state| {
        state.made_outfits.as_ref().is_some_and(|rows| {
            writes.supersedes_any(&BTreeMap::from([(state.guid, rows.clone())]))
        })
    });
    if writes.files.is_empty()
        && visited.is_none()
        && !carries_older
        && frozen_home_bytes == persisted.frozen_home_bytes
    {
        // The files already hold whatever they can hold.
        writes.rebase(&mut destination_lot.committed_outfits);
        return Ok(0);
    }
    persisted.frozen_home_bytes = frozen_home_bytes;
    for state in &mut persisted.departure_snapshots {
        if let Some(rows) = &mut state.made_outfits {
            let mut held = BTreeMap::from([(state.guid, std::mem::take(rows))]);
            writes.drop_superseded(&mut held);
            *rows = held.remove(&state.guid).unwrap_or_default();
        }
    }
    if persisted.baseline.revision == stored.revision {
        persisted.baseline.revision = next_revision;
    }
    let envelope = encode_travel_envelope(&persisted)?;
    let mut lots = vec![(session.home_house, &envelope[..])];
    lots.extend(
        visited
            .iter()
            .map(|bytes| (session.destination_house, &bytes[..])),
    );
    match store.save_lots_neighborhood_and_characters_checked(
        &session.neighborhood_id,
        &lots,
        Some(fence),
        stored,
        &[],
        &writes.files,
    )? {
        Ok(_) => {}
        Err(CheckedCommitError::InstanceMismatch { expected, current }) => {
            return Err(TravelError::NeighborhoodMismatch {
                expected: format!("{}#{expected:032x}", session.neighborhood_id),
                actual: format!("{}#{current:032x}", session.neighborhood_id),
            });
        }
        Err(CheckedCommitError::RevisionMismatch { expected, current }) => {
            return Err(TravelError::StaleNeighborhood {
                neighborhood: session.neighborhood_id.clone(),
                expected_revision: expected,
                current_revision: current,
            });
        }
    }
    writes.rebase(&mut destination_lot.committed_outfits);
    Ok(writes.files.len())
}
