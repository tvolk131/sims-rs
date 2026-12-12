//! The starter person and neighborhood IFFs, and the field writer they share.

use super::*;

/// Builds a self-contained clean-room character `.iff` (`OBJD` kind=2, `OBJf`,
/// `BHAV` Init + `IdleForInput` Main, `CTSS`, `PALT`/`SPR2`/`DGRP`) for a starter Sim
/// so `House01.iff` resolves every saved GUID from the emitted bundle.
pub fn build_starter_sim_iff(sim: &StarterSimSpec) -> Result<Vec<u8>> {
    let script = r#"
tree 4096 "Init" {
    return true;
}

tree 4097 "Main" (args: 1) {
    while 0 == 0 {
        param[0] := 1;
        idle_for_input(param[0], 1);
    }
}
"#;
    let compiled = compile_antics(script)?;
    let mut chunks = Vec::new();

    let mut objd_spec = ObjdSpec::new(128, &sim.name, sim.guid);
    objd_spec.object_type = 2; // Person
    objd_spec.price = 0;
    objd_spec.base_graphic_id = 100;
    objd_spec.num_graphics = 1;
    objd_spec.tree_table_id = 0;
    objd_spec.slots_id = 0;
    objd_spec.catalog_strings_id = 128;
    objd_spec.init_id = 4096;
    objd_spec.main_id = 4097;
    objd_spec.num_attributes = 0;
    chunks.push(ChunkData {
        tag: *b"OBJD",
        id: 128,
        flags: IFF_CONVERTED_FLAG,
        label: sim.name.clone(),
        data: encode_objd(&objd_spec.to_chunk())?,
    });

    let objf = ObjfChunk::new(
        128,
        format!("{} Functions", sim.name),
        vec![
            ObjectFunction {
                condition: 0,
                action: 4096,
            },
            ObjectFunction {
                condition: 0,
                action: 4097,
            },
        ],
    );
    chunks.push(ChunkData {
        tag: *b"OBJf",
        id: 128,
        flags: IFF_CONVERTED_FLAG,
        label: objf.label.clone(),
        data: encode_objf(&objf)?,
    });

    for (&id, bhav) in &compiled.behaviors {
        chunks.push(ChunkData {
            tag: *b"BHAV",
            id,
            flags: IFF_CONVERTED_FLAG,
            label: bhav.label.clone(),
            data: encode_bhav(bhav)?,
        });
    }

    let ctss = StringTableChunk::new(
        *b"CTSS",
        128,
        sim.name.clone(),
        StringFormat::Localized,
        vec![
            StringEntry::english(&sim.name),
            StringEntry::english("Clean-room starter household Sim."),
        ],
    );
    chunks.push(ChunkData {
        tag: *b"CTSS",
        id: 128,
        flags: IFF_CONVERTED_FLAG,
        label: ctss.label.clone(),
        data: encode_string_table(&ctss)?,
    });

    let spec = SpriteSpec {
        shape: FurnitureShape::FloorLamp,
        primary_rgb: [104, 148, 198],
        accent_rgb: [228, 192, 160],
        trim_rgb: [66, 78, 96],
    };
    let art = generate_furniture_sprites(&spec, 100, 100, 100, &sim.name);
    chunks.push(ChunkData {
        tag: *b"PALT",
        id: art.palt.id,
        flags: IFF_CONVERTED_FLAG,
        label: art.palt.label.clone(),
        data: encode_palt(&art.palt)?,
    });
    chunks.push(ChunkData {
        tag: *b"SPR2",
        id: art.spr2.id,
        flags: IFF_CONVERTED_FLAG,
        label: art.spr2.label.clone(),
        data: encode_spr2(&art.spr2)?,
    });
    chunks.push(ChunkData {
        tag: *b"DGRP",
        id: art.dgrp.id,
        flags: IFF_CONVERTED_FLAG,
        label: art.dgrp.label.clone(),
        data: encode_dgrp(&art.dgrp)?,
    });

    encode_iff_with_rsmp(&chunks)
}

/// Builds a clean-room `Neighborhood.iff` containing `NGBH`, `NBRS` (both starter
/// Sims), `FAMI` #1 (v9), and `FAMs` #1.
pub fn build_starter_neighborhood_iff(manifest: &StarterHouseManifest) -> Result<Vec<u8>> {
    let mut chunks = Vec::new();

    // NGBH #1 (version 73)
    let mut ngbh = Vec::new();
    ngbh.extend_from_slice(&0u32.to_le_bytes());
    ngbh.extend_from_slice(&73u32.to_le_bytes());
    ngbh.extend_from_slice(b"HBGN");
    for _ in 0..16 {
        ngbh.extend_from_slice(&0i16.to_le_bytes());
    }
    ngbh.extend_from_slice(&0u32.to_le_bytes()); // inventories count
    // 11 option bytes in file order: (0,1), (2,3), (10), (4,5,6,7), (8,9)
    ngbh.extend_from_slice(&[0, 1, 0, 1, 1, 0, 1, 0, 1, 0, 1]);
    chunks.push(ChunkData {
        tag: *b"NGBH",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: "Neighborhood".to_owned(),
        data: ngbh,
    });

    // NBRS #1 (version 10)
    let mut nbrs = Vec::new();
    nbrs.extend_from_slice(&0u32.to_le_bytes());
    nbrs.extend_from_slice(&10u32.to_le_bytes());
    nbrs.extend_from_slice(b"SRBN");
    nbrs.extend_from_slice(&(manifest.sims.len() as u32).to_le_bytes());
    for sim in &manifest.sims {
        nbrs.extend_from_slice(&1i32.to_le_bytes()); // present
        nbrs.extend_from_slice(&10u32.to_le_bytes()); // neighbor version 10
        nbrs.extend_from_slice(&1i32.to_le_bytes()); // version_extra
        write_padded_cstr(&mut nbrs, &sim.name)?;
        nbrs.extend_from_slice(&0i32.to_le_bytes()); // unknown_zero
        nbrs.extend_from_slice(&1i32.to_le_bytes()); // person_mode > 0
        for w in build_person_data(sim, manifest.lot_number as i16) {
            nbrs.extend_from_slice(&w.to_le_bytes());
        }
        nbrs.extend_from_slice(&sim.neighbor_id.to_le_bytes());
        nbrs.extend_from_slice(&sim.guid.to_le_bytes());
        nbrs.extend_from_slice(&(-1i32).to_le_bytes()); // unknown_negative
        nbrs.extend_from_slice(&0u32.to_le_bytes()); // rel_count
    }
    chunks.push(ChunkData {
        tag: *b"NBRS",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: "Neighbors".to_owned(),
        data: nbrs,
    });

    // FAMI #1 (version 9)
    let mut fami = Vec::new();
    fami.extend_from_slice(&0u32.to_le_bytes());
    fami.extend_from_slice(&9u32.to_le_bytes());
    fami.extend_from_slice(b"IMAF");
    fami.extend_from_slice(&manifest.lot_number.to_le_bytes());
    fami.extend_from_slice(&1i32.to_le_bytes()); // family number
    fami.extend_from_slice(&manifest.funds.to_le_bytes());
    fami.extend_from_slice(&0i32.to_le_bytes()); // architecture_value
    fami.extend_from_slice(&0i32.to_le_bytes()); // friends
    fami.extend_from_slice(&0u32.to_le_bytes()); // flags
    fami.extend_from_slice(&(manifest.sims.len() as u32).to_le_bytes());
    for sim in &manifest.sims {
        fami.extend_from_slice(&sim.guid.to_le_bytes());
    }
    fami.extend_from_slice(&[0u8; 16]); // v9 secondary house + 6 magic words
    chunks.push(ChunkData {
        tag: *b"FAMI",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: manifest.family_name.clone(),
        data: fami,
    });

    // FAMs #1 (localized family name & bio)
    let fams = StringTableChunk::new(
        *b"FAMs",
        1,
        manifest.family_name.clone(),
        StringFormat::Localized,
        vec![
            StringEntry::english(&manifest.family_name),
            StringEntry::english(&manifest.family_bio),
        ],
    );
    chunks.push(ChunkData {
        tag: *b"FAMs",
        id: 1,
        flags: IFF_CONVERTED_FLAG,
        label: fams.label.clone(),
        data: encode_string_table(&fams)?,
    });

    encode_iff_with_rsmp(&chunks)
}

pub(super) fn build_person_data(sim: &StarterSimSpec, lot_number: i16) -> [i16; 256] {
    let mut data = [0i16; 256];
    data[0] = sim.nice;
    data[1] = sim.active;
    data[3] = sim.playful;
    data[4] = sim.outgoing;
    data[5] = sim.neat;
    data[10] = sim.cooking;
    data[11] = sim.charisma;
    data[12] = sim.mechanical;
    data[32] = 0; // resident (not visitor)
    data[58] = 25; // adult age
    data[61] = 1; // family ID 1
    data[67] = lot_number; // home lot
    data
}

pub(super) fn write_idle_interaction(fw: &mut FieldWriter) {
    fw.i32(0); // join
    fw.i32(0); // uid
    fw.i16(0); // caller
    fw.i16(0); // target
    fw.i16(0); // icon
    fw.i32(-1); // table_index
    for _ in 0..4 {
        fw.i16(0); // args
    }
    fw.i32(0); // priority
    fw.u16(0); // action
    fw.f32(0.0); // attenuation
    fw.u32(0); // flags
}

/// MSB-first signed field-stream writer, exact inverse of `sims_formats::field::Fields`.
pub(super) struct FieldWriter {
    origin: usize,
    bytes: Vec<u8>,
    current: u8,
    bits_used: u8,
}

impl FieldWriter {
    pub(super) fn new(origin: usize) -> Self {
        Self {
            origin,
            bytes: Vec::new(),
            current: 0,
            bits_used: 0,
        }
    }

    fn push_bits(&mut self, value: u32, count: usize) {
        for shift in (0..count).rev() {
            let bit = ((value >> shift) & 1) as u8;
            self.current = (self.current << 1) | bit;
            self.bits_used += 1;
            if self.bits_used == 8 {
                self.bytes.push(self.current);
                self.current = 0;
                self.bits_used = 0;
            }
        }
    }

    fn flush_partial_byte(&mut self) {
        if self.bits_used > 0 {
            let rem = 8 - self.bits_used;
            self.bytes.push(self.current << rem);
            self.current = 0;
            self.bits_used = 0;
        }
    }

    fn signed(&mut self, value: i32, widths: [usize; 4]) {
        if value == 0 {
            self.push_bits(0, 1);
            return;
        }
        let selector = widths
            .iter()
            .position(|&w| w == 32 || (-(1 << (w - 1))..1 << (w - 1)).contains(&value))
            .unwrap_or(3);
        let width = widths[selector];
        let mask = if width == 32 {
            u32::MAX
        } else {
            (1u32 << width) - 1
        };
        self.push_bits(1, 1);
        self.push_bits(selector as u32, 2);
        self.push_bits((value as u32) & mask, width);
    }

    pub(super) fn i16(&mut self, v: i16) {
        self.signed(i32::from(v), [5, 8, 13, 16]);
    }

    pub(super) fn u16(&mut self, v: u16) {
        self.i16(v as i16);
    }

    pub(super) fn i32(&mut self, v: i32) {
        self.signed(v, [6, 11, 21, 32]);
    }

    fn u32(&mut self, v: u32) {
        self.i32(v as i32);
    }

    pub(super) fn f32(&mut self, v: f32) {
        self.u32(v.to_bits());
    }

    pub(super) fn string(&mut self, s: &str) -> Result<()> {
        if s.as_bytes().contains(&0) {
            return Err(Error::new("field string contains embedded NUL"));
        }
        self.flush_partial_byte();
        self.bytes.extend_from_slice(s.as_bytes());
        self.bytes.push(0);
        if (self.origin + self.bytes.len()) & 1 != 0 {
            self.bytes.push(0);
        }
        Ok(())
    }

    pub(super) fn finish(mut self) -> Vec<u8> {
        self.flush_partial_byte();
        self.bytes
    }
}
