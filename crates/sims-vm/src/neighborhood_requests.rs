//! The simulator's neighborhood requests (`cSimulator + 0x1a4`), which
//! Generic Sims Call routines 39 and 40 queue and collect
//! ([`crate::primitives`]) and the idle loop serves after each lot update.
//!
//! `Sims.exe` 1.91:
//!
//! - **Queueing** (0x46db3a): routine 39 or 40, on its first run, appends a
//!   20-byte record — the running object's ID, its temp 0, an answer of 0,
//!   the kind (0 for routine 39, 1 for routine 40), status 0 and age 0 —
//!   and yields (0x4512ff to 0x451370).
//! - **Collecting** (0x46db56): on each later run the routine looks for the
//!   first record its object queued. Only a served one (status 2 or 3) is
//!   copied out and removed; otherwise the routine yields again. The
//!   record's subject goes back to temp 0, and temp 1 becomes the answer
//!   for a done request (status 2) or 0 for a failed one (0x451378 to
//!   0x451397, 0x450771). The routine then goes on to its true branch.
//! - **Serving** (0x46dbec, called at 0x46daa0 after a lot update unless
//!   global 11 was set): each pending record of kind 0 or 1 goes to its
//!   neighborhood service (0x42db51, 0x42debe) when there is a
//!   neighborhood; a record of another kind stays pending. A service that
//!   succeeds marks its record done and sets the simulator's auto-save
//!   request (+0xe0, 0x46dc55), which the idle loop then drains
//!   ([`crate::boot::Lot::request_auto_save`]); one that fails marks it
//!   failed.
//! - **Ageing** (0x46dbab, after serving): every record's age goes up by
//!   one, and a record that reaches 100 is dropped, served or not.
//!
//! The two services begin by walking the registry's people (+0x84) for the
//! record's subject (0x42db75, 0x42ded1). A subject that names no person
//! fails the request with nothing else changed. Past that point both make
//! a new character: routine 39's service (0x42db51) remakes the person
//! from its neighbor record and puts the new person in its place, and
//! routine 40's (0x42debe) has 0x42e116 copy a template into a new user
//! character file for the person's record. Neither is ported, so a request
//! for a person on the lot is an unsupported trap.

use crate::fault::Trap;
use sims_sim::{NeighborhoodRequest, NeighborhoodRequestKind, NeighborhoodRequestStatus, World};

/// The age at which a request is dropped (0x46dbc4).
pub(crate) const MAX_AGE: u16 = 100;

/// Appends a request from `object` about `subject` (0x46db3a).
pub(crate) fn enqueue(world: &mut World, object: u16, subject: i16, kind: NeighborhoodRequestKind) {
    world.neighborhood_requests.push(NeighborhoodRequest {
        object,
        subject,
        answer: 0,
        kind,
        status: NeighborhoodRequestStatus::Pending,
        age: 0,
    });
}

/// The first request `object` queued, removed from the list when it has
/// been served, or None when there is none or it is still pending
/// (0x46db56).
pub(crate) fn take_served(world: &mut World, object: u16) -> Option<NeighborhoodRequest> {
    let index = world
        .neighborhood_requests
        .iter()
        .position(|request| request.object == object)?;
    if world.neighborhood_requests[index].status == NeighborhoodRequestStatus::Pending {
        return None;
    }
    Some(world.neighborhood_requests.remove(index))
}

/// Serves every pending request with `service`, then ages the list
/// (0x46dbec, 0x46dbab). `service` returns whether the request succeeded,
/// and may rewrite its subject and answer. Returns whether any request
/// succeeded, which sets the simulator's auto-save request (0x46dc55).
///
/// A trap from `service` stops the pass with the list as it was before
/// the failing request was served, and nothing aged.
pub(crate) fn serve(
    world: &mut World,
    mut service: impl FnMut(&mut World, &mut NeighborhoodRequest) -> Result<bool, Trap>,
) -> Result<bool, Trap> {
    if world.neighborhood_requests.is_empty() {
        return Ok(false);
    }
    let mut requests = std::mem::take(&mut world.neighborhood_requests);
    let mut succeeded = false;
    for index in 0..requests.len() {
        if requests[index].status != NeighborhoodRequestStatus::Pending {
            continue;
        }
        let mut request = requests[index].clone();
        match service(world, &mut request) {
            Ok(true) => {
                request.status = NeighborhoodRequestStatus::Done;
                succeeded = true;
            }
            Ok(false) => request.status = NeighborhoodRequestStatus::Failed,
            Err(trap) => {
                world.neighborhood_requests = requests;
                return Err(trap);
            }
        }
        requests[index] = request;
    }
    requests.retain_mut(|request| {
        request.age += 1;
        request.age < MAX_AGE
    });
    world.neighborhood_requests = requests;
    Ok(succeeded)
}

/// The neighborhood services as far as they are ported (0x42db51,
/// 0x42debe): a request whose subject names no person on the lot fails;
/// one that names a person is an unsupported trap.
pub(crate) fn native_service(world: &World, request: &NeighborhoodRequest) -> Result<bool, Trap> {
    // Both walk the registry's people ([`World::people`]) for the first
    // whose object ID (+0xf0) is the subject (0x42db88 to 0x42db95,
    // 0x42dede to 0x42deee).
    let subject = request.subject as u16;
    let found = world.people.contains(&subject);
    if !found {
        return Ok(false);
    }
    Err(Trap::unsupported(match request.kind {
        NeighborhoodRequestKind::Remake => format!(
            "neighborhood request from object {} to remake person {subject} as a new \
             character (Generic Sims Call 39, 0x42db51)",
            request.object
        ),
        NeighborhoodRequestKind::Promote => format!(
            "neighborhood request from object {} to make a user character file for person \
             {subject} (Generic Sims Call 40, 0x42debe, 0x42e116)",
            request.object
        ),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sims_sim::NeighborhoodRequestStatus::{Done, Failed, Pending};

    fn request(object: u16, status: NeighborhoodRequestStatus, age: u16) -> NeighborhoodRequest {
        NeighborhoodRequest {
            object,
            subject: 7,
            answer: 0,
            kind: NeighborhoodRequestKind::Remake,
            status,
            age,
        }
    }

    #[test]
    fn enqueue_appends_a_pending_request_with_answer_and_age_zero() {
        // 0x451310 to 0x451335, 0x46db3a.
        let mut world = World::empty();
        enqueue(&mut world, 3, -2, NeighborhoodRequestKind::Promote);
        enqueue(&mut world, 4, 9, NeighborhoodRequestKind::Remake);
        assert_eq!(
            world.neighborhood_requests,
            vec![
                NeighborhoodRequest {
                    object: 3,
                    subject: -2,
                    answer: 0,
                    kind: NeighborhoodRequestKind::Promote,
                    status: Pending,
                    age: 0,
                },
                NeighborhoodRequest {
                    object: 4,
                    subject: 9,
                    answer: 0,
                    kind: NeighborhoodRequestKind::Remake,
                    status: Pending,
                    age: 0,
                },
            ]
        );
    }

    #[test]
    fn take_served_looks_only_at_the_first_request_of_the_object() {
        // 0x46db65 to 0x46db82: the first node with the ID decides.
        let mut world = World::empty();
        world.neighborhood_requests = vec![
            request(5, Done, 1),
            request(3, Pending, 1),
            request(3, Done, 1),
        ];
        assert_eq!(take_served(&mut world, 3), None);
        assert_eq!(take_served(&mut world, 9), None);
        assert_eq!(world.neighborhood_requests.len(), 3);
        assert_eq!(take_served(&mut world, 5), Some(request(5, Done, 1)));
        assert_eq!(
            world.neighborhood_requests,
            vec![request(3, Pending, 1), request(3, Done, 1)]
        );
        world.neighborhood_requests[0].status = Failed;
        assert_eq!(take_served(&mut world, 3), Some(request(3, Failed, 1)));
        assert_eq!(take_served(&mut world, 3), Some(request(3, Done, 1)));
        assert!(world.neighborhood_requests.is_empty());
    }

    #[test]
    fn serve_marks_pending_requests_and_ages_every_request() {
        // 0x46dc04 to 0x46dc61, then 0x46dbab.
        let mut world = World::empty();
        world.neighborhood_requests = vec![
            request(1, Pending, 0),
            request(2, Done, 4),
            request(3, Pending, 98),
            request(4, Failed, 99),
        ];
        let mut served = Vec::new();
        let succeeded = serve(&mut world, |_, request| {
            served.push(request.object);
            request.subject = 0;
            request.answer = 40;
            Ok(request.object == 1)
        })
        .unwrap();
        assert!(succeeded);
        assert_eq!(served, vec![1, 3]);
        assert_eq!(
            world.neighborhood_requests,
            vec![
                NeighborhoodRequest {
                    subject: 0,
                    answer: 40,
                    ..request(1, Done, 1)
                },
                request(2, Done, 5),
                NeighborhoodRequest {
                    subject: 0,
                    answer: 40,
                    ..request(3, Failed, 99)
                },
            ]
        );
        // Nothing pending: nothing served, nothing succeeds, but the list
        // still ages and the request at 99 goes.
        let succeeded = serve(&mut world, |_, _| unreachable!()).unwrap();
        assert!(!succeeded);
        assert_eq!(world.neighborhood_requests.len(), 2);
        assert_eq!(world.neighborhood_requests[0].age, 2);
    }

    #[test]
    fn a_trap_keeps_what_was_served_before_it_and_ages_nothing() {
        let mut world = World::empty();
        world.neighborhood_requests = vec![request(1, Pending, 0), request(2, Pending, 0)];
        let error = serve(&mut world, |_, request| {
            if request.object == 2 {
                Err(Trap::unsupported("service".into()))
            } else {
                Ok(true)
            }
        })
        .unwrap_err();
        assert!(error.to_string().contains("service"));
        assert_eq!(
            world.neighborhood_requests,
            vec![request(1, Done, 0), request(2, Pending, 0)]
        );
    }

    #[test]
    fn native_service_fails_a_request_for_no_person_and_traps_for_a_person() {
        // 0x42db7c / 0x42ded8 and 0x42dba0 / 0x42defd: no person, failure.
        let mut world = World::empty();
        let mut asking = request(1, Pending, 0);
        assert_eq!(native_service(&world, &asking), Ok(false));
        asking.subject = -1;
        assert_eq!(native_service(&world, &asking), Ok(false));
        world.people.extend([3, 9]);
        asking.subject = 7;
        assert_eq!(native_service(&world, &asking), Ok(false));
        world.people.push(7);
        let trap = native_service(&world, &asking).unwrap_err();
        assert!(trap.to_string().contains("0x42db51"), "{trap}");
        asking.kind = NeighborhoodRequestKind::Promote;
        let trap = native_service(&world, &asking).unwrap_err();
        assert!(trap.to_string().contains("0x42e116"), "{trap}");
    }
}
