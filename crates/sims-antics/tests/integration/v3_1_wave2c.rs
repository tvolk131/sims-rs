//! v3.1 Wave 2C: `pub fn` (zero bytes, refused on `impl Object for` hooks), the `dead_code`
//! lint, the pack check of by-name runs into private trees, the install reachability index
//! (orphaned nodes never run), field names from the attribute label table, interaction
//! entries whose action is a library tree, and overlay lowering without init/main stubs.

use crate::v2_helpers::{compile_bytes, compile_iff, expect_err, lift_source, none, of};
use sims_antics::v2::lint::DEAD_CODE;
use sims_antics::v2::visibility::{InstallFiles, external_trees};
use sims_formats::behavior::{Behavior, InteractionTable};
use sims_formats::iff::{ChunkData, Iff};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// An object named `name` (GUID `guid`) with `members` in its inherent `impl` block and
/// `attrs` on that block.
fn object(name: &str, guid: u32, attrs: &str, members: &str) -> String {
    format!(
        "#[derive(Default)]\nstruct {name} {{\n    n: i16,\n}}\n\nimpl Object for {name} {{\n    const NAME: &str = \"{name}\";\n    const GUID: u32 = {guid:#x};\n}}\n\n{attrs}impl {name} {{\n{members}}}\n"
    )
}

/// The object whose private trees "Helper" (4200) and "Other" (4201) another object may run.
fn owner(helper_vis: &str) -> String {
    object(
        "Owner",
        0x7E36_0C01,
        "",
        &format!(
            "    #[bhav(id = 4200, label = \"Helper\")]\n    {helper_vis}fn helper(&mut self) {{\n        self.n = 1;\n    }}\n\n    #[bhav(id = 4201, label = \"Other\")]\n    pub fn other(&mut self) {{\n        self.n = 2;\n    }}\n"
        ),
    )
}

/// The object whose tree 4200 runs "Helper" by name (its `STR#` 303 entry 1).
fn caller() -> String {
    object(
        "Caller",
        0x7E36_0C02,
        "",
        "    #[strings(id = 303, label = \"Call Named Tree prim string set\")]\n    const STR_303: &[&str] = &[\n        \"Helper\",\n        \"Other\",\n    ];\n\n    #[bhav(id = 4200)]\n    pub fn run_helper(&mut self) {\n        if RunTreeByName::new(303, 1).mode(NamedTreeMode::PushFrame).run() {\n            self.n = 1;\n        }\n    }\n",
    )
}

/// A fresh directory under the test target directory (never removed).
fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("wave2c-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir scratch");
    std::fs::canonicalize(&dir).expect("canonical scratch")
}

// ---- pub fn --------------------------------------------------------------------------------

#[test]
fn pub_on_an_inherent_method_changes_no_byte() {
    let private = owner("");
    let public = owner("pub ");
    assert_eq!(compile_bytes(&private), compile_bytes(&public));
}

#[test]
fn pub_is_refused_on_the_hooks_of_impl_object_for() {
    let src = "#[derive(Default)]\nstruct Hooked {\n    n: i16,\n}\n\nimpl Object for Hooked {\n    const NAME: &str = \"Hooked\";\n    const GUID: u32 = 0x7E36_0C03;\n\n    pub fn init(&mut self) {\n        self.n = 1;\n    }\n}\n";
    expect_err(src, "are not 'pub'");
}

// ---- dead_code -----------------------------------------------------------------------------

#[test]
fn dead_code_warns_on_a_private_tree_nothing_runs() {
    let dead = owner("");
    let found = of(&dead, DEAD_CODE);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].message.contains("helper"), "{found:#?}");
    // `pub`, called, or `_`-named: no warning.
    none(&owner("pub "), DEAD_CODE);
    let called = object(
        "Called",
        0x7E36_0C04,
        "",
        "    #[bhav(id = 4300)]\n    pub fn exported(&mut self) {\n        self.n = 3;\n    }\n\n    #[bhav(id = 4200)]\n    fn helper(&mut self) {\n        self.n = 1;\n    }\n\n    #[interaction(\"Use\")]\n    #[bhav(id = 4201)]\n    fn use_it(&mut self) {\n        self.helper();\n    }\n",
    );
    none(&called, DEAD_CODE);
    let underscored = object(
        "Underscored",
        0x7E36_0C05,
        "",
        "    #[bhav(id = 4300)]\n    pub fn exported(&mut self) {\n        self.n = 3;\n    }\n\n    #[bhav(id = 4200)]\n    fn _helper(&mut self) {\n        self.n = 1;\n    }\n",
    );
    none(&underscored, DEAD_CODE);
    // An object with no `pub fn` predates visibility: any tree may be an entry point.
    let legacy = owner("").replace("pub fn other", "fn other");
    none(&legacy, DEAD_CODE);
}

#[test]
fn dead_code_never_warns_on_table_entries() {
    let src = object(
        "Tabled",
        0x7E36_0C06,
        "",
        "    #[bhav(id = 4300)]\n    pub fn exported(&mut self) {\n        self.n = 3;\n    }\n\n    #[interaction(\"Use\", guard = Self::can_use)]\n    #[bhav(id = 4200)]\n    fn use_it(&mut self) {\n        self.n = 1;\n    }\n\n    #[bhav(id = 4201)]\n    fn can_use(&self) -> bool {\n        self.n == 0\n    }\n\n    #[callback(9)]\n    #[bhav(id = 4202)]\n    fn on_nine(&mut self) {\n        self.n = 9;\n    }\n",
    );
    none(&src, DEAD_CODE);
}

// ---- pack visibility -----------------------------------------------------------------------

/// Builds a pack of the caller and `owner_src`.
fn build_pack(name: &str, owner_src: &str) -> Result<(), String> {
    let dir = scratch(name);
    std::fs::create_dir_all(dir.join("objects")).expect("mkdir objects");
    std::fs::write(
        dir.join("pack.toml"),
        "[pack]\nid = \"wave2c\"\nname = \"Wave 2C\"\nversion = \"0.1.0\"\narchive = \"wave2c.far\"\nobjects = [\"caller\", \"owner\"]\n",
    )
    .expect("write pack.toml");
    std::fs::write(dir.join("objects/caller.antics"), caller()).expect("write caller");
    std::fs::write(dir.join("objects/owner.antics"), owner_src).expect("write owner");
    sims_antics::compile_pack_dir(&dir)
        .map(drop)
        .map_err(|e| e.to_string())
}

#[test]
fn a_pack_refuses_a_by_name_run_into_another_objects_private_tree() {
    let err = build_pack("private", &owner("")).expect_err("a run into a private tree");
    assert!(err.contains("declare that tree 'pub fn'"), "{err}");
    assert!(err.contains("\"Helper\""), "{err}");
    build_pack("public", &owner("pub ")).expect("a run into a 'pub fn' builds");
}

// ---- install reachability ------------------------------------------------------------------

/// `iff` with tree `id` given one more node: a copy of its first Run Tree By Name node that
/// reads table entry `entry`, which no node branches to.
fn with_orphan(iff: &Iff, id: u16, entry: u8) -> Iff {
    let mut chunks = Vec::new();
    for c in &iff.chunks {
        if &c.tag == b"rsmp" {
            continue;
        }
        let mut data = iff.data(c).to_vec();
        if &c.tag == b"BHAV" && c.id == id {
            let tree = Behavior::parse(&data).expect("BHAV");
            let at = tree
                .instructions
                .iter()
                .position(|i| i.opcode == 0x1C)
                .expect("a Run Tree By Name node");
            let mut node = data[12 + 12 * at..12 + 12 * (at + 1)].to_vec();
            node[2] = 0xFE;
            node[3] = 0xFE;
            node[4 + 4] = entry;
            data.extend(node);
            let count = u16::try_from(tree.instructions.len() + 1).expect("count");
            data[2..4].copy_from_slice(&count.to_le_bytes());
        }
        chunks.push(ChunkData {
            tag: c.tag,
            id: c.id,
            flags: c.flags,
            label: c.label.clone(),
            data,
        });
    }
    Iff::parse(sims_formats::iff::write(&chunks).expect("write")).expect("parse")
}

#[test]
fn the_install_index_counts_only_nodes_a_tree_reaches() {
    let owner_iff = compile_iff(&owner(""));
    // The caller runs "Helper" from its entry; an orphaned node names "Other".
    let caller_iff = with_orphan(&compile_iff(&caller()), 4200, 2);
    let tree = Behavior::parse(caller_iff.data(caller_iff.get(b"BHAV", 4200).expect("tree")))
        .expect("BHAV");
    assert_eq!(
        tree.instructions
            .iter()
            .filter(|i| i.opcode == 0x1C)
            .count(),
        2
    );
    let files = InstallFiles {
        global: None,
        semi_globals: BTreeMap::new(),
        owners: BTreeMap::from([(0, (&owner_iff, None)), (1, (&caller_iff, None))]),
    };
    let external = external_trees(&files);
    assert_eq!(external[&0], BTreeSet::from([4200]));
    // The caller's own trees: nothing else runs them.
    assert_eq!(external[&1], BTreeSet::new());
}

// ---- field names ---------------------------------------------------------------------------

#[test]
fn fields_take_their_names_from_the_attribute_label_table() {
    let src = "#[derive(Default)]\nstruct Labelled {\n    a: i16,\n    b: i16,\n    c: i16,\n    d: i16,\n    e: i16,\n    f: i16,\n}\n\nimpl Object for Labelled {\n    const NAME: &str = \"Labelled\";\n    const GUID: u32 = 0x7E36_0C07;\n}\n\nimpl Labelled {\n    #[strings(id = 256, label = \"Attribute labels\")]\n    const STR_256: &[&str] = &[\n        \"State [ Stealing | Leaving | Caught ]\",\n        \"Caught? [N | Y]\",\n        \"Photo Taken\",\n        \"Loot Count in Money\",\n        \"\",\n        \"unused\",\n    ];\n\n    #[interaction(\"Use\")]\n    #[bhav(id = 4200)]\n    fn use_it(&mut self) {\n        self.a = 1;\n        self.b = 2;\n        self.c = 3;\n        self.d = 4;\n        self.e = 5;\n        self.f = 6;\n    }\n}\n";
    let lifted = lift_source(src, false);
    for field in [
        "self.state = 1;",
        "self.caught = 2;",
        "self.photo_taken = 3;",
        "self.loot_count_in_money = 4;",
        "self.attr_4 = 5;",
        "self.attr_5 = 6;",
    ] {
        assert!(lifted.contains(field), "missing {field:?} in:\n{lifted}");
    }
}

// ---- library actions -----------------------------------------------------------------------

#[test]
fn an_impl_block_entry_runs_a_library_tree() {
    let src = object(
        "Library",
        0x7E36_0C08,
        "#[interaction(\"Greet\", action = globals::greet, guard = Self::can_greet)]\n#[interaction(\"Wave\", action = 300)]\n",
        "    #[bhav(id = 4200)]\n    fn can_greet(&self) -> bool {\n        self.n == 0\n    }\n",
    );
    let src = format!("extern mod globals {{\n    #[id(290)] fn greet();\n}}\n\n{src}");
    let iff = compile_iff(&src);
    let table =
        InteractionTable::parse(iff.data(iff.get(b"TTAB", 128).expect("TTAB"))).expect("table");
    let entries: Vec<(u16, u16)> = table
        .interactions
        .iter()
        .map(|i| (i.action, i.test))
        .collect();
    assert_eq!(entries, [(290, 4200), (300, 0)]);
    // A private action is the tree's own entry, not the block's.
    let private = object(
        "Private",
        0x7E36_0C09,
        "#[interaction(\"Use\", action = 4200)]\n",
        "    #[bhav(id = 4200)]\n    pub fn use_it(&mut self) {\n        self.n = 1;\n    }\n",
    );
    expect_err(&private, "is not a library tree");
    // On a tree, the tree is the action.
    let on_tree = object(
        "OnTree",
        0x7E36_0C0A,
        "",
        "    #[interaction(\"Use\", action = 300)]\n    #[bhav(id = 4200)]\n    fn use_it(&mut self) {\n        self.n = 1;\n    }\n",
    );
    expect_err(&on_tree, "goes on the 'impl Name' block");
}

// ---- overlay -------------------------------------------------------------------------------

#[test]
fn an_overlay_build_writes_no_init_or_main_stub() {
    let src = owner("pub ");
    let labels = |iff: &Iff| -> Vec<String> {
        iff.all(b"BHAV")
            .map(|c| c.label.trim().to_owned())
            .collect()
    };
    let plain = compile_iff(&src);
    assert!(
        labels(&plain).iter().any(|l| l == "Init"),
        "{:?}",
        labels(&plain)
    );
    let dir = scratch("overlay");
    let path = dir.join("owner.antics");
    std::fs::write(&path, &src).expect("write source");
    let overlaid = sims_antics::overlay::build_overlay(&path, None, &plain).expect("overlay");
    let overlaid = Iff::parse(overlaid.iff_bytes).expect("parse");
    let names = labels(&overlaid);
    assert!(
        !names.iter().any(|l| l == "Init" || l == "Main"),
        "{names:?}"
    );
    assert!(names.iter().any(|l| l == "Helper"), "{names:?}");
}

// ---- review regressions --------------------------------------------------------------------

#[test]
fn dead_code_reads_a_raw_call_by_hex_id_and_ignores_comments() {
    let with = |body: &str| {
        object(
            "Raw",
            0x7E36_0C0B,
            "",
            &format!(
                "    #[bhav(id = 4300)]\n    pub fn exported(&mut self) {{\n{body}    }}\n\n    #[bhav(id = 4200, label = \"Helper\")]\n    fn helper(&mut self) -> bool {{\n        self.n = 1;\n        true\n    }}\n"
            ),
        )
    };
    // `0x1068` is 4200.
    none(
        &with(
            "        raw {\n            if call 0x1068(temps) {\n                return;\n            }\n        }\n",
        ),
        DEAD_CODE,
    );
    // A comment naming the label runs nothing.
    let commented = with("        // RunTreeByName \"Helper\"\n        self.n = 3;\n");
    let found = of(&commented, DEAD_CODE);
    assert_eq!(found.len(), 1, "{found:#?}");
}

#[test]
fn a_library_action_needs_the_semi_global_link() {
    let src = object(
        "Linked",
        0x7E36_0C0C,
        "#[interaction(\"Use\", action = probe::act)]\n",
        "    #[bhav(id = 4200)]\n    pub fn other(&mut self) {\n        self.n = 1;\n    }\n",
    );
    let src =
        format!("extern \"ProbeGlobals\" mod probe {{\n    #[id(8201)] fn act();\n}}\n\n{src}");
    expect_err(&src, "links no library");
}

/// `iff` rewritten with a copy of chunk `copy_of` as `tag` `id` appended (its flags'
/// high byte set to `variant`), without its resource map.
fn doubled_base(iff: &Iff, tag: &[u8; 4], copy_of: u16, id: u16, variant: u8) -> Iff {
    let mut chunks: Vec<ChunkData> = iff
        .chunks
        .iter()
        .filter(|c| &c.tag != b"rsmp")
        .map(|c| ChunkData {
            tag: c.tag,
            id: c.id,
            flags: c.flags,
            label: c.label.clone(),
            data: iff.data(c).to_vec(),
        })
        .collect();
    let c = iff.get(tag, copy_of).expect("chunk to copy");
    chunks.push(ChunkData {
        tag: *tag,
        id,
        flags: c.flags & 0xFF | u16::from(variant) << 8,
        label: c.label.clone(),
        data: iff.data(c).to_vec(),
    });
    Iff::parse(sims_formats::iff::write(&chunks).expect("write")).expect("parse")
}

/// `bytes` (a file with a resource map) with a physical copy of chunk `tag` `copy_of`,
/// renumbered `id` and retagged `as_tag`, appended after everything the map lists.
fn with_unmapped(bytes: &[u8], tag: &[u8; 4], copy_of: u16, as_tag: &[u8; 4], id: u16) -> Iff {
    let iff = Iff::parse(bytes.to_vec()).expect("parse");
    let c = iff.get(tag, copy_of).expect("chunk to copy");
    let mut chunk = bytes[c.offset..c.payload.end].to_vec();
    chunk[..4].copy_from_slice(as_tag);
    chunk[8..10].copy_from_slice(&id.to_be_bytes());
    let mut out = bytes.to_vec();
    out.extend(chunk);
    Iff::parse(out).expect("parse")
}

#[test]
fn an_overlay_refuses_a_base_with_deleted_or_doubled_chunks() {
    let src = owner("pub ");
    let plain = compile_iff(&src);
    let dir = scratch("refuse");
    let path = dir.join("owner.antics");
    std::fs::write(&path, &src).expect("write source");
    sims_antics::overlay::build_overlay(&path, None, &plain).expect("a clean base");
    // A chunk past the resource map: the VM reads it, an overlay would drop it.
    let deleted = with_unmapped(&compile_bytes(&src), b"BHAV", 4200, b"BHAV", 4300);
    assert!(
        deleted.get(b"BHAV", 4300).is_none(),
        "the map does not list it"
    );
    let err = sims_antics::overlay::build_overlay(&path, None, &deleted)
        .map(drop)
        .expect_err("a deleted chunk")
        .to_string();
    assert!(err.contains("BHAV 4300"), "{err}");
    // Two chunks of one ID: the VM keeps the last.
    let doubled = doubled_base(&plain, b"BHAV", 4200, 4200, 0);
    let err = sims_antics::overlay::check_base(&doubled)
        .expect_err("a doubled chunk")
        .to_string();
    assert!(err.contains("BHAV 4200"), "{err}");
    assert!(sims_antics::overlay::build_overlay(&path, None, &doubled).is_err());
    // Code is matched by ID, so a second variant of one tree is refused too.
    let variant = doubled_base(&plain, b"BHAV", 4200, 4200, 4);
    assert!(sims_antics::overlay::check_base(&variant).is_err());
    // Free space is never looked up, and a base-owned resource the map keys apart (another
    // high flag byte) is written as both resources.
    let free = with_unmapped(&compile_bytes(&src), b"BHAV", 4200, b"XXXX", 0);
    sims_antics::overlay::check_base(&free).expect("free space");
    let keyed = doubled_base(&plain, b"OBJD", 128, 128, 4);
    sims_antics::overlay::check_base(&keyed).expect("a keyed variant");
    let overlaid = sims_antics::overlay::build_overlay(&path, None, &keyed).expect("overlay");
    let overlaid = Iff::parse(overlaid.iff_bytes).expect("parse");
    assert_eq!(
        overlaid
            .chunks
            .iter()
            .filter(|c| &c.tag == b"OBJD" && c.id == 128)
            .count(),
        2
    );
}

#[test]
fn the_install_index_reads_every_node_of_an_indexed_tree() {
    let owner_iff = compile_iff(&owner(""));
    // An indexed tree is entered at any node, so its orphan naming "Other" counts.
    let mut caller_iff = with_orphan(&compile_iff(&caller()), 4200, 2);
    let mut chunks = Vec::new();
    for c in &caller_iff.chunks {
        if &c.tag == b"rsmp" {
            continue;
        }
        let mut data = caller_iff.data(c).to_vec();
        if &c.tag == b"BHAV" && c.id == 4200 {
            data[4] = 4;
        }
        chunks.push(ChunkData {
            tag: c.tag,
            id: c.id,
            flags: c.flags,
            label: c.label.clone(),
            data,
        });
    }
    caller_iff = Iff::parse(sims_formats::iff::write(&chunks).expect("write")).expect("parse");
    let tree = Behavior::parse(caller_iff.data(caller_iff.get(b"BHAV", 4200).expect("tree")))
        .expect("BHAV");
    assert_eq!(tree.kind, 4);
    let files = InstallFiles {
        global: None,
        semi_globals: BTreeMap::new(),
        owners: BTreeMap::from([(0, (&owner_iff, None)), (1, (&caller_iff, None))]),
    };
    assert_eq!(external_trees(&files)[&0], BTreeSet::from([4200, 4201]));
}
