//! Test Object Type (opcode 32, 0x44ad8c): whether an object is of a
//! GUID's type.
//!
//! Ported from the old prototype (legacy-final:crates/sims-vm/src/lib.rs:1167-1174,
//! legacy-final:crates/sims-vm/src/multitile.rs:106-140).
//!
//! Operands: the GUID (bytes 0..4), the object's index (word 4) and scope
//! (byte 6). Byte 7 is ignored.
//!
//! An object is of a type when its own GUID matches, or when it is a tile
//! of a multi-tile group whose catalog master has that GUID. The master is
//! the first definition in the tile's file, in resource order, with the
//! same group ID (word 10) and sub-index -1 (word 11).
//!
//! Checked against the 1.91 disassembly: a missing object is native
//! error 0x17 (0x44adc8); the definition's GUID (0x4572af,
//! OBJD word 14) is compared first, then its master's (0x45728d, kept at
//! +0x8c). The master (0x43ae0a) is the definition itself for group 0
//! (so the test is false), and otherwise the first of the loaded types
//! (`[definition + 0x80]`, read through 0x43ac3a) of the same file
//! (0x5c18e3) with that group and sub-index -1 (0x43adf7). That the
//! loaded types list one file's definitions in its resource order is
//! taken from the loader, not checked here.

use crate::fault::Trap;
use crate::interpreter::{Machine, word};

impl Machine<'_, '_> {
    pub(crate) fn test_object_type(&mut self, operands: &[u8; 8]) -> Result<bool, Trap> {
        let guid = u32::from_le_bytes([operands[0], operands[1], operands[2], operands[3]]);
        let id = self.read(operands[6], word(operands, 4))?;
        let object = u16::try_from(id)
            .ok()
            .and_then(|id| self.world.objects.get(&id))
            .ok_or_else(|| Trap::native(0x17, "Test Object Type object is missing"))?;
        if object.guid == guid {
            return Ok(true);
        }
        let group = self.definition_words(object.guid)?[10];
        if group == 0 {
            return Ok(false);
        }
        let definition = self.definition(object.guid)?;
        let library = self
            .program
            .libraries
            .get(&definition.resource)
            .ok_or_else(|| Trap::invalid("the object's file is not linked".into()))?;
        let master = library
            .definition_order
            .iter()
            .filter_map(|id| library.definitions.get(id))
            .find(|words| words[10] == group && words[11] == -1)
            .ok_or_else(|| {
                // 1.91 (0x44ad8c) asks the definition for its master
                // (0x45728d -> 0x43ae0a), which walks the loaded types for
                // one of the same file (0x5c18e3), the same group and
                // sub-index -1 (0x43adf7). With none it gives null, and
                // 0x44adf2 reads the master's GUID through it (0x4572af,
                // [null + 0x60]): the original faults, so the port fails
                // loudly too.
                Trap::unsupported(format!(
                    "multi-tile group {group} of GUID 0x{:08X} has no catalog master",
                    object.guid
                ))
            })?;
        Ok(guid == (master[14] as u16 as u32 | (master[15] as u16 as u32) << 16))
    }
}
