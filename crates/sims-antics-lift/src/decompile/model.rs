//! The per-object model: tree, variant, constant, string and sound models and how they are built.

use super::*;

/// The most passes [`Model::lint_spellings`] makes over a file.
pub(super) const LINT_SPELLING_PASSES: usize = 3;

/// The most builds one pass of [`Model::lint_spellings`] may take.
pub(super) const LINT_SPELLING_BUILDS: usize = 24;

// ---------------------------------------------------------------------------------------
// Model: what the file holds
// ---------------------------------------------------------------------------------------

/// Which lifecycle block a tree is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lifecycle {
    Init,
    Main,
    Load,
    Reset,
    Cleanup,
}

impl Lifecycle {
    pub(super) fn keyword(self) -> &'static str {
        match self {
            Self::Init => "init",
            Self::Main => "run",
            Self::Load => "load",
            Self::Reset => "reset",
            Self::Cleanup => "cleanup",
        }
    }

    /// The label the build gives the hook's tree when its `#[bhav]` names none.
    pub(super) fn default_label(self) -> &'static str {
        match self {
            Self::Init => "Init",
            Self::Main => "Main",
            Self::Load => "Load",
            Self::Reset => "Reset",
            Self::Cleanup => "Cleanup",
        }
    }
}

#[derive(Clone)]
pub(super) struct TreeModel {
    pub(super) id: u16,
    pub(super) label: String,
    pub(super) ident: String,
    pub(super) original: BhavChunk,
    /// `without_unused_operands(&original, &ctx_original)`, precomputed once in `Model::build`.
    pub(super) original_without_unused: BhavChunk,
    /// Sorted unique callee opcodes (`>= 256`) appearing in `original.instructions`.
    pub(super) original_callees: Vec<u16>,
    /// Lifted `.air` lines (the whole tree, header included).
    pub(super) lifted: Vec<String>,
    /// Index of the header line in `lifted`, and of the closing `}`.
    pub(super) body_lines: (usize, usize),
    /// Body of the labeled-CFG lift, dedented.
    pub(super) labeled: Vec<String>,
    /// Whether `lifted` is the structured lift (otherwise it is the labeled one).
    pub(super) structured: bool,
    /// Parsed structured body (`None` for a labeled-CFG lift).
    pub(super) body: Option<Vec<Stmt>>,
    /// The structured lift with the other branch order (true branch first rather than the
    /// lower-numbered one), when it differs: [`Plan::other_order`] swaps it in.
    pub(super) other_order: Option<Box<OrderedLift>>,
    /// The structured lift and its other branch order with the other tail spelling (shared
    /// tails copied into each branch, or joined in `while true { }`), when that differs:
    /// [`Plan::copy_tails`] swaps it in. The shorter spelling is written first
    /// ([`swap_tails`]).
    pub(super) other_tails: Option<Box<(OrderedLift, Option<OrderedLift>)>>,
    /// Whether the idiomatic body runs as a Sim acting on this object (`(sim: Sim)`), by
    /// what its operands prefer ([`prefers_sim_context`]).
    pub(super) sim_ctx: bool,
    /// The context every tree that calls this one runs in, when only private trees call it
    /// and they agree ([`contexts_from_callers`], behavioral mode only): the tree runs with
    /// its caller's `me`, so this is the context it is written in when it is not
    /// `context = inherit` ([`TreeModel::own_sim`]).
    pub(super) caller_sim: Option<bool>,
    pub(super) lifecycle: Option<Lifecycle>,
    /// Why the tree cannot be written at all (unsupported header).
    pub(super) omitted: Option<String>,
    /// The tree is written with the frame the VM builds for it rather than its header bytes
    /// ([`Self::frame_args`], [`Self::frame_locals`]): a behavioral lift of a format-`0x8001`
    /// tree whose header declares more than four arguments or locals.
    pub(super) frame_clamped: bool,
}

impl TreeModel {
    /// The context the tree is written in when it is not `context = inherit`: its callers'
    /// ([`Self::caller_sim`]) when they agree, else the one its operands prefer.
    pub(super) fn own_sim(&self) -> bool {
        self.caller_sim.unwrap_or(self.sim_ctx)
    }

    /// The argument count the tree's header is written with. For a [`Self::frame_clamped`]
    /// tree it is the frame the VM builds (`Behavior::frame_dimensions`): a format-`0x8001`
    /// frame holds at most four arguments whatever its header byte says.
    pub(super) fn frame_args(&self) -> u8 {
        if self.frame_clamped {
            self.original.args.min(4)
        } else {
            self.original.args
        }
    }

    /// The local count the tree's header is written with, as [`Self::frame_args`]: a
    /// format-`0x8001` frame holds the low byte of the count, at most four.
    pub(super) fn frame_locals(&self) -> u16 {
        if self.frame_clamped {
            u16::from((self.original.locals as u8).min(4))
        } else {
            self.original.locals
        }
    }
}

/// Swaps `t`'s structured lift for its other branch order, if it has one.
pub(super) fn swap_lift(t: &mut TreeModel) {
    if let Some(other) = t.other_order.as_mut() {
        std::mem::swap(&mut t.lifted, &mut other.lifted);
        std::mem::swap(&mut t.body_lines, &mut other.body_lines);
        std::mem::swap(&mut t.body, &mut other.body);
    }
}

/// Swaps `t`'s structured lifts for [`TreeModel::other_tails`], if it has them.
pub(super) fn swap_tails(t: &mut TreeModel) {
    let Some(other) = t.other_tails.as_mut() else {
        return;
    };
    let (first, second) = &mut **other;
    std::mem::swap(&mut t.lifted, &mut first.lifted);
    std::mem::swap(&mut t.body_lines, &mut first.body_lines);
    std::mem::swap(&mut t.body, &mut first.body);
    let current = t.other_order.take().map(|b| *b);
    t.other_order = std::mem::replace(second, current).map(Box::new);
}

/// `t`'s structured lifts with their shared tails copied, when they differ from its lifts:
/// first the branch order the mode writes first (behavioral mode the true branch, strict
/// mode the lower-numbered node), then the other one when it is another text. Both orders
/// are made whether or not `t` has two: joined lifts can coincide where copied ones do not.
fn copied_tails(
    t: &TreeModel,
    opts: LiftOptions,
    arities: &BTreeMap<u16, usize>,
    behavioral: bool,
) -> Option<Box<(OrderedLift, Option<OrderedLift>)>> {
    let copy = |node_order| {
        let spelling = StructuredSpelling {
            node_order,
            joins: false,
        };
        ordered_lift(lift_bhav_structured_typed(
            &t.original,
            opts,
            Some(arities),
            spelling,
        )?)
    };
    let first = copy(!behavioral)?;
    let second = copy(behavioral).filter(|o| o.lifted != first.lifted);
    let differs = first.lifted != t.lifted
        || second.as_ref().map(|o| &o.lifted) != t.other_order.as_ref().map(|o| &o.lifted);
    differs.then(|| Box::new((first, second)))
}

/// One structured lift of a tree: its lines, header and closing-brace indices, and
/// parsed body.
#[derive(Clone)]
pub(super) struct OrderedLift {
    lifted: Vec<String>,
    body_lines: (usize, usize),
    body: Option<Vec<Stmt>>,
}

/// `chunk`'s labeled-CFG lift `text` as a [`TypedLift`]. Every node is written with an
/// `@nN:` label, and such bodies are only ever written raw: only an empty tree (an indexed
/// one, which no structurer takes) has a body, the empty one.
fn labeled_lift(chunk: &BhavChunk, text: String) -> TypedLift {
    TypedLift {
        text,
        body: chunk.instructions.is_empty().then(Vec::new),
    }
}

/// `lift`'s tree as an [`OrderedLift`], or `None` when its text holds no tree.
fn ordered_lift(lift: TypedLift) -> Option<OrderedLift> {
    let lifted: Vec<String> = lift.text.lines().map(str::to_owned).collect();
    let head = lifted
        .iter()
        .position(|l| l.starts_with("tree ") && l.trim_end().ends_with('{'))?;
    let close = lifted
        .iter()
        .rposition(|l| l.trim_end() == "}")
        .filter(|&i| i > head)
        .unwrap_or(lifted.len());
    Some(OrderedLift {
        lifted,
        body_lines: (head, close),
        body: lift.body,
    })
}

/// One catalog variant (`variant "Name" { ... }`).
pub(super) struct VariantModel {
    pub(super) objd_id: u16,
    pub(super) name: String,
    pub(super) guid: u32,
    pub(super) price: u16,
    pub(super) description: Option<String>,
    pub(super) init: u16,
    pub(super) main: u16,
}

pub(super) struct BconModel {
    pub(super) id: u16,
    pub(super) label: String,
    pub(super) entries: Vec<(String, i16)>,
}

/// A `STR#` table some tree shows text from, written as a `strings` member.
pub(super) struct StringsModel {
    pub(super) id: u16,
    pub(super) label: String,
    /// The table is a classic Mac resource the build writes back byte for byte
    /// (`#[mac_resource]`, [`mac_string_table`]).
    pub(super) mac_resource: bool,
    /// Entry name -> text (the table's US English entries, in order).
    pub(super) entries: Vec<(String, String)>,
}

pub(super) struct SoundModel {
    pub(super) ident: String,
    pub(super) wav: String,
}

pub(super) struct Model {
    pub(super) name: String,
    pub(super) guid: u32,
    pub(super) price: u16,
    /// Further OBJDs that are neither catalog variants nor written (multi-tile parts).
    pub(super) extra_objds: usize,
    /// Catalog variants: further OBJDs that differ from the first only in the words a v2
    /// `variant` sets.
    pub(super) variants: Vec<VariantModel>,
    /// The first OBJD's init and main tree IDs.
    pub(super) primary_init: u16,
    pub(super) primary_main: u16,
    pub(super) bcons: Vec<BconModel>,
    /// String tables the trees read, by ID.
    pub(super) strings: Vec<StringsModel>,
    /// The tables trees show text from that are not written, and why.
    pub(super) strings_skipped: Vec<(u16, String)>,
    /// Library constant operand address -> entry name in `extern bcon library_consts`.
    pub(super) extern_bcons: BTreeMap<u16, String>,
    /// Attribute slots referenced as `my.attr` / `stack.attr`.
    pub(super) states: BTreeSet<i16>,
    /// The OBJD's attribute count, pinned with `attributes:` so states never grow it.
    pub(super) attributes: Option<u16>,
    /// The OBJD's object type (word 9) when it is not the compiler's default (4), kept with
    /// `object_type:`: Get Distance To and person writes read it.
    pub(super) object_type: Option<u16>,
    /// Whether every OBJD of the input file is a person's (object type 2), the overlay's
    /// definitions too: only then is `me` in an object's own tree always a person (v3.3 Wave
    /// 7C-2, `engine_names.rs`).
    pub(super) person_objds_only: bool,
    /// Highest attribute slot spelled `self.attr_N` (others stay `raw`).
    pub(super) state_limit: i16,
    /// GUIDs used more than once -> `const` name.
    pub(super) guid_consts: BTreeMap<u32, String>,
    /// Library trees referenced by a structured call, by ID and source identifier.
    pub(super) extern_calls: BTreeMap<u16, String>,
    /// Library trees called through `use std::globals::*;`.
    pub(super) std_globals: BTreeSet<u16>,
    /// A local library declaration clashes with `std::globals` (see
    /// [`Model::globals_module`]).
    pub(super) local_globals_clash: bool,
    /// Callable trees with a known arity and a structured inline call.
    pub(super) literal_calls: BTreeMap<u16, usize>,
    /// Private tree IDs referenced as a TTAB guard (`it.test`) or OBJf condition (`cb.condition`).
    pub(super) guard_tree_ids: BTreeSet<u16>,
    pub(super) trees: Vec<TreeModel>,
    pub(super) interactions: Vec<String>,
    /// FWAV chunks written as `sound` declarations, by chunk ID.
    pub(super) sounds: BTreeMap<u16, SoundModel>,
    /// FWAV chunks v2 cannot declare, and why.
    pub(super) sounds_skipped: BTreeMap<u16, &'static str>,
    /// Original-side checker context.
    pub(super) ctx_original: LiveContext,
    /// The sound event each original FWAV names, as the VM reads it (last chunk wins).
    pub(super) original_sounds: BTreeMap<u16, String>,
    /// Behaviour-relevant non-code chunks of the original, as the VM reads them.
    pub(super) original_resources: BTreeMap<([u8; 4], u16), Vec<Vec<u8>>>,
    /// The original's object definitions, as the VM reads them.
    pub(super) original_definitions: Option<Vec<(u16, u16, Vec<u8>)>>,
    /// The original's string tables, as the VM reads their text.
    pub(super) original_strings: BTreeMap<([u8; 4], u16), StringTexts>,
    /// How the original finds a tree by name.
    pub(super) original_lookup: NameLookup,
    /// Where the original's object definitions register each tree as a callback.
    pub(super) original_callbacks: Option<Callbacks>,
    pub(super) library_arities: BTreeMap<u16, usize>,
    pub(super) library_contexts: BTreeMap<u16, ContextSig>,
    /// Trees are checked under the behavioral relation ([`DecompileV2Options::behavioral`]).
    pub(super) behavioral: bool,
    /// Per-tree conservative `live_out_temps` masks from the original IFF (behavioral only).
    pub(super) live_out_temps: BTreeMap<u16, u8>,
    /// Per-private-tree conservative `(may_read, may_write)` temp effects from the original
    /// IFF (behavioral only).
    pub(super) callee_temp_effects: BTreeMap<u16, (u8, u8)>,
    /// The original's private trees that never return `false` ([`never_false_trees`];
    /// behavioral only).
    pub(super) never_false_callees: BTreeSet<u16>,
    /// Private TTAB action trees nothing else runs (behavioral only).
    pub(super) void_actions: BTreeSet<u16>,
    /// Conservative `(may_read, may_write)` temp effects for trusted global and semi-global
    /// library trees (behavioral only).
    pub(super) library_temp_effects: BTreeMap<u16, (u8, u8)>,
    /// [`DecompileV2Options::library_argless`], each also 0 in `library_arities`.
    pub(super) library_argless: BTreeSet<u16>,
    /// Audit of external global/semi-global libraries for calls back into private trees
    /// (behavioral only).
    pub(super) library_private_callers: LibraryPrivateCallers,
    /// Private BHAV IDs registered as `Callback::Main` (slot 1) in the original IFF, or
    /// `None` if an `OBJf` failed to parse (behavioral only).
    pub(super) main_trees: Option<BTreeSet<u16>>,
    /// The original, when builds are checked overlaid on it
    /// ([`DecompileV2Options::overlay`]).
    pub(super) overlay_base: Option<Iff>,
    /// Why an overlay lift ([`DecompileV2Options::overlay`]) checks plain builds instead:
    /// the original cannot be an overlay base ([`sims_antics::overlay::check_base`]).
    pub(super) overlay_refused: Option<String>,
    /// The US English attribute labels (`STR#` 256), by slot ([`fields::attribute_labels`]).
    pub(super) attribute_labels: BTreeMap<i16, String>,
    /// The private trees the lift writes `pub fn` ([`public::public_trees`]).
    pub(super) public_trees: BTreeSet<u16>,
    /// Cached incremental compilation base for fast per-tree trial compiles.
    pub(super) inc_cache: std::cell::RefCell<Option<CachedCompileState>>,
    /// The trees whose raw-op Animates are written typed ([`raw_animates`]).
    pub(super) raw_animates: raw_animates::RawAnimates,
}

impl Model {
    #[cfg(test)]
    pub(super) fn build(iff: &Iff, options: &DecompileV2Options) -> Result<Self> {
        Self::build_with(iff, options, &BTreeSet::new())
    }

    /// The model of `iff`, with the trees in `object_trees` written in the object's context
    /// from the start (behavioral mode only): the trees an earlier lift of the file wrote
    /// there after their Sim context failed (the ladder's `object_fallbacks`), so that the
    /// trees they call follow them ([`contexts_from_callers`]) and a callee of both
    /// contexts starts `context = inherit` ([`Plan::initial_blocking`]).
    pub(super) fn build_with(
        iff: &Iff,
        options: &DecompileV2Options,
        object_trees: &BTreeSet<u16>,
    ) -> Result<Self> {
        let behavioral = options.validate && options.behavioral;
        let objds: Vec<&Chunk> = iff.chunks.iter().filter(|c| &c.tag == b"OBJD").collect();
        let objd_chunk = objds
            .first()
            .ok_or_else(|| Error::new("the file has no OBJD chunk (not an object file)"))?;
        let objd_data = iff.data(objd_chunk);
        let objd = ObjectDefinition::parse(objd_data)?;
        let objd_word = |w: usize| -> Option<u16> {
            let at = 4 + w * 2;
            objd_data
                .get(at..at + 2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
        };
        let attributes = objd_word(OBJD_ATTRIBUTES_WORD);
        // Highest attribute a `state` may name without growing the object. The VM always
        // allocates at least 8 attribute slots (`sims-vm/src/factory.rs`), and lowering keeps
        // the explicit `attributes: N;` word verbatim when `state_count <= N.max(8)`.
        let state_limit = attributes.map_or(MAX_STATE_SLOT, |a| {
            let effective = a.max(8);
            i16::try_from(effective).map_or(MAX_STATE_SLOT, |a| (a - 1).min(MAX_STATE_SLOT))
        });
        let primary_name = primary_object_name(&objd_chunk.label);
        let primary_callbacks = definition_callbacks(iff, objd_chunk);
        let mut variants: Vec<VariantModel> = Vec::new();
        for c in objds[1..].iter().filter(|_| objd.master_id == 0) {
            let data = iff.data(c);
            let name = clean_label(&c.label);
            let Some(v) = variant_words(objd_data, data) else {
                continue;
            };
            // The compiler writes a variant's callback table as the primary's with its own
            // init and main ([`variant_callbacks_match`]): one whose table holds another entry
            // where the build fills a slot stays an OBJD v2 does not write, whose tables an
            // overlay build keeps from the original.
            let callbacks_match = primary_callbacks
                .as_deref()
                .zip(definition_callbacks(iff, c))
                .is_some_and(|(p, own)| variant_callbacks_match(p, &own, v[5], v[0]));
            if !callbacks_match {
                continue;
            }
            let guid = u32::from(v[1]) | (u32::from(v[2]) << 16);
            // What the v2 compiler requires of a variant: its own name and GUID, and a
            // name whose chunk labels (`{name} Functions`) fit.
            if name.is_empty()
                || name.len() > MAX_CHUNK_LABEL - " Functions".len()
                || name == primary_name
                || guid == objd.guid
                || variants.iter().any(|w| w.name == name || w.guid == guid)
            {
                continue;
            }
            let description = iff
                .get(b"CTSS", v[4])
                .and_then(|t| StringTable::parse_chunk(iff.data(t), t.flags).ok())
                .and_then(|t| t.entries.get(1).map(|e| clean_label(&e.text)));
            variants.push(VariantModel {
                objd_id: c.id,
                name,
                guid,
                price: v[3],
                description,
                init: v[5],
                main: v[0],
            });
        }
        let primary_init = objd_word(OBJD_INIT_WORD).unwrap_or(0);
        let primary_main = objd_word(OBJD_MAIN_WORD).unwrap_or(0);
        let mut lifecycle: BTreeMap<u16, Lifecycle> = BTreeMap::new();
        for (word, kind) in [
            (OBJD_INIT_WORD, Lifecycle::Init),
            (OBJD_MAIN_WORD, Lifecycle::Main),
        ] {
            if let Some(id) = objd_word(word).filter(|id| PRIVATE_TREES.contains(id)) {
                lifecycle.entry(id).or_insert(kind);
            }
        }
        // OBJf / OBJD callback slots 2..=4 register `load`, `reset`, and `cleanup`. Lift them
        // into `impl Object` when unguarded (`condition == 0`), private, and not claimed by
        // `init`/`run`, another lifecycle slot, or a catalog variant's init/main.
        let primary_slot = |slot: usize| -> Option<(u16, u16)> {
            if let Some(table) = iff.get(b"OBJf", objd_chunk.id) {
                let parsed =
                    sims_formats::execution::ObjectFunctions::parse(iff.data(table)).ok()?;
                parsed.entries.get(slot).map(|f| (f.condition, f.action))
            } else {
                let off = *DEFINITION_CALLBACKS.get(slot)?;
                let action = objd_data
                    .get(off..off + 2)
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))?;
                Some((0, action))
            }
        };
        for (slot, kind) in [
            (2usize, Lifecycle::Load),
            (3usize, Lifecycle::Reset),
            (4usize, Lifecycle::Cleanup),
        ] {
            if let Some((0, action)) = primary_slot(slot)
                && PRIVATE_TREES.contains(&action)
                && !variants
                    .iter()
                    .any(|v| v.init == action || v.main == action)
            {
                lifecycle.entry(action).or_insert(kind);
            }
        }

        let private_arities = bhav_arities_in_range(iff, PRIVATE_TREES);
        let mut lift_arities = options.library_arities.clone();
        lift_arities.extend(private_arities.iter().map(|(&k, &v)| (k, v)));

        // BCON tables.
        let mut bcons = Vec::new();
        // `library_consts` is the extern table's name.
        let mut used_names = BTreeSet::from([name_key("library_consts")]);
        // The VM keeps the last chunk of an ID.
        let mut bcon_chunks: BTreeMap<u16, &Chunk> = BTreeMap::new();
        for c in iff.chunks.iter().filter(|c| &c.tag == b"BCON") {
            if PRIVATE_BCONS.contains(&c.id) {
                bcon_chunks.insert(c.id, c);
            }
        }
        for c in bcon_chunks.into_values() {
            let Ok(mut values) = sims_formats::execution::constants(iff.data(c)) else {
                continue;
            };
            // An operand addresses entries 0..128 only.
            values.truncate(BCON_ADDRESSABLE);
            if values.is_empty() {
                continue;
            }
            let mut label = object_type_ident(&c.label);
            if label == "Object"
                || label.eq_ignore_ascii_case("world")
                || sims_antics::v2::parser::snake_case_ident(&label) == "world"
                || label.starts_with(|ch: char| ch.is_ascii_digit())
                || is_reserved_type_name(&label)
            {
                label = format!("Bcon{label}");
            }
            // Labels are identifiers (ASCII), and must fit a chunk label, leaving room for
            // a `{id}_{n}` suffix when one is needed.
            label.truncate(MAX_CHUNK_LABEL);
            let base: String = label.chars().take(MAX_CHUNK_LABEL - 12).collect();
            let mut n = 0;
            while !used_names.insert(name_key(&label)) {
                n += 1;
                label = if n == 1 {
                    format!("{base}{}", c.id)
                } else {
                    format!("{base}{}_{n}", c.id)
                };
            }
            bcons.push(BconModel {
                id: c.id,
                label,
                entries: bcon_entries(iff, c.id, values),
            });
        }

        // Trees.
        let kept = vm_kept_bhavs(iff);
        let mut trees = Vec::new();
        let mut used_idents = BTreeSet::new();
        for c in kept.chunks {
            if !PRIVATE_TREES.contains(&c.id) {
                continue;
            }
            let original = lift_bhav(c.id, &c.label, iff.data(c))?;
            let ident = unique_ident(&c.label, c.id, &mut used_idents);
            let mut original_callees: Vec<u16> = original
                .instructions
                .iter()
                .map(|ins| ins.opcode)
                .filter(|&op| op >= 256)
                .collect();
            original_callees.sort_unstable();
            original_callees.dedup();
            let original_without_unused = original.clone();
            let mut tree = TreeModel {
                id: c.id,
                label: tree_label(&c.label),
                ident,
                lifted: Vec::new(),
                body_lines: (0, 0),
                labeled: Vec::new(),
                structured: false,
                body: None,
                other_order: None,
                other_tails: None,
                sim_ctx: false,
                caller_sim: None,
                lifecycle: lifecycle.get(&c.id).copied(),
                omitted: None,
                frame_clamped: false,
                original,
                original_without_unused,
                original_callees,
            };
            if !(0x8000..=0x8002).contains(&tree.original.format) {
                tree.omitted = Some(format!(
                    "BHAV format {:#06x} has no v2 spelling",
                    tree.original.format
                ));
                trees.push(tree);
                continue;
            }
            // v2 refuses a 0x8000/0x8001 frame with more than four arguments or locals,
            // which is the VM's own limit for those formats; such a header can only come
            // from a damaged or hand-patched chunk. The VM builds a 0x8001 frame with at most
            // four of each whatever the bytes say (`Behavior::frame_dimensions`), so a
            // behavioral lift, which compares no frame storage, writes the tree with that
            // frame ([`TreeModel::frame_clamped`]); its check still runs against the
            // original's own header. A strict lift cannot rebuild the bytes.
            tree.frame_clamped = behavioral
                && tree.original.format == 0x8001
                && (tree.original.args > 4 || tree.original.locals > 4);
            if tree.original.format != 0x8002 && tree.frame_args() > 4 {
                tree.omitted = Some(format!(
                    "BHAV format {:#06x} with {} arguments has no v2 spelling",
                    tree.original.format, tree.original.args
                ));
                trees.push(tree);
                continue;
            }
            let opts = LiftOptions {
                strict_padding: true,
                annotate_comments: false,
            };
            let labeled =
                format_bhav_labeled_air_with_arities(&tree.original, opts, Some(&lift_arities));
            tree.labeled = tree_body(&labeled);
            let node_order = StructuredSpelling {
                node_order: true,
                joins: true,
            };
            let typed =
                lift_bhav_structured_typed(&tree.original, opts, Some(&lift_arities), node_order)
                    // Control flow the clean structurer gives up on gets labelled loops and blocks;
                    // it has no other branch order and no tails to copy.
                    .or_else(|| {
                        lift_bhav_structured_labelled_typed(
                            &tree.original,
                            opts,
                            Some(&lift_arities),
                        )
                    });
            tree.structured = typed.is_some();
            let lift = typed.unwrap_or_else(|| labeled_lift(&tree.original, labeled));
            let text = lift.text.clone();
            let Some(lift) = ordered_lift(lift) else {
                tree.lifted = text.lines().map(str::to_owned).collect();
                tree.omitted = Some("the lifter produced no tree".to_owned());
                trees.push(tree);
                continue;
            };
            tree.lifted = lift.lifted;
            tree.body_lines = lift.body_lines;
            tree.body = lift.body;
            let true_first = StructuredSpelling {
                node_order: false,
                joins: true,
            };
            if tree.structured
                && let Some(other) = lift_bhav_structured_typed(
                    &tree.original,
                    opts,
                    Some(&lift_arities),
                    true_first,
                )
                && other.text != text
            {
                tree.other_order = ordered_lift(other).map(Box::new);
                // Node numbers are not compared in behavioral mode: the true branch goes
                // first, as written, which needs no negated conditions.
                if behavioral {
                    swap_lift(&mut tree);
                }
            }
            if tree.structured {
                tree.other_tails = copied_tails(&tree, opts, &lift_arities, behavioral);
                // The structurer joins tails when that builds fewer nodes; the shorter text
                // goes first, the other is the fallback.
                if tree
                    .other_tails
                    .as_ref()
                    .is_some_and(|o| o.0.lifted.len() < tree.lifted.len())
                {
                    swap_tails(&mut tree);
                }
            }
            // A variant runs its init/main tree as the object itself.
            let variant_tree = variants
                .iter()
                .any(|v| v.init == tree.id || v.main == tree.id);
            if let Some(body) = &tree.body {
                tree.sim_ctx =
                    tree.lifecycle.is_none() && !variant_tree && prefers_sim_context(body);
            }
            trees.push(tree);
        }
        if behavioral {
            runs_object_hooks_as_object(&mut trees, &variants);
        }

        // Names the bodies use.
        let mut states = BTreeSet::new();
        let mut guid_uses: BTreeMap<u32, usize> = BTreeMap::new();
        let mut extern_calls = BTreeSet::new();
        let mut literal_calls = BTreeMap::new();
        let mut extern_bcons = BTreeMap::new();
        for t in &trees {
            let Some(body) = &t.body else { continue };
            walk_stmts(body, &mut |s| {
                for op in stmt_operands(s) {
                    if let OperandRef::Direct(o) = op {
                        if matches!(o.scope, 0 | 1) && (0..=state_limit).contains(&o.index) {
                            states.insert(o.index);
                        }
                        if o.scope == 26 {
                            let addr = o.index as u16;
                            if let Some(name) = library_bcon_name(addr) {
                                extern_bcons.insert(addr, name);
                            }
                        }
                    }
                }
                for g in stmt_guids(s) {
                    *guid_uses.entry(g).or_default() += 1;
                }
                if let Some((id, pass_temps)) = stmt_call(s) {
                    if !pass_temps
                        && let Some(&arity @ 1..=4) = lift_arities.get(&id)
                        && (!PRIVATE_TREES.contains(&id)
                            || (!variants.iter().any(|v| v.init == id || v.main == id)
                                && trees.iter().any(|callee| {
                                    callee.id == id && usize::from(callee.original.args) >= arity
                                })))
                    {
                        literal_calls.insert(id, arity);
                    }
                    if id >= 256 && !PRIVATE_TREES.contains(&id) {
                        extern_calls.insert(id);
                    }
                }
            });
        }
        let guid_consts = guid_uses
            .into_iter()
            // `lint` asks for a name for any GUID-sized literal (over 0xFFFF).
            .filter(|&(g, n)| g > 0xFFFF || (n > 1 && g > 0x7FFF))
            .map(|(g, _)| (g, format!("GUID_{g:08X}")))
            .collect();

        // Interactions, as comments.
        // Identical tables (one per OBJD, typically) are written once.
        let mut tables: Vec<(Vec<u16>, Vec<String>)> = Vec::new();
        let tree_ident = |id: u16| -> String {
            trees
                .iter()
                .find(|t| t.id == id)
                .map_or_else(|| format!("tree {id}"), |t| t.ident.clone())
        };
        let mut guard_tree_ids: BTreeSet<u16> = BTreeSet::new();
        // Pre-mark private trees whose original BHAV returns `false` or is called in a
        // branching/tested position by another private tree, so their `-> bool` signature stays
        // invariant across `run_ladder` and `restore_idioms` rounds (avoiding spurious pin
        // invalidations when a caller flips between idiomatic and `raw { }`).
        for t in &trees {
            for ins in &t.original.instructions {
                if ins.on_true == 0xFF || ins.on_false == 0xFF {
                    guard_tree_ids.insert(t.id);
                }
                if PRIVATE_TREES.contains(&ins.opcode) && ins.on_true != ins.on_false {
                    guard_tree_ids.insert(ins.opcode);
                }
            }
        }
        for c in iff.all(b"OBJf") {
            if let Ok(parsed) = sims_formats::execution::ObjectFunctions::parse(iff.data(c)) {
                for entry in &parsed.entries {
                    if PRIVATE_TREES.contains(&entry.condition) {
                        guard_tree_ids.insert(entry.condition);
                    }
                }
            }
        }
        for c in iff.all(b"TTAB") {
            let Ok(table) = InteractionTable::parse(iff.data(c)) else {
                continue;
            };
            let names = iff
                .get(b"TTAs", c.id)
                .and_then(|s| StringTable::parse_chunk(iff.data(s), s.flags).ok());
            let mut lines = Vec::new();
            for (i, it) in table.interactions.iter().enumerate() {
                if PRIVATE_TREES.contains(&it.test) {
                    guard_tree_ids.insert(it.test);
                }
                let name = names
                    .as_ref()
                    .and_then(|n| n.entries.get(it.string_index as usize))
                    .map_or_else(
                        || format!("#{i}"),
                        |e| format!("{:?}", clean_label(&e.text)),
                    );
                let guard = if it.test == 0 {
                    String::new()
                } else {
                    format!(", guard {}", tree_ident(it.test))
                };
                lines.push(format!(
                    "{name}: action {}{guard}, autonomy {}",
                    tree_ident(it.action),
                    it.autonomy
                ));
            }
            match tables.iter_mut().find(|(_, l)| *l == lines) {
                Some((ids, _)) => ids.push(c.id),
                None => tables.push((vec![c.id], lines)),
            }
        }
        let interactions = interaction_comments(tables);

        // Sounds: v2 can pin an FWAV's ID and event name when the name is a plain file
        // name (`const s: Sound = Sound::fwav(N, wav: "name");`).
        let original_sounds = fwav_sounds(iff);
        let mut sounds = BTreeMap::new();
        let mut sounds_skipped = BTreeMap::new();
        // Several FWAVs may share one event name (v2 PR F), but only spelled the same way.
        let mut sound_names: BTreeMap<String, &str> = BTreeMap::new();
        let mut event_counts = BTreeMap::new();
        for name in original_sounds.values() {
            *event_counts.entry(name).or_insert(0) += 1;
        }
        // The `STR_N` consts of the object's string tables share the inherent impl's names.
        let mut sound_idents: BTreeSet<String> = original_sounds
            .keys()
            .map(|id| format!("SOUND_{id}"))
            .chain(
                iff.chunks
                    .iter()
                    .filter(|c| &c.tag == b"STR#")
                    .map(|c| format!("STR_{}", c.id)),
            )
            .collect();
        for (&id, name) in &original_sounds {
            let why = if sims_antics::manifest::validate_relative_filename(name, "sound").is_err() {
                "v2 cannot spell its event name (a plain file name)"
            } else if name.len() > MAX_CHUNK_LABEL {
                "its event name is longer than a chunk label, which v2 uses it as"
            } else if *sound_names
                .entry(name.to_ascii_lowercase())
                .or_insert(name.as_str())
                != name.as_str()
            {
                "another FWAV names the same event with other letter case, which v2 does not allow"
            } else {
                let fallback = format!("SOUND_{id}");
                let label = name
                    .rsplit_once('.')
                    .filter(|(_, ext)| ext.eq_ignore_ascii_case("wav"))
                    .map_or(name.as_str(), |(stem, _)| stem);
                let ident = if event_counts[name] == 1 {
                    unique_metadata_const(label, id, &mut sound_idents).unwrap_or(fallback)
                } else {
                    // An event shared by multiple chunks has no single source identifier.
                    fallback
                };
                sounds.insert(
                    id,
                    SoundModel {
                        ident,
                        wav: name.clone(),
                    },
                );
                continue;
            };
            sounds_skipped.insert(id, why);
        }

        let mut global_idents = BTreeSet::new();
        let mut semi_global_idents = BTreeSet::new();
        for &id in &extern_calls {
            if id >= 8192 {
                semi_global_idents.insert(format!("semi_global_{id}"));
            } else {
                global_idents.insert(format!("global_{id}"));
            }
        }
        // A library tree `std::globals` declares with the arity the bodies call it with is
        // named from there; the rest stay in a local block.
        let std_globals: BTreeSet<u16> = extern_calls
            .iter()
            .copied()
            .filter(|id| {
                std_global(*id)
                    .is_some_and(|g| g.params == literal_calls.get(id).copied().unwrap_or(0))
            })
            .collect();
        let extern_calls: BTreeMap<u16, String> = extern_calls
            .into_iter()
            .map(|id| {
                if let Some(g) = std_global(id).filter(|_| std_globals.contains(&id)) {
                    return (id, g.name.to_owned());
                }
                let (prefix, used) = if id >= 8192 {
                    ("semi_global", &mut semi_global_idents)
                } else {
                    ("global", &mut global_idents)
                };
                let fallback = format!("{prefix}_{id}");
                let ident = options
                    .library_names
                    .get(&id)
                    .and_then(|label| unique_metadata_ident(label, id, used))
                    .unwrap_or(fallback);
                (id, ident)
            })
            .collect();
        // `use std::globals::*;` merges with a local `extern mod globals`, unless a local
        // declaration takes a tree id or a name `std::globals` declares (another arity, or
        // another tree): the merge refuses that, so those files keep `more_globals`.
        let local_globals_clash = extern_calls.iter().any(|(id, ident)| {
            *id < 8192
                && !std_globals.contains(id)
                && (std_global(*id).is_some() || std_global_names().contains(ident.as_str()))
        });

        let library_argless: BTreeSet<u16> = options
            .library_argless
            .iter()
            .copied()
            .filter(|id| !PRIVATE_TREES.contains(id) && options.library_arities.get(id) == Some(&0))
            .collect();
        let ctx_original = live_context(iff, &options.library_arities, &library_argless);
        for t in &mut trees {
            t.original_without_unused =
                without_unused_operands(&t.original, &ctx_original).into_owned();
        }
        let library_temp_effects: BTreeMap<u16, (u8, u8)> = if behavioral {
            options
                .library_temp_effects
                .iter()
                .filter(|&(&id, _)| id >= 256 && !(4096..=8191).contains(&id))
                .map(|(&id, &eff)| (id, eff))
                .collect()
        } else {
            BTreeMap::new()
        };
        let (live_out_temps, callee_temp_effects, main_trees, never_false_callees) = if behavioral {
            let orig_trees: BTreeMap<u16, BhavChunk> =
                trees.iter().map(|t| (t.id, t.original.clone())).collect();
            (
                compute_live_out_temps(
                    iff,
                    &orig_trees,
                    &lift_arities,
                    &library_temp_effects,
                    &options.library_private_callers,
                    ctx_original.my_attribute_count,
                ),
                compute_callee_temp_effects(&orig_trees, &lift_arities, &library_temp_effects),
                main_callback_trees(iff),
                never_false_trees(&orig_trees),
            )
        } else {
            (BTreeMap::new(), BTreeMap::new(), None, BTreeSet::new())
        };
        // Behavioral mode only: strict mode's inherit trial (`try_drop_callee_inherit`)
        // proves some callers only once their calls into a callee of the other context go
        // raw, which a callee in its callers' context never makes them.
        if behavioral
            && let Some(entries) = entry_tree_refs(
                iff,
                &trees,
                (primary_init, primary_main),
                &variants,
                &options.library_private_callers,
                true,
            )
        {
            for t in trees.iter_mut().filter(|t| object_trees.contains(&t.id)) {
                t.sim_ctx = false;
            }
            contexts_from_callers(&mut trees, &entries, object_trees);
        }
        // Behavioral mode only: the TTAB actions nothing else runs (no guard, callback,
        // name table, library tree or lifecycle slot names them), which an uncalled void
        // `fn` may stand for ([`Model::behavioral_void_fns`]).
        let void_actions: BTreeSet<u16> = if behavioral
            && let Some(others) = entry_tree_refs(
                iff,
                &trees,
                (primary_init, primary_main),
                &variants,
                &options.library_private_callers,
                false,
            ) {
            ttab_actions(iff)
                .into_iter()
                .filter(|id| PRIVATE_TREES.contains(id) && !others.contains(id))
                .collect()
        } else {
            BTreeSet::new()
        };
        let strings = strings_models(iff, &trees);
        let public_trees = public::public_trees(
            iff,
            &trees,
            (primary_init, primary_main),
            &variants,
            options,
        );
        Ok(Self {
            name: objd_chunk.label.trim().to_owned(),
            guid: objd.guid,
            price: objd.price,
            extra_objds: objds.len() - 1 - variants.len(),
            variants,
            primary_init,
            primary_main,
            strings: strings.0,
            strings_skipped: strings.1,
            bcons,
            extern_bcons,
            states,
            attributes,
            // `objd_word` counts from after the version (VM words 0 and 1).
            object_type: objd_word(OBJECT_TYPE_WORD - 2).filter(|&t| t != DEFAULT_OBJECT_TYPE),
            person_objds_only: objds.iter().all(|c| {
                let at = 4 + (OBJECT_TYPE_WORD - 2) * 2;
                iff.data(c).get(at..at + 2) == Some(&2u16.to_le_bytes()[..])
            }),
            state_limit,
            guid_consts,
            extern_calls,
            std_globals,
            local_globals_clash,
            literal_calls,
            guard_tree_ids,
            trees,
            interactions,
            sounds,
            sounds_skipped,
            ctx_original,
            original_sounds,
            original_resources: resource_chunks(iff),
            original_definitions: definition_data(iff),
            original_strings: string_texts(iff),
            original_lookup: NameLookup::of(iff),
            original_callbacks: callback_slots(iff),
            library_arities: options.library_arities.clone(),
            behavioral,
            live_out_temps,
            callee_temp_effects,
            never_false_callees,
            void_actions,
            library_temp_effects,
            library_contexts: if behavioral {
                options.library_contexts.clone()
            } else {
                BTreeMap::new()
            },
            library_argless,
            library_private_callers: options.library_private_callers.clone(),
            main_trees,
            attribute_labels: fields::attribute_labels(iff),
            public_trees,
            overlay_base: (options.overlay && sims_antics::overlay::check_base(iff).is_ok())
                .then(|| iff.clone()),
            overlay_refused: options
                .overlay
                .then(|| {
                    sims_antics::overlay::check_base(iff)
                        .err()
                        .map(|e| e.message)
                })
                .flatten(),
            inc_cache: std::cell::RefCell::new(None),
            raw_animates: raw_animates::RawAnimates::All,
        })
    }
}

/// Behavioral mode: writes each tree that calls the object's init or main tree (or a
/// variant's) in the object's context, whatever its operands prefer. Those trees run as the
/// object (a variant's init tree that first runs the primary's, say): a Sim tree's call into
/// an object hook builds only raw, and a Sim tree that moves the cursor saves its entry
/// object, which the object's context never does. The context is only how the tree is
/// written, so the check proves the same tree either way.
fn runs_object_hooks_as_object(trees: &mut [TreeModel], variants: &[VariantModel]) {
    let hooks: BTreeSet<u16> = trees
        .iter()
        .filter(|t| matches!(t.lifecycle, Some(Lifecycle::Init | Lifecycle::Main)))
        .map(|t| t.id)
        .chain(variants.iter().flat_map(|v| [v.init, v.main]))
        .collect();
    for t in trees.iter_mut().filter(|t| t.sim_ctx) {
        let mut calls_hook = false;
        if let Some(body) = &t.body {
            walk_stmts(body, &mut |s| {
                calls_hook |= stmt_call(s).is_some_and(|(id, _)| id != t.id && hooks.contains(&id));
            });
        }
        if calls_hook {
            t.sim_ctx = false;
        }
    }
}

/// Sets [`TreeModel::caller_sim`] on each private tree that only other private trees call,
/// when its callers agree on a context: a tree runs with its caller's `me`, so a tree only
/// object trees call runs as the object, and one only Sim trees call runs as the Sim,
/// whichever its operands prefer ([`prefers_sim_context`]). A caller counts in its own
/// [`TreeModel::own_sim`] context, so a chain of such trees takes the context of the tree at
/// its top.
///
/// The callers are read from the original nodes, so a caller written all raw counts too.
/// Only the nodes node 0 reaches count (a dead node never runs), except in an indexed tree
/// (kind 4), which a call may enter at any node, and in a tree whose reached nodes branch
/// out of it (`split_dead_nodes` refuses it): there every node counts.
///
/// A tree is decided once all its callers are: a caller with no structured body (its context
/// is not known) leaves the tree in the context its operands prefer. So does a call cycle:
/// its trees wait on each other and are never decided, nor are the trees only they call. A
/// cycle through a tree that is decided from the start (an entry, say) is no such cycle.
///
/// A tree something else may run is left out: `entries` (the interactions, the object's own
/// slots, the library's known calls and the trees named by string), a lifecycle tree, and a
/// variant's init/main (in `entries`). So is a tree whose callers differ (it is written
/// `context = inherit`, or in the context its operands prefer) or that no tree calls.
///
/// A tree in `object_trees` is written in the object's context whoever calls it: an earlier
/// lift of the file wrote it there after its Sim context failed, so its callees follow it.
///
/// The context is only how the tree is written (`(sim: Sim)` and what `self` names): the
/// nodes it builds are the same, so the check proves the same tree either way.
fn contexts_from_callers(
    trees: &mut [TreeModel],
    entries: &BTreeSet<u16>,
    object_trees: &BTreeSet<u16>,
) {
    let index: BTreeMap<u16, usize> = trees.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
    let mut callers: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); trees.len()];
    for (i, t) in trees.iter().enumerate() {
        // Only the nodes a call may run: from node 0, or any node of an indexed tree.
        let all = &t.original.instructions;
        let live = if t.original.kind == 4 {
            None
        } else {
            sims_antics::node_order::split_dead_nodes(all).map(|(live, _)| live)
        };
        for ins in live.as_deref().unwrap_or(all) {
            if ins.opcode != t.id
                && let Some(&callee) = index.get(&ins.opcode)
            {
                callers[callee].insert(i);
            }
        }
    }
    // The context each decided tree runs in (`None`: not known), and which trees are decided.
    let mut context: Vec<Option<bool>> = trees
        .iter()
        .map(|t| t.body.is_some().then_some(t.sim_ctx))
        .collect();
    for (i, t) in trees.iter_mut().enumerate() {
        if object_trees.contains(&t.id) && t.body.is_some() {
            t.caller_sim = Some(false);
            context[i] = Some(false);
        }
    }
    let mut decided: Vec<bool> = trees
        .iter()
        .zip(&callers)
        .map(|(t, from)| {
            object_trees.contains(&t.id)
                || t.body.is_none()
                || t.lifecycle.is_some()
                || t.omitted.is_some()
                || entries.contains(&t.id)
                || from.is_empty()
        })
        .collect();
    // Each pass decides at least one more tree, or stops.
    loop {
        let mut progress = false;
        for i in 0..trees.len() {
            if decided[i] || !callers[i].iter().all(|&c| decided[c]) {
                continue;
            }
            let mut contexts = callers[i].iter().map(|&c| context[c]);
            let first = contexts.next().flatten();
            let agreed = first.filter(|&f| contexts.all(|c| c == Some(f)));
            trees[i].caller_sim = agreed;
            context[i] = Some(trees[i].own_sim());
            decided[i] = true;
            progress = true;
        }
        if !progress {
            break;
        }
    }
}

/// The trees something other than this object's own code may run, by ID: TTAB actions and
/// guards, `OBJf` conditions and actions, every definition callback, the init and main trees
/// (variants' too), trees a `STR#` table names, and private trees an audited library tree
/// calls, from what this file and the library audit show, however complete the audit is:
/// `None` when a `TTAB`, `OBJf`, `STR#` or the callback slots do not parse. Without
/// `ttab_actions`, a TTAB's actions are left out (its guards are not).
pub(super) fn entry_tree_refs(
    iff: &Iff,
    trees: &[TreeModel],
    (init, main): (u16, u16),
    variants: &[VariantModel],
    library: &LibraryPrivateCallers,
    ttab_actions: bool,
) -> Option<BTreeSet<u16>> {
    let mut out: BTreeSet<u16> = BTreeSet::from([init, main]);
    for v in variants {
        out.extend([v.init, v.main]);
    }
    for c in iff.all(b"TTAB") {
        let table = InteractionTable::parse(iff.data(c)).ok()?;
        for it in &table.interactions {
            out.insert(it.test);
            if ttab_actions {
                out.insert(it.action);
            }
        }
    }
    for c in iff.all(b"OBJf") {
        let parsed = sims_formats::execution::ObjectFunctions::parse(iff.data(c)).ok()?;
        for e in &parsed.entries {
            out.extend([e.condition, e.action]);
        }
    }
    out.extend(callback_slots(iff)?.by_tree.keys());
    out.extend(&library.called_private_ids);
    let mut named: BTreeSet<String> = library
        .global_named_trees
        .iter()
        .map(|n| n.trim().to_lowercase())
        .collect();
    // Run Tree By Name reads whichever `STR#` table its caller names (0x44ba26), not only
    // 303, so every table in the file counts. Another object's tables are not visible here;
    // a tree they name stays proven on its own, so its result at exit is unchanged.
    for c in iff.all(b"STR#") {
        let table = StringTable::parse_chunk(iff.data(c), c.flags).ok()?;
        named.extend(table.entries.iter().map(|e| e.text.trim().to_lowercase()));
    }
    out.extend(
        trees
            .iter()
            .filter(|t| {
                named.contains(&t.label.trim().to_lowercase())
                    || named.contains(&t.original.label.trim().to_lowercase())
            })
            .map(|t| t.id),
    );
    out.remove(&0);
    Some(out)
}

/// Every TTAB's action trees (empty when one does not parse).
fn ttab_actions(iff: &Iff) -> BTreeSet<u16> {
    let mut out = BTreeSet::new();
    for c in iff.all(b"TTAB") {
        let Ok(table) = InteractionTable::parse(iff.data(c)) else {
            return BTreeSet::new();
        };
        out.extend(table.interactions.iter().map(|it| it.action));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use sims_antics::format_bhav_labeled_air_with_arities;
    use sims_formats::behavior::Instruction;

    /// The labeled fallback's body is what the parser reads from the labeled text, as it was
    /// when the decompiler parsed it: an empty tree's empty body, and none for a tree with
    /// `@nN:` nodes.
    #[test]
    fn labeled_fallback_body_matches_the_parse() {
        let opts = LiftOptions {
            strict_padding: true,
            annotate_comments: false,
        };
        let node = Instruction {
            opcode: 0,
            on_true: 0xFE,
            on_false: 0xFE,
            operands: [0; 8],
        };
        let mut checked = 0;
        for format in [0x7fff, 0x8000, 0x8001, 0x8002, 0x8003] {
            for kind in [0, 4] {
                for (args, trailing) in [(0, vec![]), (2, vec![1, 2]), (6, vec![])] {
                    for nodes in [0, 1, 2] {
                        let mut chunk =
                            BhavChunk::new(4300, "Indexed \"tree\"", vec![node.clone(); nodes]);
                        chunk.format = format;
                        chunk.kind = kind;
                        chunk.args = args;
                        chunk.trailing.clone_from(&trailing);
                        let text = format_bhav_labeled_air_with_arities(&chunk, opts, None);
                        let parsed = sims_antics::parser::parse_module(&text)
                            .ok()
                            .and_then(|m| {
                                m.items.into_iter().find_map(|item| match item {
                                    sims_antics::ast::Item::Tree(t) => Some(t.body),
                                    _ => None,
                                })
                            })
                            .filter(|b| !b.iter().any(|s| matches!(s, Stmt::Label { .. })));
                        assert_eq!(labeled_lift(&chunk, text.clone()).body, parsed, "{text}");
                        checked += usize::from(parsed.is_some());
                    }
                }
            }
        }
        assert!(checked > 0);
    }
}
