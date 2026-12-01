//! The memory layout of objects and the world changed (boxed person and
//! multipart records, inline temps, parameters and locals, copy-on-write
//! world fields) without changing a byte of what they serialize to: saves
//! (`Saved::FORMAT` 18), co-op messages (`PROTOCOL_VERSION` 11) and world
//! hashes are postcard encodings of these types. These tests hold each new
//! type to the old type's exact bytes.

use crate::world::{object, person};
use serde::Serialize;
use sims_formats::inline_words::InlineWords;
use sims_formats::saved_objects::{Frame, Multipart, Person, Relationship, Slot};
use sims_sim::{CowBox, CowMap, Object};
use std::collections::BTreeMap;

fn bytes(value: &impl Serialize) -> Vec<u8> {
    postcard::to_allocvec(value).unwrap()
}

/// Words of `len`, mixing signs and sizes, so every varint width shows up.
fn words(len: usize) -> Vec<i16> {
    (0..len)
        .map(|n| {
            let n = n as i32;
            ((n * 7919) % 65_536 - 32_768) as i16
        })
        .collect()
}

#[test]
fn inline_words_encode_exactly_as_a_vec() {
    // 0..=8 stay inline, 9 spills, 127/128 cross the one-byte length
    // prefix, 300 is far past it.
    for len in [0, 1, 2, 7, 8, 9, 16, 127, 128, 300] {
        let vec = words(len);
        let inline = InlineWords::from(vec.clone());
        assert_eq!(inline.is_inline(), len <= InlineWords::INLINE);
        let encoded = bytes(&vec);
        assert_eq!(bytes(&inline), encoded, "{len} words");
        let decoded: InlineWords = postcard::from_bytes(&encoded).unwrap();
        assert_eq!(decoded, vec, "{len} words");
        let back: Vec<i16> = postcard::from_bytes(&bytes(&decoded)).unwrap();
        assert_eq!(back, vec, "{len} words");
    }
    // A list that grew past eight and was cut back stays on the heap but
    // still encodes as its words.
    let mut shrunk = InlineWords::from(words(12));
    shrunk.truncate(3);
    assert!(!shrunk.is_inline());
    assert_eq!(bytes(&shrunk), bytes(&words(3)));
}

/// [`Frame`] as it was, with `Vec` parameters and locals.
#[derive(Serialize)]
struct OldFrame {
    stack_object: i16,
    tree: u16,
    node: u16,
    parameters: Vec<i16>,
    locals: Vec<i16>,
    primitive_state: i32,
    code_owner_type: i16,
}

impl From<&Frame> for OldFrame {
    fn from(f: &Frame) -> Self {
        Self {
            stack_object: f.stack_object,
            tree: f.tree,
            node: f.node,
            parameters: f.parameters.to_vec(),
            locals: f.locals.to_vec(),
            primitive_state: f.primitive_state,
            code_owner_type: f.code_owner_type,
        }
    }
}

/// [`Object`] as it was: `Vec` temps, unboxed multipart and person records.
#[derive(Serialize)]
struct OldObject {
    id: u16,
    guid: u32,
    footprint: [i32; 4],
    position: [i32; 3],
    unknown_short: i16,
    attributes: Vec<i16>,
    temps: Vec<i16>,
    data: Vec<i16>,
    obsolete_word: i16,
    stack_capacity_bytes: i32,
    stack: Vec<OldFrame>,
    relationship_flag: i32,
    relationships: Vec<Relationship>,
    slots: Vec<Slot>,
    dynamic_sprites: Vec<i16>,
    multipart: Option<Multipart>,
    portal: Option<Vec<f32>>,
    person: Option<Person>,
    registry_word: Option<i32>,
    last_result: bool,
    removal_skips_resets: bool,
    selected: bool,
}

impl From<&Object> for OldObject {
    fn from(o: &Object) -> Self {
        Self {
            id: o.id,
            guid: o.guid,
            footprint: o.footprint,
            position: o.position,
            unknown_short: o.unknown_short,
            attributes: o.attributes.clone(),
            temps: o.temps.to_vec(),
            data: o.data.clone(),
            obsolete_word: o.obsolete_word,
            stack_capacity_bytes: o.stack_capacity_bytes,
            stack: o.stack.iter().map(OldFrame::from).collect(),
            relationship_flag: o.relationship_flag,
            relationships: o.relationships.clone(),
            slots: o.slots.clone(),
            dynamic_sprites: o.dynamic_sprites.clone(),
            multipart: o.multipart.as_deref().cloned(),
            portal: o.portal.clone(),
            person: o.person.as_deref().cloned(),
            registry_word: o.registry_word,
            last_result: o.last_result,
            removal_skips_resets: o.removal_skips_resets,
            selected: o.selected,
        }
    }
}

#[test]
fn frames_encode_exactly_as_before() {
    for (params, locals) in [(0, 0), (4, 1), (8, 8), (9, 0), (2, 20)] {
        let frame = Frame {
            stack_object: -3,
            tree: 0x8123,
            node: 17,
            parameters: words(params).into(),
            locals: words(locals).into(),
            primitive_state: -77,
            code_owner_type: 300,
        };
        assert_eq!(
            bytes(&frame),
            bytes(&OldFrame::from(&frame)),
            "{params} parameters, {locals} locals"
        );
        let decoded: Frame = postcard::from_bytes(&bytes(&OldFrame::from(&frame))).unwrap();
        assert_eq!(bytes(&decoded), bytes(&frame));
    }
}

#[test]
fn boxed_records_encode_exactly_as_unboxed_ones() {
    let some = Some(Box::new(person()));
    assert_eq!(bytes(&some), bytes(&some.as_deref().cloned()));
    let none: Option<Box<Person>> = None;
    assert_eq!(bytes(&none), bytes(&None::<Person>));
    let multipart = Multipart {
        offset: [1, -2, 3],
        group: [4, 5, -6],
        parent: -7,
    };
    assert_eq!(
        bytes(&Some(Box::new(multipart.clone()))),
        bytes(&Some(multipart))
    );
}

#[test]
fn objects_encode_exactly_as_before() {
    let plain = object(5, 0x1234_5678);
    let mut sim = object(6, 0x0bad_cafe);
    sim.person = Some(Box::new(person()));
    sim.multipart = Some(Box::new(Multipart {
        offset: [0, 16, 0],
        group: [1, 2, 3],
        parent: 5,
    }));
    sim.temps = words(8).into();
    sim.stack.push(Frame {
        stack_object: 6,
        tree: 280,
        node: 0,
        parameters: words(12).into(),
        locals: words(3).into(),
        primitive_state: 1,
        code_owner_type: 2,
    });
    for o in [&plain, &sim] {
        let old = OldObject::from(o);
        assert_eq!(bytes(o), bytes(&old), "object {}", o.id);
        let decoded: Object = postcard::from_bytes(&bytes(&old)).unwrap();
        assert_eq!(bytes(&decoded), bytes(&old), "object {}", o.id);
    }
}

#[test]
fn copy_on_write_world_fields_encode_exactly_as_their_values() {
    let map: BTreeMap<u16, u32> = (0..300).map(|n| (n * 3, u32::from(n) << 9)).collect();
    assert_eq!(bytes(&CowBox::new(map.clone())), bytes(&map));
    let cow: CowMap<u16, u32> = map.clone().into();
    assert_eq!(bytes(&cow), bytes(&map));
    let list: Option<CowBox<Vec<String>>> = Some(CowBox::new(vec!["a".into(), "bc".into()]));
    assert_eq!(
        bytes(&list),
        bytes(&Some(vec!["a".to_owned(), "bc".to_owned()]))
    );
}

/// The layout this change bought: objects and frames stay small enough that
/// copying them on write (every interactive tick) and pushing frames stays
/// cheap. Bounds, not exact sizes, so a compiler's layout choices do not
/// break the build; a field that grows the types past them should be boxed.
#[test]
fn objects_and_frames_stay_small() {
    assert!(
        size_of::<Object>() <= 288,
        "Object is {} bytes",
        size_of::<Object>()
    );
    assert!(
        size_of::<Frame>() <= 80,
        "Frame is {} bytes",
        size_of::<Frame>()
    );
    assert!(
        size_of::<InlineWords>() <= 32,
        "InlineWords is {} bytes",
        size_of::<InlineWords>()
    );
}
