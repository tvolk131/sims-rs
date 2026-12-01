//! End-to-end golden baseline for the two wire formats a world travels in:
//! a checked save ([`Saved::encode`], `FORMAT` 18) and a co-op snapshot
//! ([`Lot::coop_snapshot_bytes`] inside a `sims_net::SnapshotEnvelope`,
//! `PROTOCOL_VERSION` 12).
//!
//! `sims-sim`'s `layout` tests hold each in-memory type to the bytes of the
//! type it replaced. These tests pin the whole payload: one built world
//! that carries a plain object, a person with a multipart record, a frame
//! whose words stay inline and one whose words spill, and filled
//! copy-on-write boxes and maps. Its bytes are hashed against constants
//! and decoded back to the same bytes. A change that moves any byte fails
//! here, and has to bump `Saved::FORMAT` or `PROTOCOL_VERSION` (with a
//! migration) before the constants are re-pinned.
//!
//! The world is built by hand here, not booted and not shared with other
//! tests' fixtures, so a behaviour fix or a fixture edit elsewhere leaves
//! these hashes alone. If they move, first find which value moved and why:
//! a change to this file's fixture is re-pinned as is; a change to what a
//! type serializes needs the version bump.

use super::*;
use sims_formats::inline_words::InlineWords;
use sims_formats::saved_objects::Multipart;
use sims_net::{CommandSeq, SnapshotEnvelope};
use sims_sim::{BoundSlot, PersonOutfit};

/// `sha256` of [`World::encode`] for [`golden_world`].
const WORLD_ENCODE_SHA256: &str =
    "cb9283e7eb637f41fd9bcc58952a66432aed2e58dfcbe359a15fe4252b0d28a6";
const WORLD_ENCODE_LEN: usize = 2477;
/// [`World::hash`] of [`golden_world`]: the same digest, since the hash
/// streams the canonical encoding.
const WORLD_HASH: &str = "cb9283e7eb637f41fd9bcc58952a66432aed2e58dfcbe359a15fe4252b0d28a6";
/// `sha256` of [`Saved::encode`] for the golden lot.
const SAVED_SHA256: &str = "d81b2dbf8d5b465e6fb4d5d607dfe772c428d38faaaaab6f980d9918569f3e9a";
const SAVED_LEN: usize = 2852;
/// `sha256` of [`Lot::coop_snapshot_bytes`] for the golden lot in a
/// two-player session.
const COOP_SNAPSHOT_SHA256: &str =
    "d206451605421d1cec6d5e68fb089807110546ddb642179dfa6dec9628d7016b";
const COOP_SNAPSHOT_LEN: usize = 2897;
/// [`Lot::coop_world_hash`] of the golden lot in that session.
const COOP_WORLD_HASH: &str = "b49dceb0b96c2b9c482a9627c01950755b35061d84ece8075235eede2bfdca23";
/// `sha256` of the `SnapshotEnvelope` that carries the snapshot.
const ENVELOPE_SHA256: &str = "cde24f5f9b3469d86fa6ff7a7fd1e7257b63542fd5da7163d42e2cc167bec73e";
const ENVELOPE_LEN: usize = 2962;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Words of `len`, mixing signs and sizes, so every varint width shows up.
fn words(len: usize, seed: i32) -> InlineWords {
    (0..len)
        .map(|n| {
            let n = n as i32 + seed;
            ((n * 7919) % 65_536 - 32_768) as i16
        })
        .collect::<Vec<_>>()
        .into()
}

fn slot(suit: &str, texture: &str, has_head: Option<bool>) -> BoundSlot {
    BoundSlot {
        suit: suit.into(),
        texture: texture.into(),
        has_head,
        ..BoundSlot::default()
    }
}

fn idle_interaction() -> Interaction {
    Interaction {
        join: 0,
        uid: 0,
        caller: 0,
        target: 0,
        icon: 0,
        table_index: -1,
        args: [0; 4],
        priority: 0,
        action: 0,
        attenuation: 0.0,
        flags: 0,
    }
}

/// An object with `id`'s word in data 11 and nothing else set.
fn golden_object(id: u16, guid: u32, position: [i32; 3]) -> Object {
    let mut data = vec![0; 128];
    data[11] = id as i16;
    Object {
        id,
        guid,
        footprint: [0; 4],
        position,
        unknown_short: 0,
        attributes: vec![0; 8],
        temps: [0; 8].into(),
        data,
        obsolete_word: 0,
        stack_capacity_bytes: 0,
        stack: Vec::new(),
        relationship_flag: 0,
        relationships: Vec::new(),
        slots: Vec::new(),
        dynamic_sprites: Vec::new(),
        multipart: None,
        portal: None,
        person: None,
        registry_word: None,
        last_result: false,
        removal_skips_resets: false,
        selected: false,
    }
}

/// [`golden_object`] with an idle person record.
fn golden_person(id: u16, guid: u32, position: [i32; 3]) -> Object {
    let person = Person {
        animation_events: 0,
        engaged: 0,
        appearance: Default::default(),
        accessories: Vec::new(),
        animations: Default::default(),
        routing_state: 0,
        floats: [0.0; 9],
        previous_motives: [0.0; 16],
        motives: [0.0; 16],
        data: vec![0; sims_sim::neighbors::PERSON_WORDS],
        routing_frames: 0,
        active: idle_interaction(),
        last: idle_interaction(),
        queue: Vec::new(),
        object_uses: Vec::new(),
        motive_deltas: Vec::new(),
    };
    Object {
        person: Some(Box::new(person)),
        ..golden_object(id, guid, position)
    }
}

/// The envelope a host sends a joining peer: the snapshot plus one stamped
/// command and one stamped focus acquire.
fn golden_envelope(session: SessionState, snapshot: Vec<u8>) -> SnapshotEnvelope {
    SnapshotEnvelope {
        session,
        redb_bytes: snapshot,
        stamped_command_seqs: BTreeMap::from([(PlayerId(1), CommandSeq(4))]),
        stamped_focus_acquire_seqs: BTreeMap::from([(PlayerId(2), CommandSeq(2))]),
    }
}

/// Three people and one plain object of this file's own, with every shape
/// this baseline covers filled in, and the program and catalog of
/// [`run_expr_world`] (neither is written to the wire).
fn golden_world() -> (Program, Catalog, World) {
    let (program, catalog, _) = run_expr_world();
    let mut world = World::empty();
    world.size = 64;
    world.globals = vec![0; 64];
    world.globals[GLOBAL_SELECTED] = 10;
    world.types.insert(1, 0x1001);
    world.types.insert(2, 0x1002);
    world.types.insert(3, 0x1003);
    world.types.insert(4, 0x2001);
    let at = [160, 320, 1];
    world.objects.insert(10, golden_person(10, 0x1001, at));
    world.objects.insert(20, golden_person(20, 0x1002, at));
    world.objects.insert(30, golden_person(30, 0x1003, at));
    world.objects.insert(40, golden_object(40, 0x2001, at));
    world.order = vec![10, 20, 30, 40];
    world.people = vec![10, 20, 30];
    world.objects.get_mut(&10).expect("person 10").selected = true;

    // Person 10: a multipart record and a frame whose words stay inline.
    let sim = world.objects.get_mut(&10).expect("person 10");
    sim.multipart = Some(Box::new(Multipart {
        offset: [0, 16, -1],
        group: [1, 2, 3],
        parent: 40,
    }));
    sim.temps = words(8, 3);
    sim.stack.push(Frame {
        stack_object: 10,
        tree: 4097,
        node: 0,
        parameters: words(4, 1),
        locals: words(8, 2),
        primitive_state: 0,
        code_owner_type: 0,
    });
    // Person 20: one frame whose parameters spill and one whose locals do,
    // under a tree word with the dispatch-hook bit set.
    let sim = world.objects.get_mut(&20).expect("person 20");
    sim.stack.push(Frame {
        stack_object: 20,
        tree: 4098,
        node: 0,
        parameters: words(12, 5),
        locals: words(1, 6),
        primitive_state: -77,
        code_owner_type: 1,
    });
    sim.stack.push(Frame {
        stack_object: 40,
        tree: Frame::TREE_FLAG | 4099,
        node: 0,
        parameters: words(0, 0),
        locals: words(20, 7),
        primitive_state: 1,
        code_owner_type: 300,
    });
    // Object 40 stays plain apart from a word or two.
    let plain = world.objects.get_mut(&40).expect("object 40");
    plain.data[3] = -1234;
    plain.attributes[0] = 300;

    // Copy-on-write boxes: tables of loaded skeletons, suits and outfits.
    world
        .loaded_indexed_skeletons
        .insert("skeleton_b".into(), Some("pack_b.bcf".into()));
    world
        .loaded_indexed_suits
        .insert("suit_b".into(), Some(true));
    world.loaded_indexed_suit_bones.insert(
        "suit_b".into(),
        vec![vec!["bone_root".into(), "bone_spine".into()]],
    );
    world
        .loaded_indexed_suit_catalogs
        .insert("suit_b".into(), "pack_b.bcf".into());
    world.made_outfits.insert(
        0x1002,
        BTreeMap::from([(0, "row_zero".to_owned()), (3, "row_three".to_owned())]),
    );
    world.suit_scan_cache = Some(vec!["suit_a".to_owned(), "suit_b".to_owned()].into());
    world.runtime_added_suits.push("suit_b".into());

    // Copy-on-write map: person 10's live outfit, with metadata.
    let mut outfit = PersonOutfit::new();
    outfit.head = Some(slot("head_a", "head_tex", Some(true)));
    outfit.body = Some(slot("body_a", "body_tex", None));
    outfit
        .accessories
        .push(slot("hat_a", "hat_tex", Some(false)));
    outfit.last_dressed = [1, 2, -1, 4];
    outfit.initialized = true;
    let order = outfit.next_order();
    if let Some(head) = outfit.head.as_mut() {
        head.order = order;
        head.catalog = Some("pack_a.bcf".into());
    }
    world.person_outfits.insert(10, outfit);
    (program, catalog, world)
}

/// [`golden_world`] in a lot whose save also carries its own text tables.
fn golden_lot() -> Lot {
    let (program, catalog, world) = golden_world();
    let mut lot = synthetic_coop_lot(program, catalog, world, Frames::parse("none").unwrap());
    lot.ticks = 1234;
    lot.last_dialog_text = "a dialog's text".into();
    lot.character_names.insert(0x1002, "made character".into());
    lot.lot_name = "lot name".into();
    lot.lot_description = "lot description".into();
    lot
}

/// The baseline covers what it says it does.
#[test]
fn the_golden_world_holds_every_shape_it_pins() {
    let (_, _, world) = golden_world();
    let objects: Vec<&Object> = world.objects.values().collect();
    assert!(
        objects
            .iter()
            .any(|o| o.person.is_none() && o.multipart.is_none() && o.stack.is_empty()),
        "a plain object"
    );
    assert!(
        objects
            .iter()
            .any(|o| o.person.is_some() && o.multipart.is_some()),
        "a person with a multipart record"
    );
    let frames: Vec<&Frame> = objects.iter().flat_map(|o| o.stack.iter()).collect();
    assert!(
        frames
            .iter()
            .any(|f| f.parameters.is_inline() && f.locals.is_inline()),
        "an inline frame"
    );
    assert!(
        frames.iter().any(|f| !f.parameters.is_inline()),
        "spilled parameters"
    );
    assert!(
        frames.iter().any(|f| !f.locals.is_inline()),
        "spilled locals"
    );
    assert!(!world.person_outfits.is_empty(), "a filled CowMap");
    assert!(!world.made_outfits.is_empty(), "a filled CowBox");
}

#[test]
fn saved_format_18_and_coop_protocol_12_match_their_golden_bytes() {
    assert_eq!(crate::boot::save::FORMAT, 18, "re-pin after a format bump");
    assert_eq!(
        sims_net::PROTOCOL_VERSION,
        12,
        "re-pin after a protocol bump"
    );
    assert_eq!(COOP_SNAPSHOT_VERSION, 3, "re-pin after a snapshot bump");

    // The world alone: its canonical encoding and its hash.
    let (_, _, world) = golden_world();
    let world_bytes = world.encode();
    let world_hash = world.hash();

    // A checked save of the lot that holds it.
    let mut lot = golden_lot();
    let saved_bytes = lot.save().expect("save").encode();

    // The same lot in a two-player session: snapshot, fingerprint, and the
    // envelope that carries both to a joining peer.
    let session = two_player_session(Some(10), Some(20));
    lot.attach_coop_context(
        CoopVmContext::new(session.clone()).with_frames(Frames::parse("none").unwrap()),
    )
    .expect("attach");
    let snapshot = lot.coop_snapshot_bytes().expect("snapshot");
    let coop_hash = lot.coop_world_hash();
    let envelope = golden_envelope(session.clone(), snapshot.clone());
    let envelope_bytes = envelope.encode().expect("envelope");

    let actual = [
        ("WORLD_ENCODE_SHA256", sha256(&world_bytes)),
        ("WORLD_ENCODE_LEN", world_bytes.len().to_string()),
        ("WORLD_HASH", hex(&world_hash)),
        ("SAVED_SHA256", sha256(&saved_bytes)),
        ("SAVED_LEN", saved_bytes.len().to_string()),
        ("COOP_SNAPSHOT_SHA256", sha256(&snapshot)),
        ("COOP_SNAPSHOT_LEN", snapshot.len().to_string()),
        ("COOP_WORLD_HASH", hex(&coop_hash)),
        ("ENVELOPE_SHA256", sha256(&envelope_bytes)),
        ("ENVELOPE_LEN", envelope_bytes.len().to_string()),
    ];
    let expected = [
        WORLD_ENCODE_SHA256.to_owned(),
        WORLD_ENCODE_LEN.to_string(),
        WORLD_HASH.to_owned(),
        SAVED_SHA256.to_owned(),
        SAVED_LEN.to_string(),
        COOP_SNAPSHOT_SHA256.to_owned(),
        COOP_SNAPSHOT_LEN.to_string(),
        COOP_WORLD_HASH.to_owned(),
        ENVELOPE_SHA256.to_owned(),
        ENVELOPE_LEN.to_string(),
    ];
    let drift: Vec<String> = actual
        .iter()
        .zip(&expected)
        .filter(|((_, got), want)| got != *want)
        .map(|((name, got), want)| format!("{name}: pinned {want:?}, now {got:?}"))
        .collect();
    assert!(
        drift.is_empty(),
        "the golden wire bytes moved. Find out why before re-pinning: a change to this \
         file's fixture is re-pinned as is, a change to what a type serializes needs a \
         Saved::FORMAT or PROTOCOL_VERSION bump with a migration:\n{}",
        drift.join("\n")
    );
}

/// Each payload decodes and encodes back to exactly its own bytes, and a
/// second lot restored from the snapshot writes the same snapshot and
/// fingerprint.
#[test]
fn saved_and_coop_snapshot_round_trip_byte_for_byte() {
    let lot = golden_lot();
    let saved = lot.save().expect("save");
    let bytes = saved.encode();
    let strict = Saved::decode_strict(&bytes).expect("strict decode");
    assert_eq!(
        sha256(&strict.encode()),
        sha256(&bytes),
        "strict decode re-encodes exactly"
    );
    let checked = Saved::decode(&bytes).expect("checked decode");
    assert_eq!(
        sha256(&checked.encode()),
        sha256(&bytes),
        "checked decode re-encodes exactly"
    );
    assert_eq!(strict.world().hash(), lot.world.hash());

    let mut host = golden_lot();
    let session = two_player_session(Some(10), Some(20));
    let frames = || Frames::parse("none").unwrap();
    host.attach_coop_context(CoopVmContext::new(session.clone()).with_frames(frames()))
        .expect("attach host");
    let snapshot = host.coop_snapshot_bytes().expect("snapshot");
    let fingerprint = host.coop_state_fingerprint(&session);

    let (program, catalog, _) = run_expr_world();
    let mut peer = synthetic_coop_lot(program, catalog, World::empty(), frames());
    peer.attach_coop_context(CoopVmContext::new(session.clone()).with_frames(frames()))
        .expect("attach peer");
    peer.restore_coop_snapshot_verified(&snapshot, session.clone(), fingerprint)
        .expect("restore");
    assert_eq!(
        sha256(&peer.coop_snapshot_bytes().expect("re-snapshot")),
        sha256(&snapshot),
        "the restored peer writes the host's snapshot"
    );
    assert_eq!(peer.coop_world_hash(), host.coop_world_hash());
    assert_eq!(
        sha256(&peer.save().expect("peer save").encode()),
        sha256(&host.save().expect("host save").encode()),
        "the restored peer saves the host's bytes"
    );

    let envelope = golden_envelope(session, snapshot);
    let encoded = envelope.encode().expect("envelope");
    let decoded = SnapshotEnvelope::decode(&encoded).expect("decode envelope");
    assert_eq!(decoded, envelope);
    assert_eq!(decoded.encode().expect("re-encode"), encoded);
}
