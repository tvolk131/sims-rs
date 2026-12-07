//! The install arity catalog: callee arities taken from an install's libraries, resolved
//! with the VM's own loader (see [`sims_antics::arity_catalog`] for the rules it applies).

use sims_antics::arity_catalog::{
    ArityPart, AritySource, FileArities, FileIdentity, ResolvedArities, ResourceMatch,
    bhav_arities_in_range,
};
use sims_content::{ArchivePool, Catalog, Index, Install, Resource};
use sims_formats::iff::Iff;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// An install's index and catalog, built exactly as the VM boots them, with callee
/// arities taken from libraries the VM's own loader accepts, and a side table of file
/// identities used only to find which entry a lifted file is.
pub struct InstallArityCatalog {
    pub index: Index,
    pub pool: ArchivePool,
    pub catalog: Catalog,
    /// The install root, canonicalized.
    root_canonical: Option<PathBuf>,
    /// `Global.iff` arities, or why the VM could not link with it.
    global: Result<BTreeMap<u16, usize>, String>,
    global_location: String,
    /// Callable arities of each library loaded so far, or why the VM rejects it.
    libraries: BTreeMap<usize, Result<BTreeMap<u16, usize>, String>>,
    /// Files holding the registered (GUID-winning) definition of some object: the only
    /// files whose private trees run, with that file as code owner.
    owners: BTreeSet<usize>,
    /// The mount a neighborhood's `Characters` directory would take: a resource in a
    /// mount at or above it can be shadowed by name by a `Characters` file.
    characters_mount: usize,
    /// Each index resource's file identity when its path names a regular file.
    identities: Vec<Option<FileIdentity>>,
    /// Each owner file's private trees that code outside it runs, once asked for
    /// ([`Self::external_trees`]).
    external: Option<BTreeMap<usize, BTreeSet<u16>>>,
    /// Index resources whose path could not be `stat`ed for a reason other than
    /// `NotFound`, each with its error.
    unidentified: Vec<(usize, String)>,
}

impl InstallArityCatalog {
    /// Indexes the install at `root`, builds its catalog from the whole index (as the VM
    /// does), and loads `Global.iff` arities. Errors name paths relative to the install
    /// (`<install>/...`).
    pub fn load(root: &Path) -> Result<Self, String> {
        let root_text = root.to_string_lossy().into_owned();
        let relative = |e: String| e.replace(&root_text, "<install>");
        let install = Install::detect(root).map_err(|e| relative(e.to_string()))?;
        let index = Index::build(&install).map_err(|e| relative(e.to_string()))?;
        let pool = ArchivePool::new();
        let catalog =
            Catalog::build_with_pool(&index, &pool).map_err(|e| relative(e.to_string()))?;

        // One `stat` per path. A path that is gone (`NotFound`, e.g. a broken symlink)
        // or not a regular file cannot be the regular file being lifted; any other
        // failure (e.g. no search permission) leaves a path that might be.
        let mut stat_of: BTreeMap<PathBuf, Result<Option<FileIdentity>, String>> = BTreeMap::new();
        let mut identities = Vec::with_capacity(index.resources.len());
        let mut unidentified = Vec::new();
        for (number, r) in index.resources.iter().enumerate() {
            let stat =
                stat_of
                    .entry(r.path.clone())
                    .or_insert_with(|| match std::fs::metadata(&r.path) {
                        Ok(meta) if meta.is_file() => FileIdentity::from_metadata(&meta, &r.path)
                            .map(Some)
                            .map_err(|e| e.to_string()),
                        Ok(_) => Ok(None),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                        Err(e) => Err(e.to_string()),
                    });
            match stat {
                Ok(identity) => identities.push(identity.clone()),
                Err(e) => {
                    identities.push(None);
                    unidentified.push((number, e.clone()));
                }
            }
        }

        let global_location = index.resources[catalog.global].location(&index.root);
        let global = library_arities(&index, &pool, catalog.global, true);
        let owners = catalog
            .by_guid
            .values()
            .map(|&n| catalog.objects[n].resource)
            .collect();
        let characters_mount = index.characters_mount();
        let mut libraries = BTreeMap::new();
        libraries.insert(catalog.global, global.clone());
        Ok(Self {
            root_canonical: std::fs::canonicalize(root).ok(),
            index,
            pool,
            catalog,
            global,
            global_location,
            libraries,
            owners,
            characters_mount,
            identities,
            external: None,
            unidentified,
        })
    }

    /// The nearest install root above `path`. Ancestors of the path as given are tried
    /// first, then ancestors of its canonical form.
    #[must_use]
    pub fn find_install_root(path: &Path) -> Option<PathBuf> {
        let given = std::path::absolute(path).ok();
        let canonical = std::fs::canonicalize(path).ok();
        [given, canonical].into_iter().flatten().find_map(|start| {
            start
                .ancestors()
                .skip(1)
                .find(|dir| Install::detect(dir).is_ok())
                .map(Path::to_path_buf)
        })
    }

    /// Which index resource the file read from `path` is: `identity` is that file's
    /// identity (from the handle it was read through), and `member` its FAR member
    /// `name` at byte `offset`. Only a file inside the install root (canonical paths)
    /// identified as exactly one entry, with no unidentifiable entry of the same kind
    /// that could also be it, is [`ResourceMatch::Unique`].
    #[must_use]
    pub fn resource_for(
        &self,
        path: &Path,
        identity: &FileIdentity,
        member: Option<(&str, u64)>,
    ) -> ResourceMatch {
        let inside = match (&self.root_canonical, std::fs::canonicalize(path)) {
            (Some(root), Ok(file)) => file.starts_with(root),
            _ => false,
        };
        if !inside {
            return ResourceMatch::OutsideInstall;
        }
        let same_kind = |resource: &sims_content::Resource| match (&resource.member, member) {
            (None, None) => true,
            (Some(have), Some((name, _))) => have.name.eq_ignore_ascii_case(name),
            _ => false,
        };
        let may_alias: Vec<String> = self
            .unidentified
            .iter()
            .filter(|(number, _)| same_kind(&self.index.resources[*number]))
            .map(|(number, error)| {
                format!(
                    "{} ({error})",
                    self.index.resources[*number].location(&self.index.root)
                )
            })
            .collect();
        if !may_alias.is_empty() {
            return ResourceMatch::MayAlias(may_alias);
        }
        let member_matches = |resource: &sims_content::Resource| match (&resource.member, member) {
            (None, None) => true,
            (Some(have), Some((name, offset))) => have.name == name && have.offset == offset,
            _ => false,
        };
        let matches: Vec<usize> = self
            .index
            .resources
            .iter()
            .zip(&self.identities)
            .enumerate()
            .filter(|(_, (r, id))| member_matches(r) && id.as_ref() == Some(identity))
            .map(|(n, _)| n)
            .collect();
        match matches.as_slice() {
            [] => ResourceMatch::Unindexed,
            [one] => ResourceMatch::Unique(*one),
            _ => ResourceMatch::Ambiguous(matches),
        }
    }

    /// The private trees of the file matched as `matched` that code outside it runs
    /// ([`sims_antics::v2::visibility::external_trees`], over the whole install, built once):
    /// `None` for a file that is not one index entry, or not an object file whose private
    /// trees run.
    pub fn external_trees(&mut self, matched: &ResourceMatch) -> Option<BTreeSet<u16>> {
        let ResourceMatch::Unique(resource) = *matched else {
            return None;
        };
        if !self.owners.contains(&resource) {
            return None;
        }
        if self.external.is_none() {
            let read = |r: usize| -> Option<Iff> {
                let bytes = self.index.resources[r].read_with(&self.pool).ok()?;
                Iff::parse(bytes).ok()
            };
            let global = read(self.catalog.global);
            let links: BTreeMap<usize, Option<usize>> = self
                .owners
                .iter()
                .map(|&o| (o, self.catalog.semi_globals.get(&o).copied().flatten()))
                .collect();
            let semi: BTreeMap<usize, Iff> = links
                .values()
                .flatten()
                .copied()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .filter_map(|r| read(r).map(|iff| (r, iff)))
                .collect();
            let owners: BTreeMap<usize, Iff> = links
                .keys()
                .filter_map(|&r| read(r).map(|iff| (r, iff)))
                .collect();
            let files = sims_antics::v2::visibility::InstallFiles {
                global: global.as_ref(),
                semi_globals: semi.iter().map(|(&r, iff)| (r, iff)).collect(),
                owners: owners
                    .iter()
                    .map(|(&r, iff)| (r, (iff, links.get(&r).copied().flatten())))
                    .collect(),
            };
            self.external = Some(sims_antics::v2::visibility::external_trees(&files));
        }
        Some(
            self.external
                .as_ref()
                .and_then(|e| e.get(&resource))
                .cloned()
                .unwrap_or_default(),
        )
    }

    /// Callable arities of the library at `resource`, as the VM would load it.
    fn library(&mut self, resource: usize) -> Result<BTreeMap<u16, usize>, String> {
        let is_global = resource == self.catalog.global;
        let (index, pool) = (&self.index, &self.pool);
        self.libraries
            .entry(resource)
            .or_insert_with(|| library_arities(index, pool, resource, is_global))
            .clone()
    }

    fn location(&self, resource: usize) -> String {
        self.index.resources[resource].location(&self.index.root)
    }

    /// Merged arities for the file matched to the index as `matched`, per calling tree,
    /// following the code-owner rules in the module docs. Catalog-derived arities (and
    /// the claim that private calls are local) apply only to a [`ResourceMatch::Unique`]
    /// file; anything else has no inferred role, and every range is unknown.
    pub fn resolve(&mut self, matched: ResourceMatch) -> FileArities {
        match matched {
            ResourceMatch::Unique(resource) => self.resolve_entry(resource),
            ResourceMatch::OutsideInstall => {
                FileArities::no_role("file resolves outside the install root")
            }
            ResourceMatch::Unindexed => FileArities::no_role("file not in install index"),
            ResourceMatch::Ambiguous(entries) => {
                let mut locations: Vec<String> = entries
                    .iter()
                    .map(|&r| self.index.resources[r].location(&self.index.root))
                    .collect();
                if locations.len() > 4 {
                    let more = locations.len() - 3;
                    locations.truncate(3);
                    locations.push(format!("{more} more"));
                }
                FileArities::no_role(&format!(
                    "the same file is indexed as {}",
                    locations.join(" and ")
                ))
            }
            ResourceMatch::MayAlias(paths) => {
                let mut shown = paths.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
                if paths.len() > 3 {
                    shown.push_str(&format!(" and {} more", paths.len() - 3));
                }
                FileArities::no_role(&format!(
                    "{} install index path(s) that could be this file could not be identified: {shown}",
                    paths.len()
                ))
            }
        }
    }

    /// Merged arities for the index resource `resource`, per calling tree: a callee's
    /// count is supplied only if every execution of that call in the same boot reads it.
    fn resolve_entry(&mut self, resource: usize) -> FileArities {
        // Without Global.iff the VM does not link at all (`Program::link_with_pool`).
        let global = match &self.global {
            Ok(global) => global.clone(),
            Err(why) => {
                return FileArities::unknown(&format!("the VM cannot link this install: {why}"));
            }
        };
        let is_global = resource == self.catalog.global;
        let global_location = self.global_location.clone();
        let with_global = || {
            let mut scope = ResolvedArities::unset();
            scope.set_global(&global, AritySource::Catalog(global_location.clone()));
            scope
        };

        // 256..=4095 trees run only from Global.iff, under the calling object.
        let mut global_scope = with_global();
        let why = if is_global {
            "owner-dependent: Global.iff runs under the calling object"
        } else {
            "never runs: the VM runs trees 256..=4095 only from Global.iff"
        };
        global_scope.private = ArityPart::missing(why);
        global_scope.semi_global = ArityPart::missing(why);

        // 4096..=8191 trees run only with this file as code owner, which takes a
        // registered definition here; its own GLOB link is the semi-global library.
        let mut private = with_global();
        if self.owners.contains(&resource) {
            match self.library(resource) {
                Ok(own) => private.set_private(&own, AritySource::ThisFile),
                Err(why) => private.private = ArityPart::missing(&why),
            }
            private.semi_global = match self.catalog.semi_globals.get(&resource).copied() {
                Some(Some(target)) => self.semi_global_part(target, &mut private),
                Some(None) => ArityPart::missing("GLOB link empty"),
                None => ArityPart::missing("no resolved GLOB link"),
            };
        } else {
            let why = "never runs: no registered object definition (OBJD) in this file";
            private.private = ArityPart::missing(why);
            private.semi_global = ArityPart::missing(why);
        }

        // 8192+ trees run only as the semi-global library of a registered object that
        // links here, under that object: semi-global callees are this file's, private
        // ones the caller's.
        let mut semi = with_global();
        let linked = self
            .owners
            .iter()
            .any(|owner| self.catalog.semi_globals.get(owner).copied().flatten() == Some(resource));
        if linked {
            semi.private = ArityPart::missing(
                "owner-dependent: semi-global file runs under the calling object",
            );
            match self.library(resource) {
                Ok(own) => semi.set_semi_global(
                    &own,
                    AritySource::ThisFileBecause("linked as a semi-global".to_owned()),
                ),
                Err(why) => semi.semi_global = ArityPart::missing(&why),
            }
        } else {
            let why = "never runs: no registered object links to this file as its semi-global";
            semi.private = ArityPart::missing(why);
            semi.semi_global = ArityPart::missing(why);
        }

        FileArities::from_parts(global_scope, private, semi)
    }

    /// The semi-global part an owner gets from its `GLOB` target `target`, also
    /// merging its arities into `scope`. Unknown when a neighborhood's `Characters` file
    /// of the same name could take precedence: `lift` does not know which neighborhood
    /// the VM boots with, and the VM inserts that mount before `target`'s.
    fn semi_global_part(&mut self, target: usize, scope: &mut ResolvedArities) -> ArityPart {
        let location = self.location(target);
        if self.index.resources[target].mount >= self.characters_mount {
            return ArityPart::missing(&format!(
                "a neighborhood's Characters file named {} would take precedence over {location}, \
                 and the neighborhood is not known",
                self.index.resources[target].file_name()
            ));
        }
        match self.library(target) {
            Ok(map) => {
                scope.set_semi_global(&map, AritySource::Catalog(location));
                scope.semi_global.clone()
            }
            Err(why) => ArityPart::missing(&why),
        }
    }
}

/// Callable arities (all IDs) of the library at index resource `resource`, or why the
/// VM would not load it. It must be a regular file (checked before any open, so a FIFO
/// cannot block) that the VM's own library loader accepts; a count is kept only where
/// the tree the VM keeps for an ID agrees with every chunk of that ID
/// ([`bhav_arities_in_range`]). Errors name paths relative to the install.
fn library_arities(
    index: &Index,
    pool: &ArchivePool,
    resource: usize,
    is_global: bool,
) -> Result<BTreeMap<u16, usize>, String> {
    let file: &Resource = &index.resources[resource];
    let location = file.location(&index.root);
    let relative = |e: String| e.replace(&*index.root.to_string_lossy(), "<install>");
    if !file.is_inline() {
        match std::fs::metadata(&file.path) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => return Err(format!("failed to read {location}: not a regular file")),
            Err(e) => return Err(format!("failed to read {location}: {e}")),
        }
    }
    let library = sims_vm::load_library(index, resource, is_global, pool)
        .map_err(|e| relative(format!("the VM would not load {location}: {e}")))?;
    let bytes = file
        .read_with(pool)
        .map_err(|e| relative(format!("failed to read {location}: {e}")))?;
    let iff = Iff::parse(bytes).map_err(|e| format!("failed to parse {location}: {e}"))?;
    Ok(bhav_arities_in_range(&iff, 0..=u16::MAX)
        .into_iter()
        .filter(|(id, arity)| {
            library
                .behaviors
                .get(id)
                .and_then(|bhav| bhav.frame_dimensions().ok())
                .map(|(args, _)| args)
                == Some(*arity)
        })
        .collect())
}
