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

/// Resolves a relative dependency directory from `base_canon`, rejecting absolute paths
/// and any symlink component along the traversal.
fn resolve_relative_dir_no_symlinks(
    base_canon: &Path,
    rel: &str,
    dep_name: &str,
) -> Result<PathBuf> {
    use std::path::Component;

    if rel.is_empty() {
        return Err(Error::new(format!(
            "[dependencies].{dep_name} path cannot be empty"
        )));
    }
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return Err(Error::new(format!(
            "[dependencies].{dep_name} must be a relative path, got '{}'",
            rel
        )));
    }
    let mut cur = base_canon.to_path_buf();
    for comp in rel_path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !cur.pop() {
                    return Err(Error::new(format!(
                        "[dependencies].{dep_name} path '{rel}' escapes filesystem root"
                    )));
                }
            }
            Component::Normal(seg) => {
                cur.push(seg);
                let meta = std::fs::symlink_metadata(&cur).map_err(|e| {
                    Error::new(format!(
                        "failed to access dependency pack '{dep_name}' at {}: {e}",
                        cur.display()
                    ))
                })?;
                if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
                    return Err(Error::new(format!(
                        "dependency pack '{dep_name}' path component {} must be a real directory, not a symlink",
                        cur.display()
                    )));
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(Error::new(format!(
                    "[dependencies].{dep_name} must be a relative path, got '{rel}'"
                )));
            }
        }
    }
    let final_meta = std::fs::symlink_metadata(&cur).map_err(|e| {
        Error::new(format!(
            "failed to access dependency pack '{dep_name}' at {}: {e}",
            cur.display()
        ))
    })?;
    if final_meta.file_type().is_symlink() || !final_meta.file_type().is_dir() {
        return Err(Error::new(format!(
            "dependency pack '{dep_name}' at {} must be a real directory, not a symlink",
            cur.display()
        )));
    }
    std::fs::canonicalize(&cur).map_err(|e| {
        Error::new(format!(
            "failed to resolve dependency pack '{dep_name}': {e}"
        ))
    })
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

fn is_macos_system_symlink(path: &Path) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    if path.components().count() != 2 {
        return false;
    }
    std::fs::canonicalize(path)
        .map(|canon| canon.starts_with("/private/"))
        .unwrap_or(false)
}

/// Walks an uncanonicalized source path to catch symlinked ancestor components even when
/// `abs_file` does not lexically start with `base_to_check` or `root_canon` (e.g.
/// `/tmp/alias/sub/demo.antics` where `/tmp/alias -> /tmp/pack`).
fn verify_no_symlink_ancestors_to_root(
    abs_file: &Path,
    base_to_check: &Path,
    root_canon: &Path,
) -> Result<()> {
    // 1. Check from the longest common lexical prefix with `base_to_check` down to `abs_file`
    //    (allows macOS's top-level `/var` / `/tmp` -> `/private/*` system symlinks while
    //    still catching any real symlink component like `/tmp/alias/...`).
    let mut common = PathBuf::new();
    for (a, b) in abs_file.components().zip(base_to_check.components()) {
        if a == b {
            common.push(a.as_os_str());
        } else {
            break;
        }
    }
    if let Ok(rel) = abs_file.strip_prefix(&common) {
        verify_no_symlink_components(&common, rel)?;
    }
    // 2. Also walk parent links upward while canonical path remains within `root_canon`
    //    (checking `symlink_metadata` at each step BEFORE testing canonical equality, so a
    //    symlink pointing directly to `root_canon` itself is rejected).
    let mut cur = abs_file;
    while std::fs::canonicalize(cur)
        .ok()
        .is_some_and(|c| c.starts_with(root_canon))
    {
        let meta = std::fs::symlink_metadata(cur)
            .map_err(|e| Error::new(format!("failed to inspect {}: {e}", cur.display())))?;
        if meta.file_type().is_symlink() && !is_macos_system_symlink(cur) {
            return Err(Error::new(format!(
                "refusing to follow symlink path component: {}",
                cur.display()
            )));
        }
        if std::fs::canonicalize(cur).ok().as_deref() == Some(root_canon) {
            break;
        }
        let Some(parent) = cur.parent() else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent;
    }
    Ok(())
}

fn verify_no_symlink_components(base: &Path, rel: &Path) -> Result<()> {
    use std::path::Component;
    let mut cur = base.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => {
                cur.push(seg);
                let meta = std::fs::symlink_metadata(&cur)
                    .map_err(|e| Error::new(format!("failed to inspect {}: {e}", cur.display())))?;
                if meta.file_type().is_symlink() && !is_macos_system_symlink(&cur) {
                    return Err(Error::new(format!(
                        "refusing to follow symlink path component: {}",
                        cur.display()
                    )));
                }
            }
            Component::ParentDir => {
                return Err(Error::new(format!(
                    "refusing '..' traversal component inside {}",
                    rel.display()
                )));
            }
            Component::RootDir | Component::Prefix(_) => {}
        }
    }
    Ok(())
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

/// `#[id(N)] fn name(p: T, ..) -> R`, for merge diagnostics.
fn extern_fn_text(f: &ExternFnDecl) -> String {
    let params: Vec<String> = f
        .ctx
        .contexts
        .iter()
        .map(|cp| cp.declaration())
        .chain(f.params.iter().map(|p| match p.slot {
            AbiParamSlot::Positional => format!("{}: {}", p.name, p.ty.display_name()),
            AbiParamSlot::Temp(n) => format!("#[temp({n})] {}: {}", p.name, p.ty.display_name()),
            AbiParamSlot::StackObj => format!("#[stack_obj] {}: {}", p.name, p.ty.display_name()),
        }))
        .collect();
    let ret = match &f.ret {
        ReturnAbi::OptionTuple { fields } => {
            let types = fields
                .iter()
                .map(|(ty, _)| ty.display_name())
                .collect::<Vec<_>>()
                .join(", ");
            let temps = fields
                .iter()
                .map(|(_, temp)| temp.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            format!(" -> Option<({types})> (temps [{temps}])")
        }
        ReturnAbi::Void => String::new(),
        ReturnAbi::Bool => " -> bool".to_owned(),
        ReturnAbi::Result => " -> Result".to_owned(),
        ReturnAbi::Value {
            ty,
            temp,
            option: false,
        } => format!(" -> {} (temp {temp})", ty.display_name()),
        ReturnAbi::Value {
            ty,
            temp,
            option: true,
        } => format!(" -> Option<{}> (temp {temp})", ty.display_name()),
        ReturnAbi::ResultValue { ty, temp } => {
            format!(" -> Result<{}> (temp {temp})", ty.display_name())
        }
    };
    let frame = match f.frame {
        Some(crate::v2::ast::ExternFrame::Args(n)) => format!(" #[frame(args = {n})]"),
        Some(crate::v2::ast::ExternFrame::Unknown) => " #[frame(args = unknown)]".to_owned(),
        None => String::new(),
    };
    format!(
        "#[id({})]{frame} fn {}({}){ret}",
        f.id,
        f.name,
        params.join(", ")
    )
}

/// Whether two extern fns call their tree the same way: parameter types and slots, and the
/// return ABI (parameter names may differ). `-> bool` and `-> Option<T>` call it the same way
/// (the second also reads the temp the true exit fills), so a declaration written as `-> bool`
/// still merges with one that types the value. Two `Option` declarations must agree on the type
/// and the temp.
fn same_extern_abi(a: &ExternFnDecl, b: &ExternFnDecl) -> bool {
    let option = |r: &ReturnAbi| {
        matches!(
            r,
            ReturnAbi::Value { option: true, .. } | ReturnAbi::OptionTuple { .. }
        )
    };
    let bool_and_option = |x: &ReturnAbi, y: &ReturnAbi| *x == ReturnAbi::Bool && option(y);
    (a.ret == b.ret || bool_and_option(&a.ret, &b.ret) || bool_and_option(&b.ret, &a.ret))
        && a.params.len() == b.params.len()
        && a.params
            .iter()
            .zip(&b.params)
            .all(|(x, y)| x.ty == y.ty && x.slot == y.slot)
}

/// Whether `ty` names a type that resolves in the declaring scope: an enum, bitflags or object of
/// a module, or `Self` (built-in types such as `Height` are the same everywhere).
fn names_a_module_type(ty: &V2Type) -> bool {
    match ty {
        V2Type::Named(name) => name == "Self" || !crate::v2::ast::is_reserved_type_name(name),
        V2Type::MutRef(inner) => names_a_module_type(inner),
        _ => false,
    }
}

/// Whether `f` names a type of its module (an enum, an object), which resolves in the scope
/// that owns its declaration.
pub(crate) fn names_module_types(f: &ExternFnDecl) -> bool {
    f.params.iter().any(|p| names_a_module_type(&p.ty))
        || matches!(&f.ret, ReturnAbi::Value { ty, .. } | ReturnAbi::ResultValue { ty, .. } if names_a_module_type(ty))
        || matches!(&f.ret, ReturnAbi::OptionTuple { fields } if fields.iter().any(|(ty, _)| names_a_module_type(ty)))
}

/// Merges two `extern mod` blocks bound to the same name, e.g. a local `extern mod globals { .. }`
/// (owned by `a_owner`) and `use std::globals::*;` (owned by `b_owner`), into one block and the
/// module that owns it.
///
/// The merged block's types resolve in its owner, so only one side may name module types: that
/// side owns the merge (otherwise the first does), and the merge is refused when both sides of
/// two modules do. A fn both declare must be the same declaration (id, parameters, return), and
/// each fn must call its tree the way every fn of the other side for that tree does. The result
/// does not depend on which side comes first. Errors point at `at`.
pub(crate) fn merge_extern_mods(
    a_owner: &str,
    a: &ExternModDecl,
    b_owner: &str,
    b: &ExternModDecl,
    at: Span,
) -> Result<(String, ExternModDecl)> {
    let typed_a = a.fns.iter().find(|f| names_module_types(f));
    let typed_b = b.fns.iter().find(|f| names_module_types(f));
    let ((base_owner, base), (extra_owner, extra)) = match (typed_a, typed_b) {
        (Some(fa), Some(fb)) if a_owner != b_owner => {
            return Err(Error::at(
                at,
                format!(
                    "extern mod '{}' cannot merge {a_owner}'s and {b_owner}'s declarations: both name types of their own module (`{}` and `{}`)",
                    a.name,
                    extern_fn_text(fa),
                    extern_fn_text(fb)
                ),
            ));
        }
        (None, Some(_)) => ((b_owner, b), (a_owner, a)),
        _ => ((a_owner, a), (b_owner, b)),
    };
    if !same_library(&a.library, &b.library) {
        let lib = |l: &Option<String>| match l {
            Some(l) => format!("semi-global library \"{l}\""),
            None => "no library".to_owned(),
        };
        return Err(Error::at(
            at,
            format!(
                "extern mod '{}' is declared for {} in {a_owner} and for {} in {b_owner}",
                a.name,
                lib(&a.library),
                lib(&b.library)
            ),
        ));
    }
    let mut merged = base.clone();
    for f in &extra.fns {
        // Every fn of the other side for the same tree, an exact duplicate's aliases too.
        if let Some(b) = base
            .fns
            .iter()
            .find(|b| b.id == f.id && !same_extern_abi(b, f))
        {
            return Err(Error::at(
                at,
                format!(
                    "extern mod '{}' calls tree {} two ways: `{}` in {base_owner} and `{}` in {extra_owner}",
                    base.name,
                    f.id,
                    extern_fn_text(b),
                    extern_fn_text(f)
                ),
            ));
        }
        if let Some(b) = base.fns.iter().find(|b| b.name == f.name) {
            // One name keeps one meaning: its declarations must agree exactly, so the merge does
            // not depend on which side comes first. The frame width is compared as declared or
            // implied (`#[frame(args = 0)]` on an argless fn is the same width), and `unknown`
            // agrees only with `unknown`.
            let same = b.id == f.id
                && b.ret == f.ret
                && b.frame_args() == f.frame_args()
                && b.ctx.same_requirements(&f.ctx)
                && same_extern_abi(b, f)
                && b.params
                    .iter()
                    .zip(&f.params)
                    .all(|(x, y)| x.name == y.name);
            if same {
                continue;
            }
            return Err(Error::at(
                at,
                format!(
                    "extern mod '{}' declares fn '{}' twice, differently: `{}` in {base_owner} and `{}` in {extra_owner}",
                    base.name,
                    f.name,
                    extern_fn_text(b),
                    extern_fn_text(f)
                ),
            ));
        }
        merged.fns.push(f.clone());
    }
    Ok((base_owner.to_owned(), merged))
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

impl<'a> ModuleLoader<'a> {
    /// Resolves a module parsed by [`parse_v2_for_loading`]: loads its imports first, so its
    /// cursor desugar sees which imported inline helpers may move the cursor (their modules'
    /// signatures), then resolves the desugared file.
    fn resolve_module(
        &mut self,
        module_id: String,
        mut file: V2File,
        is_root: bool,
    ) -> Result<ResolvedModule> {
        self.loading_stack.push(module_id.clone());
        let mut keys = BTreeMap::new();
        for use_decl in &file.uses {
            let key = self.load_module_path(&use_decl.module_path, use_decl.span)?;
            keys.insert(use_decl.module_path.clone(), key);
        }
        self.loading_stack.pop();
        let imported = crate::v2::cursor::moving_imports(&file, |path| {
            keys.get(path)
                .and_then(|key| self.loaded.get(key))
                .map(|module| crate::v2::cursor::ModuleSignature {
                    moving: &module.moving_fns,
                    templates: &module.template_moving_fns,
                    names: module.pub_names(),
                    externs: &module.extern_slots,
                })
        });
        let extern_slots = crate::v2::cursor::exported_externs(&file);
        let moving = crate::v2::cursor::desugar_file(&mut file, &imported)?;
        self.resolve_parsed_module(module_id, &file, is_root, imported, moving, extern_slots)
    }

    fn resolve_parsed_module(
        &mut self,
        module_id: String,
        file: &V2File,
        is_root: bool,
        imported: crate::v2::cursor::Imports,
        moving: BTreeSet<String>,
        extern_slots: crate::v2::cursor::ExportedExterns,
    ) -> Result<ResolvedModule> {
        self.loading_stack.push(module_id.clone());

        let mut functions: BTreeMap<String, (String, FnDecl)> = BTreeMap::new();
        let mut templates: BTreeMap<String, (String, TemplateDecl)> = BTreeMap::new();
        let mut enums: BTreeMap<String, (String, EnumDecl)> = BTreeMap::new();
        let mut bitflags: BTreeMap<String, (String, BitflagsDecl)> = BTreeMap::new();
        let mut imported_objects: BTreeMap<String, (String, ObjectDecl)> = BTreeMap::new();
        let mut objects = Vec::new();
        let mut pub_functions = BTreeMap::new();
        let mut pub_templates = BTreeMap::new();
        let mut pub_enums = BTreeMap::new();
        let mut pub_bitflags = BTreeMap::new();
        let mut pub_objects = BTreeMap::new();
        let mut extern_mods: BTreeMap<String, (String, ExternModDecl)> = BTreeMap::new();
        let mut extern_bcons: BTreeMap<String, (String, ExternBconDecl)> = BTreeMap::new();
        let mut pub_extern_mods = BTreeMap::new();
        let mut pub_extern_bcons = BTreeMap::new();
        let mut consts: BTreeMap<String, (String, ConstDecl)> = BTreeMap::new();
        let mut pub_consts = BTreeMap::new();
        let mut all_local_names = BTreeSet::new();

        // 1. Register local items first so duplicate local names are caught clearly.
        for item in &file.items {
            match item {
                V2Item::Const(c) => {
                    if !all_local_names.insert(c.name.clone()) {
                        return Err(Error::at(
                            c.span,
                            format!("duplicate top-level item '{}' in {module_id}", c.name),
                        ));
                    }
                    if c.is_pub {
                        pub_consts.insert(c.name.clone(), c.clone());
                    }
                    consts.insert(c.name.clone(), (module_id.clone(), c.clone()));
                }
                V2Item::Fn(f) => {
                    if !all_local_names.insert(f.name.clone()) {
                        return Err(Error::at(
                            f.span,
                            format!("duplicate top-level item '{}' in {module_id}", f.name),
                        ));
                    }
                    if f.is_pub {
                        pub_functions.insert(f.name.clone(), f.clone());
                    }
                    functions.insert(f.name.clone(), (module_id.clone(), f.clone()));
                }
                V2Item::Template(t) => {
                    if !all_local_names.insert(t.name.clone()) {
                        return Err(Error::at(
                            t.span,
                            format!("duplicate top-level item '{}' in {module_id}", t.name),
                        ));
                    }
                    if t.is_pub {
                        pub_templates.insert(t.name.clone(), t.clone());
                    }
                    templates.insert(t.name.clone(), (module_id.clone(), t.clone()));
                }
                V2Item::Enum(e) => {
                    if !all_local_names.insert(e.name.clone()) {
                        return Err(Error::at(
                            e.span,
                            format!("duplicate top-level item '{}' in {module_id}", e.name),
                        ));
                    }
                    if e.is_pub {
                        pub_enums.insert(e.name.clone(), e.clone());
                    }
                    enums.insert(e.name.clone(), (module_id.clone(), e.clone()));
                }
                V2Item::Bitflags(b) => {
                    if !all_local_names.insert(b.name.clone()) {
                        return Err(Error::at(
                            b.span,
                            format!("duplicate top-level item '{}' in {module_id}", b.name),
                        ));
                    }
                    if b.is_pub {
                        pub_bitflags.insert(b.name.clone(), b.clone());
                    }
                    bitflags.insert(b.name.clone(), (module_id.clone(), b.clone()));
                }
                V2Item::ExternMod(m) => {
                    if !all_local_names.insert(m.name.clone()) {
                        return Err(Error::at(
                            m.span,
                            format!("duplicate top-level item '{}' in {module_id}", m.name),
                        ));
                    }
                    if m.is_pub {
                        pub_extern_mods.insert(m.name.clone(), m.clone());
                    }
                    extern_mods.insert(m.name.clone(), (module_id.clone(), m.clone()));
                }
                V2Item::ExternBcon(b) => {
                    if !all_local_names.insert(b.name.clone()) {
                        return Err(Error::at(
                            b.span,
                            format!("duplicate top-level item '{}' in {module_id}", b.name),
                        ));
                    }
                    if b.is_pub {
                        pub_extern_bcons.insert(b.name.clone(), b.clone());
                    }
                    extern_bcons.insert(b.name.clone(), (module_id.clone(), b.clone()));
                }
                V2Item::Object(obj) => {
                    let type_name = obj.type_ident();
                    if crate::v2::ast::is_reserved_type_name(&type_name) {
                        return Err(Error::at(
                            obj.span,
                            format!(
                                "object '{}' derives reserved built-in type name '{type_name}'",
                                obj.name
                            ),
                        ));
                    }
                    if !all_local_names.insert(type_name.clone()) {
                        return Err(Error::at(
                            obj.span,
                            format!(
                                "duplicate top-level item/object type '{type_name}' in {module_id}"
                            ),
                        ));
                    }
                    // Only a module another one imports exports its objects.
                    if !is_root {
                        pub_objects.insert(type_name.clone(), obj.clone());
                    }
                    imported_objects.insert(type_name, (module_id.clone(), obj.clone()));
                    objects.push(obj.clone());
                }
            }
        }

        // 2. Resolve each `use` declaration.
        for use_decl in &file.uses {
            let target_key = self.load_module_path(&use_decl.module_path, use_decl.span)?;
            let target = self
                .loaded
                .get(&target_key)
                .expect("load_module_path inserts into self.loaded");
            let glob_items: Vec<crate::v2::ast::UseItem>;
            let use_items = match use_decl.items.as_slice() {
                [only] if only.name == "*" => {
                    glob_items = target
                        .pub_names()
                        .into_iter()
                        // `std::flags` declares the prelude types (`Height`, `Placement`),
                        // which every module already sees under their built-in names.
                        .filter(|n| !crate::v2::ast::is_reserved_type_name(n))
                        // A name already bound here (a local item or an earlier import)
                        // shadows the glob's.
                        .filter(|n| {
                            // Two `extern mod` blocks of one name merge instead.
                            (extern_mods.contains_key(n) && target.pub_extern_mods.contains_key(n))
                                || !(functions.contains_key(n)
                                    || templates.contains_key(n)
                                    || enums.contains_key(n)
                                    || bitflags.contains_key(n)
                                    || imported_objects.contains_key(n)
                                    || extern_mods.contains_key(n)
                                    || extern_bcons.contains_key(n)
                                    || consts.contains_key(n))
                        })
                        .map(|name| crate::v2::ast::UseItem {
                            span: only.span,
                            name,
                            alias: None,
                        })
                        .collect();
                    glob_items.as_slice()
                }
                items => items,
            };
            for item in use_items {
                let local_name = item.alias.as_ref().unwrap_or(&item.name);
                // `use std::flags::Height;` names the prelude type itself: nothing to bind.
                if target_key == STD_PRELUDE_MODULE
                    && item.alias.is_none()
                    && crate::v2::ast::is_std_prelude_type_name(local_name)
                {
                    continue;
                }
                if crate::v2::ast::is_reserved_type_name(local_name) {
                    return Err(Error::at(
                        item.span,
                        format!("cannot bind import to reserved built-in type name '{local_name}'"),
                    ));
                }
                if local_name == "world" {
                    return Err(Error::at(
                        item.span,
                        "'world' names the engine globals ('world.hour') and cannot name an import",
                    ));
                }
                let name_taken = functions.contains_key(local_name)
                    || templates.contains_key(local_name)
                    || enums.contains_key(local_name)
                    || bitflags.contains_key(local_name)
                    || imported_objects.contains_key(local_name)
                    || extern_mods.contains_key(local_name)
                    || extern_bcons.contains_key(local_name)
                    || consts.contains_key(local_name);
                if let Some(fn_decl) = target.pub_functions.get(&item.name) {
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    functions.insert(local_name.clone(), (target_key.clone(), fn_decl.clone()));
                } else if let Some(tpl_decl) = target.pub_templates.get(&item.name) {
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    templates.insert(local_name.clone(), (target_key.clone(), tpl_decl.clone()));
                } else if let Some(enum_decl) = target.pub_enums.get(&item.name) {
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    enums.insert(local_name.clone(), (target_key.clone(), enum_decl.clone()));
                } else if let Some(bf_decl) = target.pub_bitflags.get(&item.name) {
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    bitflags.insert(local_name.clone(), (target_key.clone(), bf_decl.clone()));
                } else if let Some(obj_decl) = target.pub_objects.get(&item.name) {
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    imported_objects
                        .insert(local_name.clone(), (target_key.clone(), obj_decl.clone()));
                } else if let Some(m_decl) = target.pub_extern_mods.get(&item.name) {
                    if let Some((base_owner, base)) = extern_mods.get(local_name) {
                        let merged =
                            merge_extern_mods(base_owner, base, &target_key, m_decl, item.span)?;
                        extern_mods.insert(local_name.clone(), merged);
                        continue;
                    }
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    extern_mods.insert(local_name.clone(), (target_key.clone(), m_decl.clone()));
                } else if let Some(b_decl) = target.pub_extern_bcons.get(&item.name) {
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    extern_bcons.insert(local_name.clone(), (target_key.clone(), b_decl.clone()));
                } else if let Some(c_decl) = target.pub_consts.get(&item.name) {
                    if name_taken {
                        return Err(Error::at(
                            item.span,
                            format!(
                                "imported name '{local_name}' collides with an existing binding"
                            ),
                        ));
                    }
                    consts.insert(local_name.clone(), (target_key.clone(), c_decl.clone()));
                } else if target.all_local_names.contains(&item.name) {
                    return Err(Error::at(
                        item.span,
                        format!(
                            "item '{}' in module '{}' is private (declare it 'pub' to import)",
                            item.name, target_key
                        ),
                    ));
                } else {
                    return Err(Error::at(
                        item.span,
                        format!("module '{}' has no item named '{}'", target_key, item.name),
                    ));
                }
            }
        }

        // 3. Auto-import `std::prelude` convenience verbs unless already bound here.
        let mut prelude_types = BTreeSet::new();
        if module_id != STD_PRELUDE_FNS_MODULE && !module_id.starts_with("std::") {
            let prelude_path = vec!["std".to_owned(), "prelude".to_owned()];
            let prelude_key = self.load_module_path(&prelude_path, Span::default())?;
            if let Some(prelude) = self.loaded.get(&prelude_key) {
                for (name, fn_decl) in &prelude.pub_functions {
                    let taken = functions.contains_key(name)
                        || templates.contains_key(name)
                        || enums.contains_key(name)
                        || bitflags.contains_key(name)
                        || imported_objects.contains_key(name)
                        || extern_mods.contains_key(name)
                        || extern_bcons.contains_key(name)
                        || consts.contains_key(name);
                    if !taken {
                        functions.insert(name.clone(), (prelude_key.clone(), fn_decl.clone()));
                    }
                }
            }
            // 4. Auto-import the `std::flags` and `std::engine` types (`AnimFlags`,
            //    `RelFacing`, ...) the same way: a local item or any import of the name wins.
            for module in STD_PRELUDE_TYPE_MODULES {
                let path = vec!["std".to_owned(), module.to_owned()];
                let key = self.load_module_path(&path, Span::default())?;
                let Some(std_module) = self.loaded.get(&key) else {
                    continue;
                };
                let taken =
                    |name: &String,
                     enums: &BTreeMap<String, (String, EnumDecl)>,
                     bitflags: &BTreeMap<String, (String, BitflagsDecl)>| {
                        all_local_names.contains(name)
                            || crate::v2::ast::is_reserved_type_name(name)
                            || functions.contains_key(name)
                            || templates.contains_key(name)
                            || enums.contains_key(name)
                            || bitflags.contains_key(name)
                            || imported_objects.contains_key(name)
                            || extern_mods.contains_key(name)
                            || extern_bcons.contains_key(name)
                            || consts.contains_key(name)
                    };
                for (name, decl) in &std_module.pub_enums {
                    if !taken(name, &enums, &bitflags) {
                        enums.insert(name.clone(), (key.clone(), decl.clone()));
                        prelude_types.insert(name.clone());
                    }
                }
                for (name, decl) in &std_module.pub_bitflags {
                    if !taken(name, &enums, &bitflags) {
                        bitflags.insert(name.clone(), (key.clone(), decl.clone()));
                        prelude_types.insert(name.clone());
                    }
                }
            }
        }

        self.loading_stack.pop();

        let scope = ModuleScope {
            functions: functions.clone(),
            templates: templates.clone(),
            enums: enums.clone(),
            bitflags: bitflags.clone(),
            objects: imported_objects,
            extern_mods,
            extern_bcons,
            consts,
            prelude_types,
        };

        if !is_root {
            let template_moving_fns = pub_templates
                .iter()
                .map(|(name, t): (&String, &TemplateDecl)| {
                    let fns = t
                        .members
                        .iter()
                        .filter_map(|m| match m {
                            crate::v2::ast::ObjectMember::Fn(f) if moving.contains(&f.name) => {
                                Some(f.name.clone())
                            }
                            _ => None,
                        })
                        .collect();
                    (name.clone(), fns)
                })
                .collect();
            let moving_fns = moving
                .into_iter()
                .filter(|name| pub_functions.contains_key(name))
                .collect();
            self.loaded.insert(
                module_id.clone(),
                LoadedModuleData {
                    pub_functions,
                    pub_templates,
                    pub_enums,
                    pub_bitflags,
                    pub_objects,
                    pub_extern_mods,
                    pub_extern_bcons,
                    pub_consts,
                    all_local_names,
                    moving_fns,
                    template_moving_fns,
                    extern_slots,
                    scope: scope.clone(),
                },
            );
        }

        let mut module_scopes: BTreeMap<String, ModuleScope> = self
            .loaded
            .iter()
            .map(|(k, v)| (k.clone(), v.scope.clone()))
            .collect();
        module_scopes.insert(module_id.clone(), scope);

        Ok(ResolvedModule {
            module_id,
            functions,
            templates,
            enums,
            bitflags,
            objects,
            module_scopes,
            imported_moving_fns: imported.moving,
            imported_extern_slots: imported.externs,
        })
    }

    fn load_module_path(&mut self, path: &[String], span: Span) -> Result<String> {
        for seg in path {
            validate_ident_segment(seg, span)?;
        }
        let pack_seg = &path[0];
        let mod_segs = &path[1..];
        let canonical_key = path.join("::");

        if self.loading_stack.len() >= MAX_IMPORT_DEPTH {
            return Err(Error::at(
                span,
                format!("module import depth exceeds maximum of {MAX_IMPORT_DEPTH}"),
            ));
        }

        if let Some(pos) = self.loading_stack.iter().position(|m| m == &canonical_key) {
            let mut cycle: Vec<&str> = self.loading_stack[pos..]
                .iter()
                .map(String::as_str)
                .collect();
            cycle.push(&canonical_key);
            return Err(Error::at(
                span,
                format!("cyclic module import detected: {}", cycle.join(" -> ")),
            ));
        }

        if self.loaded.contains_key(&canonical_key) {
            return Ok(canonical_key);
        }

        // 1. Check virtual in-memory modules first (for unit tests and virtual packs). `std` is
        // the bundled modules' alone: a virtual module never stands for one, so what the
        // compiler trusts a `std` path to name (the `std::rel` try helpers, a glob of `std`
        // binding no name a guard of `temp_bindings` watches) holds under any resolver.
        if pack_seg != "std"
            && let Some(virtual_src) = self.config.virtual_modules.get(&canonical_key)
        {
            let parsed = parse_v2_for_loading(virtual_src, false)
                .map_err(|e| e.with_context(&canonical_key))?;
            self.resolve_module(canonical_key.clone(), parsed, false)?;
            return Ok(canonical_key);
        }

        // 2. The built-in `std` modules.
        if pack_seg == "std" {
            let Some(src) = std_module_source(mod_segs) else {
                return Err(Error::at(
                    span,
                    format!(
                        "unknown built-in module '{canonical_key}' (expected one of {})",
                        STD_MODULES.map(|m| format!("'std::{m}'")).join(", ")
                    ),
                ));
            };
            // A `std` module reads only `std` (never a virtual module, step 1) and this
            // thread's modes, so its resolution is kept (`STD_MODULES_LOADED`).
            let key = (canonical_key.clone(), crate::v2::thread_modes());
            let kept = std_modules_loaded()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&key)
                .cloned();
            if let Some((uses, data)) = kept {
                // Its imports load as `resolve_module` loads them, under it on the stack.
                self.loading_stack.push(canonical_key.clone());
                for (path, span) in &uses {
                    self.load_module_path(path, *span)?;
                }
                self.loading_stack.pop();
                self.loaded.insert(canonical_key.clone(), data);
                return Ok(canonical_key);
            }
            let parsed =
                parse_v2_for_loading(src, true).map_err(|e| e.with_context(&canonical_key))?;
            let uses: Vec<(Vec<String>, Span)> = parsed
                .uses
                .iter()
                .map(|u| (u.module_path.clone(), u.span))
                .collect();
            self.resolve_module(canonical_key.clone(), parsed, false)?;
            if let Some(data) = self.loaded.get(&canonical_key) {
                std_modules_loaded()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(key, (uses, data.clone()));
            }
            return Ok(canonical_key);
        }

        // 3. Resolve pack root on disk.
        let root_canon = if self.config.pack_aliases.contains(pack_seg) {
            self.config.pack_root.as_ref().ok_or_else(|| {
                Error::at(
                    span,
                    format!(
                        "cannot resolve import '{canonical_key}' without a pack root directory"
                    ),
                )
            })?
        } else if let Some(dep_root) = self.config.dependencies.get(pack_seg) {
            dep_root
        } else {
            return Err(Error::at(
                span,
                format!(
                    "unknown pack '{pack_seg}' in 'use {canonical_key}' (not the active pack or a declared dependency)"
                ),
            ));
        };

        let file_path = resolve_module_file_in_root(root_canon, mod_segs, span)?;
        let src = read_regular_file_checked(&file_path, root_canon)?;
        let parsed =
            parse_v2_for_loading(&src, false).map_err(|e| e.with_context(file_path.display()))?;
        self.resolve_module(canonical_key.clone(), parsed, false)?;
        Ok(canonical_key)
    }
}

fn validate_ident_segment(seg: &str, span: Span) -> Result<()> {
    if seg.is_empty() || !seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Err(Error::at(
            span,
            format!("invalid module path segment '{seg}'"),
        ));
    }
    Ok(())
}

fn resolve_module_file_in_root(
    root_canon: &Path,
    mod_segs: &[String],
    span: Span,
) -> Result<PathBuf> {
    if mod_segs.is_empty() {
        return Err(Error::at(span, "module path must specify a module name"));
    }
    let mut candidates = Vec::new();
    let mut push_candidates = |segs: &[String]| {
        let last = segs.last().expect("non-empty");
        let prefix = &segs[..segs.len() - 1];

        let mut direct_file: Vec<String> = prefix.to_vec();
        direct_file.push(format!("{last}.antics"));
        candidates.push(direct_file);

        let mut direct_mod: Vec<String> = segs.to_vec();
        direct_mod.push("mod.antics".to_owned());
        candidates.push(direct_mod);

        let mut direct_obj: Vec<String> = segs.to_vec();
        direct_obj.push("object.antics".to_owned());
        candidates.push(direct_obj);

        let mut src_file: Vec<String> = vec!["src".to_owned()];
        src_file.extend(prefix.iter().cloned());
        src_file.push(format!("{last}.antics"));
        candidates.push(src_file);

        let mut src_mod: Vec<String> = vec!["src".to_owned()];
        src_mod.extend(segs.iter().cloned());
        src_mod.push("mod.antics".to_owned());
        candidates.push(src_mod);
    };

    push_candidates(mod_segs);
    let kebab_segs: Vec<String> = mod_segs.iter().map(|s| s.replace('_', "-")).collect();
    if kebab_segs != mod_segs {
        push_candidates(&kebab_segs);
    }

    let mut found = BTreeSet::new();
    for candidate in &candidates {
        if let Some(path) = try_contained_regular_file(root_canon, candidate, span)? {
            found.insert(path);
        }
    }
    match found.len() {
        0 => Err(Error::at(
            span,
            format!(
                "could not find module '{}' under pack root {}",
                mod_segs.join("::"),
                root_canon.display()
            ),
        )),
        1 => Ok(found.into_iter().next().expect("len == 1")),
        _ => Err(Error::at(
            span,
            format!(
                "ambiguous module '{}' matched multiple files under {}",
                mod_segs.join("::"),
                root_canon.display()
            ),
        )),
    }
}

fn try_contained_regular_file(
    root_canon: &Path,
    rel_parts: &[String],
    span: Span,
) -> Result<Option<PathBuf>> {
    let mut cur = root_canon.to_path_buf();
    for (idx, part) in rel_parts.iter().enumerate() {
        cur.push(part);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(Error::at(
                        span,
                        format!(
                            "refusing to follow symlink while resolving module: {}",
                            cur.display()
                        ),
                    ));
                }
                let is_last = idx + 1 == rel_parts.len();
                if is_last && !meta.file_type().is_file() {
                    return Ok(None);
                }
                if !is_last && !meta.file_type().is_dir() {
                    return Ok(None);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => {
                return Err(Error::at(
                    span,
                    format!("failed to inspect {}: {e}", cur.display()),
                ));
            }
        }
    }
    let canon = std::fs::canonicalize(&cur).map_err(|e| {
        Error::at(
            span,
            format!("failed to canonicalize {}: {e}", cur.display()),
        )
    })?;
    if !canon.starts_with(root_canon) {
        return Err(Error::at(
            span,
            format!(
                "resolved module path {} escapes pack root {}",
                canon.display(),
                root_canon.display()
            ),
        ));
    }
    Ok(Some(canon))
}

pub(crate) fn read_regular_file_checked(path: &Path, root_canon: &Path) -> Result<String> {
    use std::io::Read;

    let pre_meta = std::fs::symlink_metadata(path)
        .map_err(|e| Error::new(format!("failed to stat {}: {e}", path.display())))?;
    if pre_meta.file_type().is_symlink() || !pre_meta.file_type().is_file() {
        return Err(Error::new(format!(
            "expected regular file at {}",
            path.display()
        )));
    }
    let canon = std::fs::canonicalize(path)
        .map_err(|e| Error::new(format!("failed to resolve {}: {e}", path.display())))?;
    if !canon.starts_with(root_canon) {
        return Err(Error::new(format!(
            "file {} escapes root {}",
            canon.display(),
            root_canon.display()
        )));
    }
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(any(
        target_os = "macos",
        target_os = "ios",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        const O_NONBLOCK: i32 = 0x0004;
        opts.custom_flags(O_NONBLOCK);
    }
    #[cfg(all(
        any(target_os = "linux", target_os = "android"),
        any(
            target_arch = "x86",
            target_arch = "x86_64",
            target_arch = "arm",
            target_arch = "aarch64",
            target_arch = "riscv64"
        )
    ))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        const O_NONBLOCK: i32 = 0x0800;
        opts.custom_flags(O_NONBLOCK);
    }
    let mut file = opts
        .open(&canon)
        .map_err(|e| Error::new(format!("failed to open {}: {e}", canon.display())))?;
    let open_meta = file
        .metadata()
        .map_err(|e| Error::new(format!("failed to stat open {}: {e}", canon.display())))?;
    if !open_meta.file_type().is_file() {
        return Err(Error::new(format!(
            "expected regular file at {}",
            canon.display()
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if open_meta.dev() != pre_meta.dev() || open_meta.ino() != pre_meta.ino() {
            return Err(Error::new(format!(
                "file {} changed between validation and open",
                canon.display()
            )));
        }
    }
    let mut text = String::new();
    file.read_to_string(&mut text)
        .map_err(|e| Error::new(format!("failed to read {}: {e}", canon.display())))?;
    Ok(text)
}
