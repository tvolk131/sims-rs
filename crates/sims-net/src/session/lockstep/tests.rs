//! Unit tests for the lockstep node.

use super::*;
use crate::transport::MemoryMesh;

#[test]
fn peer_prunes_applied_command_seq_maps_when_other_player_leaves() {
    let mesh = MemoryMesh::new(188);
    let manifest = ManifestDigest([0x88; 32]);
    let mut t1 = mesh.add_node("mem:p1-prune");
    let host_addr = t1.local_address().clone();
    let mut t2 = mesh.add_node("mem:p2-prune");
    let mut t3 = mesh.add_node("mem:p3-prune");

    let mut n1 = LockstepNode::new_host(
        "Host",
        Some("mem:p1-prune".into()),
        manifest,
        SessionConfig::default(),
    );
    t2.connect(&host_addr).unwrap();
    t3.connect(&host_addr).unwrap();
    let mut n2 = LockstepNode::new_peer(
        "P2",
        Some("mem:p2-prune".into()),
        manifest,
        host_addr.clone(),
    );
    let mut n3 = LockstepNode::new_peer("P3", Some("mem:p3-prune".into()), manifest, host_addr);

    for _ in 0..8 {
        n1.poll(&mut t1);
        n2.poll(&mut t2);
        n3.poll(&mut t3);
        mesh.step();
    }
    let p3_id = n3.local_player_id().expect("P3 id");

    // Advance tick 1 so P2 and P3 are active, then P3 submits a focus
    // acquire so both sequence maps record P3 on P2.
    n1.advance_host_tick(&mut t1).unwrap();
    for _ in 0..6 {
        n1.poll(&mut t1);
        n2.poll(&mut t2);
        n3.poll(&mut t3);
        let _ = n1.step_next_tick(true).unwrap();
        let _ = n2.step_next_tick(true).unwrap();
        let _ = n3.step_next_tick(true).unwrap();
        mesh.step();
    }
    n3.submit_command(
        &mut t3,
        Command::AcquireFocusPause {
            max_explicit_pause_epoch: None,
        },
    )
    .unwrap();
    for _ in 0..4 {
        mesh.step();
        n1.poll(&mut t1);
    }
    n1.advance_host_tick(&mut t1).unwrap();
    for _ in 0..6 {
        n1.poll(&mut t1);
        n2.poll(&mut t2);
        n3.poll(&mut t3);
        let _ = n1.step_next_tick(true).unwrap();
        let _ = n2.step_next_tick(true).unwrap();
        let _ = n3.step_next_tick(true).unwrap();
        mesh.step();
    }
    assert!(n2.applied_peer_seqs.contains_key(&p3_id));
    assert!(n2.applied_peer_focus_acquire_seqs.contains_key(&p3_id));

    // P3 leaves gracefully -> host processes Goodbye (`remove_host_peer`)
    // and queues `PlayerLeft`, but before `PlayerLeft` commits in a batch
    // the host must retain P3's sequence history for any interim snapshot.
    n3.leave_gracefully(&mut t3).unwrap();
    for _ in 0..6 {
        mesh.step();
        n1.poll(&mut t1);
    }
    assert!(
        n1.session().players.contains_key(&p3_id),
        "P3 is still in session.players until PlayerLeft commits"
    );
    assert!(
        n1.applied_peer_seqs.contains_key(&p3_id),
        "host must keep departed peer seq history until PlayerLeft commits"
    );
    assert!(
        n1.applied_peer_focus_acquire_seqs.contains_key(&p3_id),
        "host must keep departed peer focus-acquire seq history until PlayerLeft commits"
    );

    // Once the batch carrying `PlayerLeft` commits, both host and surviving
    // peer prune P3 from both sequence tracking maps.
    n1.advance_host_tick(&mut t1).unwrap();
    for _ in 0..6 {
        n1.poll(&mut t1);
        n2.poll(&mut t2);
        let _ = n1.step_next_tick(true).unwrap();
        let _ = n2.step_next_tick(true).unwrap();
        mesh.step();
    }
    assert!(!n1.session().players.contains_key(&p3_id));
    assert!(
        !n1.applied_peer_seqs.contains_key(&p3_id),
        "host must prune departed player from applied_peer_seqs once PlayerLeft commits"
    );
    assert!(
        !n1.applied_peer_focus_acquire_seqs.contains_key(&p3_id),
        "host must prune departed player from applied_peer_focus_acquire_seqs once PlayerLeft commits"
    );
    assert!(!n2.session().players.contains_key(&p3_id));
    assert!(
        !n2.applied_peer_seqs.contains_key(&p3_id),
        "peer must prune departed player from applied_peer_seqs"
    );
    assert!(
        !n2.applied_peer_focus_acquire_seqs.contains_key(&p3_id),
        "peer must prune departed player from applied_peer_focus_acquire_seqs"
    );
}
