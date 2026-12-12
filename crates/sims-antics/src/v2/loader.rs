//! Deterministic module loader and `use` import resolver for `.antics` v2.
//!
//! Enforces symlink-free containment within pack roots, `pub fn`/`pub template`
//! visibility across module boundaries, and cycle detection.

use crate::error::{Error, Result, Span};
use crate::manifest::{TomlValue, parse_toml};
use crate::v2::ast::{
    AbiParamSlot, BitflagsDecl, ConstDecl, EnumDecl, ExternBconDecl, ExternFnDecl, ExternModDecl,
    FnDecl, ObjectDecl, ObjectMember, ReturnAbi, TemplateDecl, TestDecl, V2File, V2Item, V2Type,
};
use crate::v2::parser::parse_v2_for_loading;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

mod externs;
mod fs;
mod load;

pub(crate) use externs::{merge_extern_mods, names_module_types};
pub(crate) use fs::read_regular_file_checked;
use fs::{
    resolve_module_file_in_root, resolve_relative_dir_no_symlinks, validate_ident_segment,
    verify_no_symlink_ancestors_to_root, verify_no_symlink_components,
};

/// A fully parsed and import-resolved module graph rooted at one `.antics` file.
#[derive(Debug, Clone)]
pub struct ResolvedModule {
    /// Canonical module identifier (e.g. `"open_pack::objects::open_cot"` or `"<root>"`).
    pub module_id: String,
    /// Functions visible by local name in this module (local + imported), paired with their owning module id.
    pub functions: BTreeMap<String, (String, FnDecl)>,
    /// Templates visible by local name in this module (local + imported), paired with their owning module id.
    pub templates: BTreeMap<String, (String, TemplateDecl)>,
    /// Enums visible by local name in this module (local + imported), paired with their owning module id.
    pub enums: BTreeMap<String, (String, EnumDecl)>,
    /// Bitflags visible by local name in this module (local + imported), paired with their owning module id.
    pub bitflags: BTreeMap<String, (String, BitflagsDecl)>,
    /// Concrete object declarations defined in this module.
    pub objects: Vec<ObjectDecl>,
    /// Every transitively loaded module's local scope (keyed by module id) so
    /// functions/templates/objects imported from module M resolve their own references inside M's scope.
    pub module_scopes: BTreeMap<String, ModuleScope>,
    /// The names this module's `use`s bind to inline helpers that may move the cursor (its
    /// imports' module signatures), which its cursor desugar saw.
    pub imported_moving_fns: BTreeSet<String>,
    /// The `#[stack_obj]` slots of the `extern mod` fns its `use`s bind (by local block name),
    /// which its cursor desugar saw: the imported blocks no longer declare the parameter.
    pub(crate) imported_extern_slots: crate::v2::cursor::ImportedExterns,
}

/// Exported and visible symbols inside a single loaded `.antics` v2 module.
#[derive(Debug, Clone, Default)]
pub struct ModuleScope {
    pub functions: BTreeMap<String, (String, FnDecl)>,
    pub templates: BTreeMap<String, (String, TemplateDecl)>,
    pub enums: BTreeMap<String, (String, EnumDecl)>,
    pub bitflags: BTreeMap<String, (String, BitflagsDecl)>,
    pub objects: BTreeMap<String, (String, ObjectDecl)>,
    /// `extern mod` BHAV bindings visible by local name (local + imported), with their owning module id.
    pub extern_mods: BTreeMap<String, (String, ExternModDecl)>,
    /// `extern bcon` constant bindings visible by local name (local + imported), with their owning module id.
    pub extern_bcons: BTreeMap<String, (String, ExternBconDecl)>,
    /// `const` items visible by local name (local + imported), with their owning module id.
    pub consts: BTreeMap<String, (String, ConstDecl)>,
    /// The names in `enums` and `bitflags` that only the prelude binds (a `std::flags` or
    /// `std::engine` type no item or import of the module names): a BCON table of the name
    /// wins over one.
    pub prelude_types: BTreeSet<String>,
}

/// Optional pack root and external dependency roots for `use` resolution.
#[derive(Debug, Clone, Default)]
pub struct PackResolverConfig {
    /// Logical pack identifier aliases that map to `pack_root` (e.g. `"open_pack"`).
    pub pack_aliases: BTreeSet<String>,
    /// Root directory of the active pack on disk.
    pub pack_root: Option<PathBuf>,
    /// Declared external dependency pack roots (`dep_pack_name -> dir`).
    pub dependencies: BTreeMap<String, PathBuf>,
    /// Optional in-memory virtual files keyed by `"pack_name::mod::path"` (used in tests/in-memory compilation).
    /// A key under `std` is never read: `std` paths name the bundled modules alone.
    pub virtual_modules: BTreeMap<String, String>,
}

impl PackResolverConfig {
    /// Builds a resolver config from a pack directory on disk, reading `[pack]` and
    /// optional `[dependencies]` from `pack.toml` if present.
    pub fn from_pack_dir(pack_dir: &Path) -> Result<Self> {
        let meta = std::fs::symlink_metadata(pack_dir).map_err(|e| {
            Error::new(format!(
                "failed to access pack directory {}: {e}",
                pack_dir.display()
            ))
        })?;
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err(Error::new(format!(
                "pack directory {} must be a real directory, not a symlink",
                pack_dir.display()
            )));
        }
        let canon = std::fs::canonicalize(pack_dir).map_err(|e| {
            Error::new(format!(
                "failed to resolve pack directory {}: {e}",
                pack_dir.display()
            ))
        })?;

        let mut aliases = BTreeSet::new();
        aliases.insert("crate".to_owned());
        aliases.insert("self".to_owned());
        if let Some(base) = pack_dir.file_name().and_then(|s| s.to_str()) {
            let norm = normalize_pack_ident(base);
            if !norm.is_empty() {
                aliases.insert(norm);
            }
        }

        let mut dependencies = BTreeMap::new();
        let pack_toml_path = pack_dir.join("pack.toml");
        if let Ok(pt_meta) = std::fs::symlink_metadata(&pack_toml_path)
            && !pt_meta.file_type().is_symlink()
            && pt_meta.file_type().is_file()
        {
            let text = read_regular_file_checked(&pack_toml_path, &canon)?;
            let table = parse_toml(&text).map_err(|e| e.with_context(pack_toml_path.display()))?;
            if let Some(TomlValue::Table(pack_tbl)) = table.get("pack") {
                if let Some(TomlValue::String(id)) = pack_tbl.get("id") {
                    let norm = normalize_pack_ident(id);
                    if !norm.is_empty() {
                        aliases.insert(norm);
                    }
                }
                if let Some(TomlValue::String(name)) = pack_tbl.get("name") {
                    let norm = normalize_pack_ident(name);
                    if !norm.is_empty() {
                        aliases.insert(norm);
                    }
                }
            }
            if let Some(TomlValue::Table(deps_tbl)) = table.get("dependencies") {
                for (dep_name, dep_val) in deps_tbl {
                    validate_ident_segment(dep_name, Span::default())?;
                    let TomlValue::String(rel) = dep_val else {
                        return Err(Error::new(format!(
                            "[dependencies].{dep_name} in {} must be a relative directory string",
                            pack_toml_path.display()
                        )));
                    };
                    let dep_canon = resolve_relative_dir_no_symlinks(&canon, rel, dep_name)?;
                    dependencies.insert(normalize_pack_ident(dep_name), dep_canon);
                }
            }
        }

        Ok(Self {
            pack_aliases: aliases,
            pack_root: Some(canon),
            dependencies,
            virtual_modules: BTreeMap::new(),
        })
    }

    /// Infers a pack root by walking up from `file_path` looking for `pack.toml`
    /// without following symlinks; falls back to the file's parent directory.
    pub fn infer_for_file(file_path: &Path) -> Result<Self> {
        let start_dir = match file_path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        let mut cur = start_dir;
        for _ in 0..8 {
            let candidate = cur.join("pack.toml");
            if let Ok(meta) = std::fs::symlink_metadata(&candidate)
                && !meta.file_type().is_symlink()
                && meta.file_type().is_file()
            {
                return Self::from_pack_dir(cur);
            }
            let Some(parent) = cur.parent() else {
                break;
            };
            if parent.as_os_str().is_empty() {
                break;
            }
            cur = parent;
        }
        Self::from_pack_dir(start_dir)
    }
}

/// Normalizes a pack name/slug into an ASCII identifier (`"open-pack"` -> `"open_pack"`).
#[must_use]
pub fn normalize_pack_ident(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_underscore = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_underscore = false;
        } else if !prev_underscore && !out.is_empty() {
            out.push('_');
            prev_underscore = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

/// Loads and resolves one root `.antics` v2 source string and all transitive `use` imports.
pub fn resolve_v2_source(
    root_name: &str,
    source: &str,
    config: &PackResolverConfig,
) -> Result<ResolvedModule> {
    let file = parse_v2_for_loading(source, false).map_err(|e| e.with_context(root_name))?;
    let mut loader = ModuleLoader {
        config,
        loaded: BTreeMap::new(),
        loading_stack: Vec::new(),
    };
    loader.resolve_module(root_name.to_owned(), file, true)
}

/// [`resolve_v2_source`] for a test build (v3.2 Wave 6E-1): the root file's `#[test] fn`s
/// become private trees of their object, pinned in source order to the IDs from
/// `first_test_id` up, and are returned with those pins. Imported modules' tests are left
/// out, as every build leaves them out.
pub(crate) fn resolve_v2_source_with_tests(
    root_name: &str,
    source: &str,
    config: &PackResolverConfig,
    first_test_id: u16,
) -> Result<(ResolvedModule, Vec<TestDecl>)> {
    let mut file = parse_v2_for_loading(source, false).map_err(|e| e.with_context(root_name))?;
    let tests = attach_tests(&mut file, first_test_id).map_err(|e| e.with_context(root_name))?;
    let mut loader = ModuleLoader {
        config,
        loaded: BTreeMap::new(),
        loading_stack: Vec::new(),
    };
    let resolved = loader.resolve_module(root_name.to_owned(), file, true)?;
    Ok((resolved, tests))
}

/// Moves `file`'s tests into their objects as `#[bhav] fn` trees pinned from `first_id`.
fn attach_tests(file: &mut V2File, first_id: u16) -> Result<Vec<TestDecl>> {
    let mut tests = std::mem::take(&mut file.tests);
    let objects = file
        .items
        .iter()
        .filter(|i| matches!(i, V2Item::Object(_)))
        .count();
    let mut next = first_id;
    for test in &mut tests {
        let id = next;
        if !(4096..=8191).contains(&id) {
            return Err(Error::at(
                test.span,
                format!(
                    "no private BHAV ID is left for test '{}': the object's trees and the tests before it fill 4096..=8191",
                    test.name()
                ),
            ));
        }
        next = next.saturating_add(1);
        let object = file.items.iter_mut().find_map(|i| match i {
            V2Item::Object(o)
                if test.owner.is_none() || o.type_name.as_deref() == test.owner.as_deref() =>
            {
                Some(o)
            }
            _ => None,
        });
        let object = match (object, &test.owner) {
            (Some(o), Some(_)) => o,
            (Some(o), None) if objects == 1 => o,
            (_, None) => {
                return Err(Error::at(
                    test.span,
                    format!(
                        "a top-level '#[test] fn' runs in its file's object, and this file declares {objects} (move test '{}' into its object's 'impl Name' block)",
                        test.name()
                    ),
                ));
            }
            (None, Some(owner)) => {
                return Err(Error::at(
                    test.span,
                    format!(
                        "test '{}' is in 'impl {owner}', which is no object of this file",
                        test.name()
                    ),
                ));
            }
        };
        test.tree.pinned_id = Some(id);
        object.members.push(ObjectMember::Tree(test.tree.clone()));
    }
    Ok(tests)
}

/// Maximum transitive module import nesting depth.
const MAX_IMPORT_DEPTH: usize = 32;

/// A `.antics` or `.air` file whose path [`check_v2_file`] has checked, with the resolver
/// config of its pack. [`Self::read`] reads its text.
#[derive(Debug, Clone)]
pub struct CheckedV2File {
    /// The resolver config the file builds under: its pack's, or the one inferred for it.
    pub config: PackResolverConfig,
    canonical: PathBuf,
    read_root: PathBuf,
}

impl CheckedV2File {
    /// The file's canonical path.
    #[must_use]
    pub fn canonical_path(&self) -> &Path {
        &self.canonical
    }

    /// Reads the file's text, refusing a file that is no longer a regular file inside the root
    /// it was checked against.
    pub fn read(&self) -> Result<String> {
        read_regular_file_checked(&self.canonical, &self.read_root)
    }
}

/// Reads one `.antics` or `.air` file from disk after verifying symlink-free components
/// and (when `pack_dir` is `Some`) containment within the pack root: [`check_v2_file`], then
/// [`CheckedV2File::read`].
pub fn read_v2_checked_file(
    file_path: &Path,
    pack_dir: Option<&Path>,
) -> Result<(String, PackResolverConfig)> {
    let checked = check_v2_file(file_path, pack_dir)?;
    let source = checked.read()?;
    Ok((source, checked.config))
}

/// The checks [`read_v2_checked_file`] makes before it reads a file, without reading it: the
/// file's resolver config (its pack's when `pack_dir` is `Some`, else inferred), a regular
/// file that is no symlink, no symlinked component on its path, and (with `pack_dir`) a path
/// inside the pack root. A caller that already holds the file's text (a linter given it once)
/// gets the config the build would use from here.
pub fn check_v2_file(file_path: &Path, pack_dir: Option<&Path>) -> Result<CheckedV2File> {
    let config = match pack_dir {
        Some(dir) => PackResolverConfig::from_pack_dir(dir)?,
        None => PackResolverConfig::infer_for_file(file_path)?,
    };
    let abs_file = if file_path.is_absolute() {
        file_path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| Error::new(format!("failed to determine current directory: {e}")))?
            .join(file_path)
    };
    let meta = std::fs::symlink_metadata(file_path)
        .map_err(|e| Error::new(format!("failed to access {}: {e}", file_path.display())))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(Error::new(format!(
            "expected regular file at {} (refusing symlinks and directories)",
            file_path.display()
        )));
    }
    let canon_file = std::fs::canonicalize(file_path)
        .map_err(|e| Error::new(format!("failed to resolve {}: {e}", file_path.display())))?;
    if let Some(root_canon) = &config.pack_root {
        if !canon_file.starts_with(root_canon) && pack_dir.is_some() {
            return Err(Error::new(format!(
                "source file {} is outside pack root {}",
                canon_file.display(),
                root_canon.display()
            )));
        }
        let base_to_check = match pack_dir {
            Some(dir) if dir.is_absolute() => dir.to_path_buf(),
            Some(dir) => std::env::current_dir()
                .map_err(|e| Error::new(format!("failed to determine current directory: {e}")))?
                .join(dir),
            None => root_canon.clone(),
        };
        if let Ok(rel) = abs_file.strip_prefix(&base_to_check) {
            verify_no_symlink_components(&base_to_check, rel)?;
        } else if let Ok(rel) = abs_file.strip_prefix(root_canon) {
            verify_no_symlink_components(root_canon, rel)?;
        } else if canon_file.starts_with(root_canon) {
            // Alternate lexical path (e.g. `/tmp/alias/sub/demo.antics` with `--pack /tmp/pack`):
            // walk the original path BEFORE canonicalization, rejecting any symlink component
            // along the path up to the common ancestor or canonical pack root.
            verify_no_symlink_ancestors_to_root(&abs_file, &base_to_check, root_canon)?;
        }
        // Also verify symlink-free components along the canonical path relative to root_canon.
        if let Ok(rel) = canon_file.strip_prefix(root_canon) {
            verify_no_symlink_components(root_canon, rel)?;
        }
    }
    let read_root = config
        .pack_root
        .as_deref()
        .filter(|r| canon_file.starts_with(r))
        .unwrap_or_else(|| canon_file.parent().unwrap_or(Path::new("/")))
        .to_path_buf();
    Ok(CheckedV2File {
        config,
        canonical: canon_file,
        read_root,
    })
}

/// Loads and resolves one `.antics` v2 file from disk (symlink-free regular file check,
/// rejecting symlinked ancestor components inside or aliasing the pack root).
pub fn resolve_v2_file(file_path: &Path, pack_dir: Option<&Path>) -> Result<ResolvedModule> {
    let (source, config) = read_v2_checked_file(file_path, pack_dir)?;
    let label = file_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("<input.antics>");
    resolve_v2_source(label, &source, &config)
}

#[derive(Clone)]
struct LoadedModuleData {
    /// Only items declared `pub` in this module (plus object declarations exported by type name).
    pub_functions: BTreeMap<String, FnDecl>,
    pub_templates: BTreeMap<String, TemplateDecl>,
    pub_enums: BTreeMap<String, EnumDecl>,
    pub_bitflags: BTreeMap<String, BitflagsDecl>,
    pub_objects: BTreeMap<String, ObjectDecl>,
    pub_extern_mods: BTreeMap<String, ExternModDecl>,
    pub_extern_bcons: BTreeMap<String, ExternBconDecl>,
    pub_consts: BTreeMap<String, ConstDecl>,
    /// All items declared locally (for private-visibility error diagnostics).
    all_local_names: BTreeSet<String>,
    /// The module's signature for the cursor desugar: its `pub` inline helpers that may move
    /// the cursor, which a module that imports one saves a handle around.
    moving_fns: BTreeSet<String>,
    /// Each `pub` template's inline helpers that may move the cursor: an object made from the
    /// template calls them as its own (`self.hop()`).
    template_moving_fns: BTreeMap<String, BTreeSet<String>>,
    /// Its exported `extern mod` fns' `#[stack_obj]` slots (its `pub` blocks' and its `pub`
    /// templates' member blocks'), read before the cursor desugar took the parameters out.
    extern_slots: crate::v2::cursor::ExportedExterns,
    /// Complete scope visible inside this module.
    scope: ModuleScope,
}

impl LoadedModuleData {
    /// Every name a `use module::*;` imports, sorted.
    fn pub_names(&self) -> BTreeSet<String> {
        self.pub_functions
            .keys()
            .chain(self.pub_templates.keys())
            .chain(self.pub_enums.keys())
            .chain(self.pub_bitflags.keys())
            .chain(self.pub_objects.keys())
            .chain(self.pub_extern_mods.keys())
            .chain(self.pub_extern_bcons.keys())
            .chain(self.pub_consts.keys())
            .cloned()
            .collect()
    }
}

/// The built-in module that declares the prelude types (`Height`, `Placement`).
pub(crate) const STD_PRELUDE_MODULE: &str = "std::flags";

/// The built-in module that declares prelude helper verbs (`animate`, `route_to`, `snap`),
/// automatically imported into every module unless shadowed by a local or explicit binding.
pub(crate) const STD_PRELUDE_FNS_MODULE: &str = "std::prelude";

/// The built-in modules whose `pub enum`s and `pub bitflags` every module sees without a
/// `use` (`AnimFlags::Interruptible`, `RelFacing::Any`), unless a local item or an import
/// binds the name first.
pub(crate) const STD_PRELUDE_TYPE_MODULES: [&str; 2] = ["flags", "engine"];

/// The built-in `std` modules, in the order an unknown-module error lists them.
pub const STD_MODULES: [&str; 11] = [
    "globals", "flags", "engine", "math", "motives", "budget", "prelude", "sim", "time", "rel",
    "rng",
];

/// The source of a built-in `std::<module>` (`use std::globals::*;`), if there is one.
pub fn std_module_source(segs: &[String]) -> Option<&'static str> {
    match segs {
        [m] if m == "globals" => Some(include_str!("std/globals.antics")),
        [m] if m == "flags" => Some(include_str!("std/flags.antics")),
        [m] if m == "engine" => Some(include_str!("std/engine.antics")),
        [m] if m == "math" => Some(include_str!("std/math.antics")),
        [m] if m == "motives" => Some(include_str!("std/motives.antics")),
        [m] if m == "budget" => Some(include_str!("std/budget.antics")),
        [m] if m == "prelude" => Some(include_str!("std/prelude.antics")),
        [m] if m == "sim" => Some(include_str!("std/sim.antics")),
        [m] if m == "time" => Some(include_str!("std/time.antics")),
        [m] if m == "rel" => Some(include_str!("std/rel.antics")),
        [m] if m == "rng" => Some(include_str!("std/rng.antics")),
        _ => None,
    }
}

/// A resolved `std` module: the modules it imports (path and place) and what it exports.
type StdModuleLoaded = (Vec<(Vec<String>, Span)>, LoadedModuleData);

/// The [`StdModuleLoaded`] of each `std` module, keyed by its canonical key and the thread's
/// modes.
type StdModuleCache = std::sync::Mutex<BTreeMap<(String, crate::v2::ThreadModes), StdModuleLoaded>>;

/// Each `std` module as resolved under a thread's modes ([`crate::v2::thread_modes`]),
/// process-wide: every build imports some, and their text never changes.
fn std_modules_loaded() -> &'static StdModuleCache {
    static LOADED: std::sync::OnceLock<StdModuleCache> = std::sync::OnceLock::new();
    LOADED.get_or_init(Default::default)
}

struct ModuleLoader<'a> {
    config: &'a PackResolverConfig,
    loaded: BTreeMap<String, LoadedModuleData>,
    loading_stack: Vec<String>,
}

/// Whether two semi-global library names name the same file (the engine matches them ignoring
/// ASCII case).
pub(crate) fn same_library(a: &Option<String>, b: &Option<String>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (None, None) => true,
        _ => false,
    }
}
