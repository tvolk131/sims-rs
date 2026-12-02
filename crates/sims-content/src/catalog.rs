use crate::pool::{ArchivePool, worker_count};
use crate::{Error, Index, Resource, Result};
use sims_formats::{
    behavior::ObjectDefinition,
    execution::global_link,
    far,
    iff::{Iff, ScanError, ScannedIff},
};
use std::collections::BTreeMap;
#[cfg(not(unix))]
use std::io::{Read, Seek, SeekFrom};
#[cfg(unix)]
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicUsize, Ordering};

/// One registered object definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Object {
    pub guid: u32,
    /// Index into [`Index::resources`] of the IFF file defining it.
    pub resource: usize,
    /// The OBJD chunk ID within that file.
    pub chunk: u16,
    /// The OBJD type: 2 is a person.
    pub kind: u16,
    /// Nonzero for each tile of a multi-tile object.
    pub master: u16,
}

/// Every object definition an install provides, and the files objects need.
#[derive(Debug, Clone)]
pub struct Catalog {
    /// The resource holding the global behaviors (`Global.iff`).
    pub global: usize,
    /// Definitions in registration order: the index's order of files, then
    /// each file's OBJD resource order.
    pub objects: Vec<Object>,
    /// The definition each GUID resolves to. Later registrations win, as in
    /// the original's lookup, so a download can replace a built-in object.
    pub by_guid: BTreeMap<u32, usize>,
    /// For each IFF resource with a GLOB link, the semi-global resource it
    /// names, or None when the link is empty.
    pub semi_globals: BTreeMap<usize, Option<usize>>,
    /// Problems that do not stop the catalog: unreadable files, bad
    /// definitions, GUIDs registered more than once, broken links.
    pub diagnostics: Vec<String>,
}

/// Per-resource extracted registration data computed independently on worker
/// threads before deterministic sequential registration.
enum ScannedResource {
    Error(String),
    Parsed {
        location: String,
        definitions: Vec<std::result::Result<(u16, ObjectDefinition), (u16, sims_formats::Error)>>,
        glob: Option<std::result::Result<Option<String>, (u16, sims_formats::Error)>>,
    },
}

const CATALOG_TAGS: [[u8; 4]; 2] = [*b"OBJD", *b"GLOB"];

fn scan_loose_iff(
    resource: &Resource,
    location: &str,
    scratch: &mut Vec<u8>,
) -> Result<ScannedIff> {
    const SINGLE_READ_THRESHOLD: u64 = 1024 * 1024;
    let io = |e| Error::io(&resource.path, e);
    let invalid = |message: String| {
        Error::io(
            &resource.path,
            std::io::Error::new(std::io::ErrorKind::InvalidData, message),
        )
    };
    // Non-blocking, and refused unless the handle is a regular file, so a FIFO
    // in a mount (e.g. Downloads) is a diagnostic instead of a hang.
    #[cfg(unix)]
    let file = crate::index::open_regular_nonblocking(&resource.path).map_err(io)?;
    #[cfg(not(unix))]
    let mut file = crate::index::open_regular_nonblocking(&resource.path).map_err(io)?;
    let len = file.metadata().map_err(io)?.len();
    if len > far::MAX_MEMBER {
        return Err(invalid(format!(
            "{} exceeds the 128 MiB resource limit",
            resource.name()
        )));
    }
    let name = resource.name();
    if len <= SINGLE_READ_THRESHOLD {
        scratch.resize(len as usize, 0);
        #[cfg(unix)]
        let res = file.read_exact_at(scratch, 0);
        #[cfg(not(unix))]
        let res = file.read_exact(scratch);
        if let Err(err) = res {
            if err.kind() == std::io::ErrorKind::UnexpectedEof {
                return Err(invalid(format!("{name} ends early")));
            }
            return Err(Error::io(&resource.path, err));
        }
        return Iff::scan_types(scratch, &CATALOG_TAGS).map_err(|e| Error::format(location, e));
    }
    let scanned = Iff::scan_types_from_reader(
        len as usize,
        |offset, buf| {
            #[cfg(unix)]
            let res = file.read_exact_at(buf, offset as u64);
            #[cfg(not(unix))]
            let res = file
                .seek(SeekFrom::Start(offset as u64))
                .and_then(|_| file.read_exact(buf));
            res.map_err(|err| {
                if err.kind() == std::io::ErrorKind::UnexpectedEof {
                    invalid(format!("{name} ends early"))
                } else {
                    Error::io(&resource.path, err)
                }
            })
        },
        &CATALOG_TAGS,
    )
    .map_err(|err| match err {
        ScanError::Io(e) => e,
        ScanError::Format(e) => Error::format(location, e),
    })?;
    if len > 0 {
        let mut tail = [0u8; 1];
        #[cfg(unix)]
        let res = file.read_exact_at(&mut tail, len - 1);
        #[cfg(not(unix))]
        let res = file
            .seek(SeekFrom::Start(len - 1))
            .and_then(|_| file.read_exact(&mut tail));
        if let Err(err) = res {
            if err.kind() == std::io::ErrorKind::UnexpectedEof {
                return Err(invalid(format!("{name} ends early")));
            }
            return Err(Error::io(&resource.path, err));
        }
    }
    Ok(scanned)
}

fn scan_iff_resource(
    index: &Index,
    number: usize,
    pool: &ArchivePool,
    scratch: &mut Vec<u8>,
) -> (usize, ScannedResource) {
    let resource = &index.resources[number];
    let location = resource.location(&index.root);
    let scanned_res = if let Some(bytes) = &resource.inline {
        if bytes.len() as u64 > far::MAX_MEMBER {
            Err(Error::io(
                &resource.path,
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("{} exceeds the 128 MiB resource limit", resource.name()),
                ),
            ))
        } else {
            Iff::scan_types(bytes, &CATALOG_TAGS).map_err(|e| Error::format(&location, e))
        }
    } else if let Some(member) = &resource.member {
        pool.scan_iff_member(&resource.path, &location, member, &CATALOG_TAGS, scratch)
    } else {
        scan_loose_iff(resource, &location, scratch)
    };
    let iff = match scanned_res {
        Ok(iff) => iff,
        Err(error) => return (number, ScannedResource::Error(error.to_string())),
    };
    let chunks = match iff.resource_order(b"OBJD") {
        Ok(chunks) => chunks,
        Err(error) => {
            return (
                number,
                ScannedResource::Error(format!("{location}: {error}")),
            );
        }
    };
    let definitions = chunks
        .into_iter()
        .map(|chunk| {
            ObjectDefinition::parse(&chunk.data)
                .map(|def| (chunk.id, def))
                .map_err(|e| (chunk.id, e))
        })
        .collect();
    let glob = iff
        .all(b"GLOB")
        .next()
        .map(|link| global_link(&link.data).map_err(|e| (link.id, e)));
    (
        number,
        ScannedResource::Parsed {
            location,
            definitions,
            glob,
        },
    )
}

impl Catalog {
    pub fn build(index: &Index) -> Result<Self> {
        Self::build_with_pool(index, &ArchivePool::new())
    }

    /// Builds the catalog using a shared [`ArchivePool`] for archive reads and
    /// parallelizing IFF reads/parses across worker threads while registering
    /// every definition and diagnostic in exact [`Index::resources`] order.
    pub fn build_with_pool(index: &Index, pool: &ArchivePool) -> Result<Self> {
        let global = index
            .resources
            .iter()
            .position(|r| r.mount == 0 && r.name_cow().eq_ignore_ascii_case("Global.iff"))
            .ok_or_else(|| Error::Missing {
                root: index.root.clone(),
                path: "GameData/Global/Global.iff".into(),
            })?;
        let iff_indices: Vec<usize> = index
            .resources
            .iter()
            .enumerate()
            .filter_map(|(number, resource)| {
                let name = resource.name_cow();
                let bytes = name.as_bytes();
                (bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".iff"))
                    .then_some(number)
            })
            .collect();
        let workers = worker_count(iff_indices.len());
        let scanned: Vec<(usize, ScannedResource)> = if workers <= 1 {
            let mut scratch = Vec::new();
            iff_indices
                .iter()
                .map(|&number| scan_iff_resource(index, number, pool, &mut scratch))
                .collect()
        } else {
            const BATCH: usize = 4;
            let next = AtomicUsize::new(0);
            let total = iff_indices.len();
            let mut out = std::thread::scope(|scope| {
                let handles: Vec<_> = (0..workers)
                    .map(|_| {
                        let next = &next;
                        let iff_indices = &iff_indices;
                        scope.spawn(move || {
                            let mut scratch = Vec::new();
                            let mut local = Vec::new();
                            loop {
                                let start = next.fetch_add(BATCH, Ordering::Relaxed);
                                if start >= total {
                                    break;
                                }
                                let end = (start + BATCH).min(total);
                                for &number in &iff_indices[start..end] {
                                    local.push(scan_iff_resource(
                                        index,
                                        number,
                                        pool,
                                        &mut scratch,
                                    ));
                                }
                            }
                            local
                        })
                    })
                    .collect();
                let mut out = Vec::with_capacity(total);
                for handle in handles {
                    out.extend(handle.join().expect("catalog worker panicked"));
                }
                out
            });
            out.sort_unstable_by_key(|(number, _)| *number);
            out
        };
        let first_by_name = index.first_iff_by_file_name();
        let mut catalog = Self {
            global,
            objects: Vec::new(),
            by_guid: BTreeMap::new(),
            semi_globals: BTreeMap::new(),
            diagnostics: Vec::new(),
        };
        for (number, entry) in scanned {
            catalog.register_scanned(index, &first_by_name, number, entry);
        }
        Ok(catalog)
    }

    /// The object a GUID resolves to.
    #[inline]
    pub fn object(&self, guid: u32) -> Option<&Object> {
        self.by_guid.get(&guid).map(|&n| &self.objects[n])
    }

    fn register_scanned(
        &mut self,
        index: &Index,
        first_by_name: &BTreeMap<String, usize>,
        resource: usize,
        entry: ScannedResource,
    ) {
        let (location, definitions, glob) = match entry {
            ScannedResource::Error(message) => {
                self.diagnostics.push(message);
                return;
            }
            ScannedResource::Parsed {
                location,
                definitions,
                glob,
            } => (location, definitions, glob),
        };
        for item in definitions {
            match item {
                Ok((chunk_id, definition)) => {
                    let number = self.objects.len();
                    self.objects.push(Object {
                        guid: definition.guid,
                        resource,
                        chunk: chunk_id,
                        kind: definition.object_type,
                        master: definition.master_id,
                    });
                    if let Some(previous) = self.by_guid.insert(definition.guid, number) {
                        let previous = &self.objects[previous];
                        self.diagnostics.push(format!(
                            "GUID 0x{:08X} in {location} OBJD #{chunk_id} replaces {} OBJD #{}",
                            definition.guid,
                            index.resources[previous.resource].location(&index.root),
                            previous.chunk,
                        ));
                    }
                }
                Err((chunk_id, error)) => self
                    .diagnostics
                    .push(format!("{location} OBJD #{chunk_id}: {error}")),
            }
        }
        // An object file links at most one semi-global file.
        let Some(glob) = glob else {
            return;
        };
        match glob {
            Ok(None) => {
                self.semi_globals.insert(resource, None);
            }
            Ok(Some(name)) => {
                let file = format!("{name}.iff");
                // The original opens `GameData/Global/<name>.iff`,
                // lowercased, and searches nowhere else (0x43bbe4..0x43bc68
                // appends the name to the folder 0x415336(0x18) that
                // 0x43af03 keeps at +0x34; 0x43e44b opens it). The index
                // mounts `GameData/Global` first, so the first file of that
                // name in load order is that one whenever it is there (and
                // no subfolder of `GameData/Global` holds the name before
                // it). A name `GameData/Global` lacks is looked for further
                // here, where the original finds nothing.
                let found = if file.contains(['\\', '/']) {
                    index.named(&file).next().map(|(target, _)| target)
                } else {
                    first_by_name.get(&file.to_ascii_lowercase()).copied()
                };
                match found {
                    Some(target) => {
                        self.semi_globals.insert(resource, Some(target));
                    }
                    None => self
                        .diagnostics
                        .push(format!("{location}: semi-global {file} not found")),
                }
            }
            Err((link_id, error)) => self
                .diagnostics
                .push(format!("{location} GLOB #{link_id}: {error}")),
        }
    }
}
