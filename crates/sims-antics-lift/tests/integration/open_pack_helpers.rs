//! Helpers shared by the integration test modules that load compiled objects into the VM
//! (`open_pack_behavioral`, `open_pack_household_sim`, `v2_compiler`).

use sims_antics::{CompiledPack, compile_pack_dir};
use sims_content::Catalog;
use sims_formats::behavior::{Behavior, InteractionTable};
use sims_formats::execution::{ObjectFunctions, Slots, constants};
use sims_formats::iff::Iff;
use sims_formats::lot::Array as LotArray;
use sims_formats::strings::StringTable;
use sims_vm::{DEFINITION_WORDS, Library};
use std::path::PathBuf;
use std::sync::OnceLock;

/// The repository's `open-pack/` directory.
pub fn open_pack_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("open-pack")
}

/// `open-pack/` compiled once per test binary ([`compile_pack_dir`]), for the tests that only
/// read it: each compile builds every object, so the tests share one.
pub fn compiled_open_pack() -> &'static CompiledPack {
    static PACK: OnceLock<CompiledPack> = OnceLock::new();
    PACK.get_or_init(|| compile_pack_dir(&open_pack_dir()).expect("compile open-pack"))
}

/// A VM [`Library`] of the BHAV, BCON, OBJf, OBJD, STR#, CTSS, FWAV, TTAB and SLOT chunks in
/// `iff` (other chunks are skipped), registering each OBJD in `catalog` as resource
/// `resource_id`.
#[track_caller]
pub fn load_iff_into_vm(iff: &Iff, resource_id: usize, catalog: &mut Catalog) -> Library {
    let mut lib = Library::default();
    for chunk in &iff.chunks {
        let data = iff.data(chunk);
        match &chunk.tag {
            b"BHAV" => {
                lib.behaviors
                    .insert(chunk.id, Behavior::parse(data).unwrap());
                lib.names.insert(chunk.id, chunk.label.clone());
            }
            b"BCON" => {
                lib.constants.insert(chunk.id, constants(data).unwrap());
            }
            b"OBJf" => {
                lib.callbacks
                    .insert(chunk.id, ObjectFunctions::parse(data).unwrap().entries);
            }
            b"OBJD" => {
                let mut words = [0i16; DEFINITION_WORDS];
                for (i, pair) in data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .take(DEFINITION_WORDS)
                    .enumerate()
                {
                    words[i] = i16::from_le_bytes(*pair);
                }
                let guid = u32::from(words[14] as u16) | (u32::from(words[15] as u16) << 16);
                let kind = words[9] as u16;
                let master = words[10] as u16;
                lib.definitions.insert(chunk.id, words);
                lib.definition_order.push(chunk.id);
                let idx = catalog.objects.len();
                catalog.objects.push(sims_content::Object {
                    guid,
                    resource: resource_id,
                    chunk: chunk.id,
                    kind,
                    master,
                });
                catalog.by_guid.insert(guid, idx);
            }
            b"STR#" => {
                let table = StringTable::parse(data).unwrap();
                let entries: Vec<String> = table.entries.into_iter().map(|e| e.text).collect();
                lib.strings.insert(chunk.id, entries);
            }
            b"CTSS" => {
                let table = StringTable::parse(data).unwrap();
                let entries: Vec<(u8, String)> = table
                    .entries
                    .into_iter()
                    .map(|e| (e.language, e.text))
                    .collect();
                lib.catalog_strings.insert(chunk.id, entries);
            }
            b"FWAV" => {
                let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
                let name: String = data[..end].iter().map(|&b| char::from(b)).collect();
                lib.sounds.insert(chunk.id, name);
            }
            b"TTAB" => {
                lib.interactions
                    .insert(chunk.id, InteractionTable::parse(data).ok());
            }
            b"SLOT" => {
                let slots = Slots::parse(data).unwrap().entries;
                let containers = slots.iter().filter(|s| s.kind == 0).count();
                lib.containers.insert(chunk.id, containers);
                lib.slots.insert(chunk.id, slots);
            }
            _ => {}
        }
    }
    lib
}

/// A 64x64 lot array of `stride`-byte cells, each byte `fill`.
pub fn make_lot_array(stride: usize, fill: u8) -> LotArray {
    LotArray {
        width: 64,
        height: 64,
        stride,
        encoding: 0,
        data: vec![fill; 64 * 64 * stride],
    }
}
