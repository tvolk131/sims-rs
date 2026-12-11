//! Linking a program from the catalog, its pool and the base cache.

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

impl Program {
    /// Loads Global.iff and, for each GUID, its object's file and that
    /// file's semi-global file.
    pub fn link(
        index: &Index,
        catalog: &Catalog,
        guids: impl IntoIterator<Item = u32>,
    ) -> Result<Self> {
        Self::link_with_pool(index, catalog, guids, &ArchivePool::new())
    }

    /// Like [`Program::link`], reusing open archive handles from `pool` and
    /// parsing libraries in parallel while preserving exact sequential error
    /// priority and deterministic `BTreeMap` layout.
    pub fn link_with_pool(
        index: &Index,
        catalog: &Catalog,
        guids: impl IntoIterator<Item = u32>,
        pool: &ArchivePool,
    ) -> Result<Self> {
        let mut semi_globals: BTreeMap<usize, Option<usize>> = BTreeMap::new();
        let mut seen = BTreeSet::new();
        let mut resources_to_load: Vec<usize> = Vec::new();
        if seen.insert(catalog.global) {
            resources_to_load.push(catalog.global);
        }
        let mut missing_guid: Option<u32> = None;
        for guid in guids {
            let Some(object) = catalog.object(guid) else {
                missing_guid = Some(guid);
                break;
            };
            if seen.insert(object.resource) {
                resources_to_load.push(object.resource);
            }
            let semi_global = catalog
                .semi_globals
                .get(&object.resource)
                .copied()
                .flatten();
            semi_globals.insert(object.resource, semi_global);
            if let Some(resource) = semi_global
                && seen.insert(resource)
            {
                resources_to_load.push(resource);
            }
        }

        let (careers_res, career_texts_res, labels_res, loaded_libs) =
            std::thread::scope(|scope| {
                let careers_handle = scope.spawn(|| careers_with_pool(index, pool));
                let texts_handle = scope.spawn(|| career_texts_end_with_pool(index, pool));
                let labels_handle = scope.spawn(|| labels_hold_no_token(&index.root));
                let libs = load_libraries(index, &resources_to_load, catalog.global, pool);
                (
                    careers_handle.join().expect("careers worker panicked"),
                    texts_handle
                        .join()
                        .expect("career_texts_end worker panicked"),
                    labels_handle
                        .join()
                        .expect("labels_hold_no_token worker panicked"),
                    libs,
                )
            });

        let careers = careers_res?;
        let career_texts_end = career_texts_res?;
        let labels_hold_no_token = labels_res?;
        let mut libraries = BTreeMap::new();
        for (resource, library) in loaded_libs {
            libraries.insert(resource, library?);
        }
        if let Some(guid) = missing_guid {
            return Err(Error::MissingDefinition(guid));
        }
        Ok(Self {
            global: catalog.global,
            libraries,
            semi_globals,
            careers,
            career_texts_end,
            labels_hold_no_token,
            zoning: BTreeMap::new(),
            animations: Animations::default(),
            people: People::default(),
            icon_frames: None,
            wardrobe: None,
            ordered_wardrobe: None,
            character_files: Default::default(),
            expansions: 0,
            characters: BTreeSet::new(),
        })
    }

    /// Like [`Program::link_with_pool`], reusing immutable install-wide
    /// libraries, careers, and text flags from `base` when `index` was formed
    /// by splicing `inserted_range` (typically neighborhood `Characters`) into
    /// the base index. Only resources inside `inserted_range` (or absent from
    /// `base.libraries`) are read and parsed.
    pub fn link_with_base_cache(
        index: &Index,
        catalog: &Catalog,
        guids: impl IntoIterator<Item = u32>,
        pool: &ArchivePool,
        base: &Program,
        inserted_range: std::ops::Range<usize>,
    ) -> Result<Self> {
        let mut semi_globals: BTreeMap<usize, Option<usize>> = BTreeMap::new();
        let mut seen = BTreeSet::new();
        let mut resources_to_load: Vec<usize> = Vec::new();
        if seen.insert(catalog.global) {
            resources_to_load.push(catalog.global);
        }
        let mut missing_guid: Option<u32> = None;
        for guid in guids {
            let Some(object) = catalog.object(guid) else {
                missing_guid = Some(guid);
                break;
            };
            if seen.insert(object.resource) {
                resources_to_load.push(object.resource);
            }
            let semi_global = catalog
                .semi_globals
                .get(&object.resource)
                .copied()
                .flatten();
            semi_globals.insert(object.resource, semi_global);
            if let Some(resource) = semi_global
                && seen.insert(resource)
            {
                resources_to_load.push(resource);
            }
        }

        let delta = inserted_range.len();
        let mut libraries = BTreeMap::new();
        let mut to_parse: Vec<usize> = Vec::new();
        for &res in &resources_to_load {
            let base_res = if res < inserted_range.start {
                Some(res)
            } else if res >= inserted_range.end {
                Some(res - delta)
            } else {
                None
            };
            if let Some(orig) = base_res
                && let Some(cached) = base.libraries.get(&orig)
            {
                libraries.insert(res, cached.clone());
            } else {
                to_parse.push(res);
            }
        }

        let parsed = load_libraries(index, &to_parse, catalog.global, pool);
        // The careers' errors come before the libraries', as in
        // `link_with_pool`.
        let inserted_changes_careers = index.resources[inserted_range.clone()].iter().any(|r| {
            let file = r.file_name();
            file.eq_ignore_ascii_case("work.iff") || file.eq_ignore_ascii_case("careers.txt")
        });
        let (careers, career_texts_end) = if inserted_changes_careers {
            (
                careers_with_pool(index, pool)?,
                career_texts_end_with_pool(index, pool)?,
            )
        } else {
            (base.careers.clone(), base.career_texts_end)
        };
        for (resource, library) in parsed {
            libraries.insert(resource, library?);
        }
        if let Some(guid) = missing_guid {
            return Err(Error::MissingDefinition(guid));
        }
        Ok(Self {
            global: catalog.global,
            libraries,
            semi_globals,
            careers,
            career_texts_end,
            labels_hold_no_token: base.labels_hold_no_token,
            zoning: BTreeMap::new(),
            animations: Animations::default(),
            people: People::default(),
            icon_frames: None,
            wardrobe: None,
            ordered_wardrobe: None,
            character_files: Default::default(),
            expansions: 0,
            characters: BTreeSet::new(),
        })
    }
}

/// Loads each library of `resources` ([`load_library_with_pool`]) and
/// returns them in that order.
fn load_libraries(
    index: &Index,
    resources: &[usize],
    global: usize,
    pool: &ArchivePool,
) -> Vec<(usize, Result<Library>)> {
    let workers = std::thread::available_parallelism()
        .map(usize::from)
        .unwrap_or(1)
        .min(8);
    map_on_threads(resources, workers, |&res| {
        (res, load_library_with_pool(index, res, res == global, pool))
    })
}

/// `items.iter().map(f).collect()`, on up to `workers` threads. Each
/// thread takes the next item no thread has taken yet, so one slow item
/// (the global library) does not hold up a fixed share of the others.
fn map_on_threads<T: Sync, R: Send>(
    items: &[T],
    workers: usize,
    f: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let workers = workers.min(items.len());
    if workers <= 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let mut mapped: Vec<(usize, R)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    std::iter::from_fn(|| {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        items.get(i).map(|item| (i, f(item)))
                    })
                    .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("program link worker panicked"))
            .collect()
    });
    mapped.sort_unstable_by_key(|&(i, _)| i);
    mapped.into_iter().map(|(_, value)| value).collect()
}

#[cfg(test)]
mod tests {
    use super::map_on_threads;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;

    /// Each item is mapped once and the results keep the items' order,
    /// even when a later item finishes first: item 0 waits until item 1
    /// is done, which only another thread can do.
    #[test]
    fn map_on_threads_keeps_order() {
        let items: Vec<u64> = (0..40).collect();
        let calls = AtomicUsize::new(0);
        let (done, first_done) = mpsc::channel();
        let first_done = std::sync::Mutex::new(first_done);
        let mapped = map_on_threads(&items, 4, |&item| {
            calls.fetch_add(1, Ordering::Relaxed);
            match item {
                0 => first_done.lock().unwrap().recv().unwrap(),
                1 => done.send(()).unwrap(),
                _ => {}
            }
            item * 3
        });
        assert_eq!(
            mapped,
            items.iter().map(|item| item * 3).collect::<Vec<_>>()
        );
        assert_eq!(calls.into_inner(), items.len());
        assert!(map_on_threads(&[] as &[u64], 4, |&item| item).is_empty());
        assert_eq!(map_on_threads(&[5u64, 6], 1, |&item| item + 1), [6, 7]);
    }
}
