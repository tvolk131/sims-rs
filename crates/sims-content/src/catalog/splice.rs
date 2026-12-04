//! Splicing a neighborhood's `Characters` files into a catalog already
//! built without them, as [`Catalog::build_with_pool`] would register them.

use super::{
    Catalog, Object, ObjectCache, Opens, ScannedResource, file_name_bytes, is_global_mount, is_iff,
    opens,
};
use crate::pool::ArchivePool;
use crate::{Index, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

/// What a catalog build recorded for [`Catalog::splice`]: the object
/// cache as the scan found it where [`Index::add_character_files`] puts a
/// neighborhood's `Characters` files, and every question asked of the
/// cache after that point.
///
/// 1.91 registers a neighborhood's people in its one object scan
/// (0x43c609), after the user objects and before `Downloads`, through the
/// same object cache (0x43b89c → 0x43e44b → 0x411b1b) as every other
/// object file. A splice that registers the `Characters` files on their own
/// must give what that scan gives, so it replays them through the cache as
/// the scan holds it there, and keeps the rest of the base catalog only
/// where nothing the files did could change it.
#[derive(Debug, Clone)]
pub struct SpliceBase {
    /// Where the `Characters` files go in the index.
    at: usize,
    /// How many resources the base index holds.
    len: usize,
    /// The base catalog, to tell it from another.
    catalog: Catalog,
    /// The cache before the file at `at` registers, and how many objects
    /// and diagnostics the catalog held then.
    held: BTreeMap<Vec<u8>, usize>,
    registered: BTreeSet<usize>,
    objects_at: usize,
    diagnostics_at: usize,
    /// Every key an object file asked the cache for from `at` on.
    queried: BTreeSet<Vec<u8>>,
    /// Every key a link asked the cache for from `at` on, with each file
    /// the link found.
    linked: BTreeMap<Vec<u8>, BTreeSet<Option<usize>>>,
    /// Every `.iff` file name, in ASCII lowercase, a link searched further
    /// for.
    searched: BTreeSet<String>,
    /// Whether any file asked for a sibling.
    siblings: bool,
    /// The files before `at` that do not read.
    unreadable: BTreeSet<usize>,
    global_files: BTreeMap<(String, String), usize>,
    /// The first `.iff` file of each name in the base index.
    first_by_name: BTreeMap<String, usize>,
}

/// What [`Catalog::build_traced`] records as it registers.
pub(super) struct Trace {
    at: usize,
    reached: Option<Reached>,
    queried: BTreeSet<Vec<u8>>,
    linked: BTreeMap<Vec<u8>, BTreeSet<Option<usize>>>,
    searched: BTreeSet<String>,
    siblings: bool,
}

/// The cache and catalog as the scan reached `at`.
struct Reached {
    held: BTreeMap<Vec<u8>, usize>,
    registered: BTreeSet<usize>,
    objects: usize,
    diagnostics: usize,
}

impl Trace {
    /// Called before the scan registers `number`, and with `usize::MAX`
    /// once it is done: takes the cache as it stands the first time the
    /// scan reaches `at`.
    pub(super) fn reach(cache: &mut ObjectCache, catalog: &Catalog, number: usize) {
        if let Some(trace) = &mut cache.trace
            && trace.reached.is_none()
            && number >= trace.at
        {
            trace.reached = Some(Reached {
                held: cache.held.clone(),
                registered: cache.registered.clone(),
                objects: catalog.objects.len(),
                diagnostics: catalog.diagnostics.len(),
            });
        }
    }

    /// An object file asks the cache for `key`.
    pub(super) fn query(&mut self, key: &[u8]) {
        if self.reached.is_some() {
            self.queried.insert(key.to_vec());
        }
    }

    /// A link asks the cache for `key`, and finds `found`.
    pub(super) fn link(&mut self, key: &[u8], found: Option<usize>) {
        if self.reached.is_some() {
            self.linked.entry(key.to_vec()).or_default().insert(found);
        }
    }

    /// A link searches further for `file`.
    pub(super) fn searched(&mut self, file: &str) {
        let name = file.rsplit(['\\', '/']).next().unwrap_or(file);
        self.searched.insert(name.to_ascii_lowercase());
    }

    /// A file asks for a sibling.
    pub(super) fn sibling(&mut self) {
        self.siblings = true;
    }
}

impl Catalog {
    /// [`Catalog::build_with_pool`], also giving what [`Catalog::splice`]
    /// needs to splice a neighborhood's `Characters` files into the catalog
    /// it builds. Recording it costs a copy of the catalog, one of the
    /// object cache where the files go, and the keys asked of the cache
    /// after it.
    pub fn build_with_splice_base(index: &Index, pool: &ArchivePool) -> Result<(Self, SpliceBase)> {
        let characters = index.characters_mount();
        let at = index
            .resources
            .iter()
            .position(|r| r.mount >= characters)
            .unwrap_or(index.resources.len());
        let trace = Trace {
            at,
            reached: None,
            queried: BTreeSet::new(),
            linked: BTreeMap::new(),
            searched: BTreeSet::new(),
            siblings: false,
        };
        let (catalog, cache, first_by_name) = Self::build_traced(index, pool, Some(trace), false)?;
        let trace = cache.trace.expect("the build keeps its trace");
        let reached = trace.reached.expect("the build reaches the end");
        let base = SpliceBase {
            at,
            len: index.resources.len(),
            catalog: catalog.clone(),
            held: reached.held,
            registered: reached.registered,
            objects_at: reached.objects,
            diagnostics_at: reached.diagnostics,
            queried: trace.queried,
            linked: trace.linked,
            searched: trace.searched,
            siblings: trace.siblings,
            unreadable: cache.unreadable.range(..at).copied().collect(),
            global_files: cache.global_files,
            first_by_name,
        };
        Ok((catalog, base))
    }

    /// The catalog of `index`, the index this catalog was built from
    /// ([`Catalog::build_with_splice_base`], which gave `base`) with a
    /// neighborhood's `Characters` files added at `inserted`
    /// ([`Index::add_character_files`]). It is the catalog
    /// [`Catalog::build_with_pool`] builds of `index`, field for field and
    /// diagnostic for diagnostic, and the flag says whether it was
    /// spliced: true when only the inserted files were read, false when
    /// the whole index had to be.
    ///
    /// The files go through the object cache as 1.91's scan holds it there
    /// (0x43c609, 0x43b89c → 0x43e44b → 0x411b1b): a file whose key the
    /// cache holds adds nothing, and a link finds a held file first, then
    /// `GameData/Global`. The rest of the base catalog is kept, shifted past
    /// the inserted files, unless they could change it, when the whole
    /// index is built instead:
    /// - an inserted file is held under a key a later base object file asks
    ///   the cache for, or a later link that found another file or none;
    /// - an inserted file has the name of a file a base link searched
    ///   further for, so the search could find it;
    /// - a base file or an inserted one opens a sibling (a `<name>.iff.iff`
    ///   file opens `<name>.iff`), which can lie on the other side of the
    ///   inserted files;
    /// - an inserted definition has the GUID of a later base definition,
    ///   which then replaces another;
    /// - an inserted file is under `GameData/Global`, `inserted` does not
    ///   start where `base` puts the files, or this catalog is not the one
    ///   built with `base`.
    pub fn splice(
        &self,
        base: &SpliceBase,
        index: &Index,
        pool: &ArchivePool,
        inserted: Range<usize>,
    ) -> Result<(Self, bool)> {
        match self.splice_inserted(base, index, pool, &inserted) {
            Some(catalog) => Ok((catalog, true)),
            None => Ok((Self::build_with_pool(index, pool)?, false)),
        }
    }

    /// [`Catalog::splice`], or None when the whole index must be built.
    fn splice_inserted(
        &self,
        base: &SpliceBase,
        index: &Index,
        pool: &ArchivePool,
        inserted: &Range<usize>,
    ) -> Option<Self> {
        let at = base.at;
        let delta = inserted.len();
        let built = &base.catalog;
        if inserted.start != at
            || index.resources.len() != base.len + delta
            || base.siblings
            || self.global >= at
            || self.global != built.global
            || self.objects != built.objects
            || self.by_guid != built.by_guid
            || self.semi_globals != built.semi_globals
            || self.diagnostics != built.diagnostics
        {
            return None;
        }
        let mut files = Vec::new();
        for number in inserted.clone() {
            let resource = &index.resources[number];
            if resource.mount == 0 || is_global_mount(index, resource.mount) {
                return None;
            }
            if is_iff(resource) {
                let name = resource.file_name_cow().to_ascii_lowercase();
                let file = file_name_bytes(resource);
                if base.searched.contains(&name)
                    || opens(&file[..file.len().saturating_sub(4)]) == Opens::Sibling
                {
                    return None;
                }
                files.push(number);
            }
        }

        let mut scratch = Vec::new();
        let scanned: BTreeMap<usize, ScannedResource> = files
            .iter()
            .map(|&number| super::scan_iff_resource(index, number, pool, &mut scratch))
            .collect();
        let mut cache = ObjectCache {
            held: base.held.clone(),
            registered: base.registered.clone(),
            unreadable: base
                .unreadable
                .iter()
                .copied()
                .chain(
                    scanned
                        .iter()
                        .filter(|(_, entry)| matches!(entry, ScannedResource::Error(_)))
                        .map(|(&number, _)| number),
                )
                .collect(),
            global_files: base.global_files.clone(),
            siblings: None,
            trace: None,
            opened: None,
        };
        let shift = |number: usize| if number >= at { number + delta } else { number };
        let mut catalog = Self {
            global: self.global,
            objects: self.objects[..base.objects_at].to_vec(),
            by_guid: BTreeMap::new(),
            semi_globals: self
                .semi_globals
                .range(..at)
                .map(|(&file, &target)| (file, target.map(shift)))
                .collect(),
            diagnostics: self.diagnostics[..base.diagnostics_at].to_vec(),
        };
        for (number, object) in catalog.objects.iter().enumerate() {
            catalog.by_guid.insert(object.guid, number);
        }

        // The first `.iff` file of a name in `index`: a base file before
        // `at`, else an inserted one, else a base file after them.
        let mut inserted_first = BTreeMap::new();
        for &number in &files {
            inserted_first
                .entry(index.resources[number].file_name_cow().to_ascii_lowercase())
                .or_insert(number);
        }
        let search = |file: &str| match base.first_by_name.get(file) {
            Some(&first) if first < at => Some(first),
            first => inserted_first
                .get(file)
                .copied()
                .or(first.map(|&first| first + delta)),
        };
        for &number in &files {
            catalog.register_scanned(index, &search, &mut cache, &scanned, number);
        }

        // The inserted files only add keys: a key held before them stays
        // held by the same base file. A later object file must not find a
        // key they add held, and a later link only the file it found
        // without them. A semi-global they hold, such as the pets'
        // CatGlobals, is the file a later link of its name opens, and holds,
        // itself.
        for (key, &holder) in &cache.held {
            if base.held.contains_key(key) {
                continue;
            }
            if base.queried.contains(key) {
                return None;
            }
            if base.linked.get(key).is_some_and(|found| {
                holder >= at || found.iter().any(|&found| found != Some(holder))
            }) {
                return None;
            }
        }
        let later = &self.objects[base.objects_at..];
        let later_guids: BTreeSet<u32> = later.iter().map(|o| o.guid).collect();
        if catalog.objects[base.objects_at..]
            .iter()
            .any(|o| later_guids.contains(&o.guid))
        {
            return None;
        }
        for object in later {
            let number = catalog.objects.len();
            catalog.by_guid.insert(object.guid, number);
            catalog.objects.push(Object {
                resource: shift(object.resource),
                ..object.clone()
            });
        }
        catalog.semi_globals.extend(
            self.semi_globals
                .range(at..)
                .map(|(&file, &target)| (shift(file), target.map(shift))),
        );
        catalog
            .diagnostics
            .extend_from_slice(&self.diagnostics[base.diagnostics_at..]);
        Some(catalog)
    }
}
