use crate::file_table::{Table, key};
use crate::install::resolve;
use crate::pool::{ArchivePool, worker_count};
use crate::{Error, Install, Mount, Result};
use sims_formats::far;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// A member stored inside a FAR archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub offset: u64,
    /// The bytes the member takes in the archive, which are its contents.
    /// Its entry's two sizes are equal: a member whose sizes differ is left
    /// out (see [`far_members`]).
    pub size: u64,
}

/// Normalizes an install-relative catalog location to ASCII lowercase with `/`
/// separators so peers with differently cased filenames (e.g. `Custom.cmx` vs
/// `custom.cmx`) agree identically on catalog identity.
pub fn canonical_catalog_location(location: &str) -> String {
    location.replace('\\', "/").to_ascii_lowercase()
}

/// One file, or one FAR archive member, under a mount.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    /// Index into [`Index::mounts`].
    pub mount: usize,
    /// The file on disk (or a virtual path for in-memory character files).
    pub path: PathBuf,
    /// Set when this resource is a member of the archive at `path`.
    pub member: Option<Member>,
    /// In-memory bytes for resources loaded from a persistence store rather
    /// than disk (e.g. REDB-stored neighborhood character IFFs).
    pub(crate) inline: Option<Vec<u8>>,
}

impl Resource {
    /// Borrows [`Resource::name`] without allocating for archive members or
    /// valid UTF-8 disk paths.
    pub fn name_cow(&self) -> Cow<'_, str> {
        match &self.member {
            Some(member) => Cow::Borrowed(member.name.as_str()),
            None => self
                .path
                .file_name()
                .map(|n| n.to_string_lossy())
                .unwrap_or(Cow::Borrowed("")),
        }
    }

    /// The resource's own file name: the member name for archive members.
    pub fn name(&self) -> String {
        self.name_cow().into_owned()
    }

    /// Borrows [`Resource::file_name`] without allocating for archive members
    /// or valid UTF-8 disk paths.
    pub fn file_name_cow(&self) -> Cow<'_, str> {
        match self.name_cow() {
            Cow::Borrowed(name) => match name.rfind(['\\', '/']) {
                Some(at) => Cow::Borrowed(&name[at + 1..]),
                None => Cow::Borrowed(name),
            },
            Cow::Owned(name) => match name.rfind(['\\', '/']) {
                Some(at) => Cow::Owned(name[at + 1..].to_owned()),
                None => Cow::Owned(name),
            },
        }
    }

    /// The last component of [`Resource::name`]: an archive member's name
    /// may hold directories, separated by `\\` or `/`.
    pub fn file_name(&self) -> String {
        self.file_name_cow().into_owned()
    }

    /// A readable location: the path relative to `root`, with `/member`
    /// appended for archive members.
    pub fn location(&self, root: &Path) -> String {
        let path = self.path.strip_prefix(root).unwrap_or(&self.path);
        let path = path.to_string_lossy().replace('\\', "/");
        match &self.member {
            Some(member) => format!("{path}/{}", member.name),
            None => path,
        }
    }

    /// Collision-free catalog key relative to `root`. Identical to
    /// [`Self::location`] for all valid UTF-8 paths; when the on-disk path
    /// contains non-UTF-8 OS bytes, encodes them injectively so distinct
    /// non-UTF-8 directories never collide in catalog lookup maps.
    pub(crate) fn catalog_key(&self, root: &Path) -> String {
        let rel = self.path.strip_prefix(root).unwrap_or(&self.path);
        let path = match rel.to_str() {
            Some(utf8) => utf8.replace('\\', "/"),
            None => {
                use std::fmt::Write;
                let bytes = rel.as_os_str().as_encoded_bytes();
                let mut out = String::with_capacity(bytes.len() * 3 + 5);
                out.push_str("raw://");
                for &b in bytes {
                    let _ = write!(out, "{b:02x}");
                }
                out
            }
        };
        match &self.member {
            Some(member) if member.name.contains('\u{FFFD}') => {
                format!("{path}/{}@{}", member.name, member.offset)
            }
            Some(member) => format!("{path}/{}", member.name),
            None => path,
        }
    }

    /// Case- and separator-canonical install-relative location (ASCII
    /// lowercase, `/` separators), suitable for deterministic co-op hashing,
    /// persistence, and cross-case install lookup.
    pub fn canonical_location(&self, root: &Path) -> String {
        canonical_catalog_location(&self.location(root))
    }

    /// Whether this resource's bytes are held in memory rather than read from a
    /// path on disk (for example, neighborhood character files loaded from a
    /// persistence store).
    #[must_use]
    pub fn is_inline(&self) -> bool {
        self.inline.is_some()
    }

    /// Reads the resource. A resource larger than [`far::MAX_MEMBER`] and a
    /// member that no longer lies inside
    /// its archive (the file changed since it was indexed) fail.
    pub fn read(&self) -> Result<Vec<u8>> {
        let io = |e| Error::io(&self.path, e);
        let invalid = |message: String| {
            Error::io(
                &self.path,
                std::io::Error::new(std::io::ErrorKind::InvalidData, message),
            )
        };
        if let Some(bytes) = &self.inline {
            if bytes.len() as u64 > far::MAX_MEMBER {
                return Err(invalid(format!(
                    "{} exceeds the 128 MiB resource limit",
                    self.name()
                )));
            }
            return Ok(bytes.clone());
        }
        let mut file = open_regular_nonblocking(&self.path).map_err(io)?;
        let len = file.metadata().map_err(io)?.len();
        let (offset, size) = match &self.member {
            None => (0, len),
            Some(member) => {
                if member
                    .offset
                    .checked_add(member.size)
                    .is_none_or(|end| end > len)
                {
                    return Err(invalid(format!("FAR member {} outside file", member.name)));
                }
                (member.offset, member.size)
            }
        };
        if size > far::MAX_MEMBER {
            return Err(invalid(format!(
                "{} exceeds the 128 MiB resource limit",
                self.name()
            )));
        }
        file.seek(SeekFrom::Start(offset)).map_err(io)?;
        let mut bytes = Vec::with_capacity(size as usize);
        file.take(size).read_to_end(&mut bytes).map_err(io)?;
        if bytes.len() as u64 != size {
            return Err(invalid(format!("{} ends early", self.name())));
        }
        Ok(bytes)
    }

    /// Reads the resource using `pool` to reuse open FAR archive file handles.
    pub fn read_with(&self, pool: &ArchivePool) -> Result<Vec<u8>> {
        if self.inline.is_some() {
            return self.read();
        }
        match &self.member {
            Some(member) => pool.read_member(&self.path, member),
            None => self.read(),
        }
    }

    /// Reads at most `max_len` leading bytes of the resource using `pool`,
    /// still performing full size and bounds checks for archive members.
    pub fn read_head_with(&self, pool: &ArchivePool, max_len: usize) -> Result<Vec<u8>> {
        if let Some(bytes) = &self.inline {
            if bytes.len() as u64 > far::MAX_MEMBER {
                return Err(Error::io(
                    &self.path,
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("{} exceeds the 128 MiB resource limit", self.name()),
                    ),
                ));
            }
            let take = bytes.len().min(max_len);
            return Ok(bytes[..take].to_vec());
        }
        match &self.member {
            Some(member) => pool.read_member_head(&self.path, member, max_len),
            None => {
                let io = |e| Error::io(&self.path, e);
                let invalid = |message: String| {
                    Error::io(
                        &self.path,
                        std::io::Error::new(std::io::ErrorKind::InvalidData, message),
                    )
                };
                let file = open_regular_nonblocking(&self.path).map_err(io)?;
                let len = file.metadata().map_err(io)?.len();
                if len > far::MAX_MEMBER {
                    return Err(invalid(format!(
                        "{} exceeds the 128 MiB resource limit",
                        self.name()
                    )));
                }
                let to_read = len.min(max_len as u64);
                let mut bytes = Vec::with_capacity(to_read as usize);
                file.take(to_read).read_to_end(&mut bytes).map_err(io)?;
                if bytes.len() as u64 != to_read {
                    return Err(invalid(format!("{} ends early", self.name())));
                }
                Ok(bytes)
            }
        }
    }
}

/// Every file and archive member under an install's mounts, in load order.
#[derive(Debug, Clone)]
pub struct Index {
    /// The install root the resources were found under.
    pub root: PathBuf,
    pub mounts: Vec<Mount>,
    pub resources: Vec<Resource>,
    /// Problems that do not stop indexing, such as an unreadable archive.
    pub diagnostics: Vec<String>,
}

/// A directory's listing ([`Index::listing`]): each entry's key-form name
/// and resource, and the reasons any entries were skipped.
pub(crate) type Listing = (Vec<(Vec<u8>, Resource)>, Vec<String>);

impl Index {
    /// The name of the mount [`Index::add_characters`] adds.
    pub const CHARACTERS: &'static str = "Characters";

    /// Lists the install's mounts in the order the original scans them for
    /// objects.
    ///
    /// Within a directory, entries come in the order of the original's file
    /// table (see `file_table`): by the hash of each name, not by name. A
    /// subdirectory is searched where its own name falls in that order, and
    /// an archive's members are entries of the directory the archive is in.
    /// A mount that does not exist contributes nothing.
    pub fn build(install: &Install) -> Result<Self> {
        let mounts = install.mounts();
        type MountScan = Result<Option<(Vec<Resource>, Vec<String>)>>;
        let scan_one = |(number, mount): (usize, &Mount)| -> MountScan {
            let Some(path) = resolve(&install.root, &mount.path)? else {
                return Ok(None);
            };
            if !path.is_dir() {
                return Ok(None);
            }
            Self::scan_mount(number, &path, mount.recursive).map(Some)
        };
        let indexed_mounts: Vec<(usize, &Mount)> = mounts.iter().enumerate().collect();
        let workers = worker_count(indexed_mounts.len());
        let per_mount: Vec<MountScan> = if workers <= 1 {
            indexed_mounts.into_iter().map(scan_one).collect()
        } else {
            let chunk_size = indexed_mounts.len().div_ceil(workers);
            std::thread::scope(|scope| {
                let handles: Vec<_> = indexed_mounts
                    .chunks(chunk_size)
                    .map(|chunk| {
                        scope.spawn(move || chunk.iter().copied().map(scan_one).collect::<Vec<_>>())
                    })
                    .collect();
                let mut out = Vec::with_capacity(indexed_mounts.len());
                for handle in handles {
                    out.extend(handle.join().expect("index mount worker panicked"));
                }
                out
            })
        };
        let mut index = Self {
            root: install.root.clone(),
            mounts,
            resources: Vec::new(),
            diagnostics: Vec::new(),
        };
        for batch in per_mount {
            if let Some((resources, diagnostics)) = batch? {
                index.resources.extend(resources);
                index.diagnostics.extend(diagnostics);
            }
        }
        Ok(index)
    }

    fn scan_mount(
        mount: usize,
        directory: &Path,
        recursive: bool,
    ) -> Result<(Vec<Resource>, Vec<String>)> {
        let mut files = MountedFiles::default();
        files.scan(&[], directory, recursive, sorted_entries)?;
        let mut resources = Vec::new();
        Self::list(&mut resources, mount, &files.directories, &[]);
        Ok((resources, files.diagnostics))
    }

    /// Maps each lowercased resource [`Resource::file_name`] to the first
    /// matching index in [`Index::resources`], matching `index.named(name).next()`
    /// for unqualified file names in O(log N).
    pub fn first_by_file_name(&self) -> BTreeMap<String, usize> {
        self.first_by_file_name_matching(self.resources.len(), |_| true)
    }

    /// Same as [`Index::first_by_file_name`], restricted to `.iff` resources
    /// (used by [`crate::Catalog`] where every `GLOB` lookup ends in `.iff`).
    pub(crate) fn first_iff_by_file_name(&self) -> BTreeMap<String, usize> {
        self.first_by_file_name_matching(self.resources.len() / 16, |name| {
            let bytes = name.as_bytes();
            bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".iff")
        })
    }

    fn first_by_file_name_matching(
        &self,
        expected: usize,
        mut include: impl FnMut(&str) -> bool,
    ) -> BTreeMap<String, usize> {
        let mut arena = Vec::with_capacity(expected.saturating_mul(20));
        let mut spans: Vec<(usize, usize, usize)> = Vec::with_capacity(expected);
        for (i, resource) in self.resources.iter().enumerate() {
            let raw = resource.file_name_cow();
            if !include(&raw) {
                continue;
            }
            let start = arena.len();
            arena.extend_from_slice(raw.as_bytes());
            arena[start..].make_ascii_lowercase();
            spans.push((start, arena.len(), i));
        }
        spans.sort_unstable_by(|a, b| {
            arena[a.0..a.1]
                .cmp(&arena[b.0..b.1])
                .then_with(|| a.2.cmp(&b.2))
        });
        spans.dedup_by(|a, b| arena[a.0..a.1] == arena[b.0..b.1]);
        spans
            .into_iter()
            .map(|(start, end, i)| {
                let key = std::str::from_utf8(&arena[start..end])
                    .expect("UTF-8 file name remains valid UTF-8 after ASCII lowercasing")
                    .to_owned();
                (key, i)
            })
            .collect()
    }

    /// The mount number a neighborhood's `Characters` directory takes when it is
    /// added ([`Index::add_characters`]): right after the user objects. Every resource
    /// of a mount below it comes before every `Characters` resource in load order.
    #[must_use]
    pub fn characters_mount(&self) -> usize {
        self.mounts
            .iter()
            .position(|m| m.path == Install::USER_OBJECTS)
            .map_or(self.mounts.len(), |n| n + 1)
    }

    /// Adds a neighborhood's `Characters` directory as a mount named
    /// `Characters`. The original scans the neighborhood's people after the
    /// user objects and before Downloads (0x43c609), so the mount and its
    /// resources go there, not at the end.
    pub fn add_characters(&mut self, path: &Path) -> Result<()> {
        let number = self.characters_mount();
        self.mounts.insert(
            number,
            Mount {
                path: Self::CHARACTERS.to_owned(),
                recursive: true,
            },
        );
        let at = self
            .resources
            .iter()
            .position(|r| r.mount >= number)
            .unwrap_or(self.resources.len());
        let later = self.resources.split_off(at);
        if path.is_dir() {
            self.walk(number, path, true)?;
        }
        self.resources.extend(later.into_iter().map(|mut r| {
            r.mount += 1;
            r
        }));
        Ok(())
    }

    /// Adds a neighborhood's `Characters` files from in-memory bytes (such as
    /// those imported into a REDB store) as a mount named `Characters`, in the
    /// exact same mount position, recursive directory / FAR archive traversal,
    /// case-folded ordering, Windows-1252 key encoding, and file-table hash
    /// order as [`Index::add_characters`].
    pub fn add_character_files(&mut self, files: &BTreeMap<String, Vec<u8>>) -> Result<()> {
        let number = self.characters_mount();
        self.mounts.insert(
            number,
            Mount {
                path: Self::CHARACTERS.to_owned(),
                recursive: true,
            },
        );
        let at = self
            .resources
            .iter()
            .position(|r| r.mount >= number)
            .unwrap_or(self.resources.len());
        let later = self.resources.split_off(at);

        // Rebuild the exact directory hierarchy from `/`-separated keys so
        // subdirectories, `.far` archives, case-folded ordering, and
        // Windows-1252 file-table hashing match `MountedFiles::scan`.
        #[derive(Default)]
        struct InlineNode<'a> {
            subdirs: BTreeMap<&'a str, InlineNode<'a>>,
            files: BTreeMap<&'a str, &'a [u8]>,
        }
        let mut root_node = InlineNode::default();
        for (rel_path, bytes) in files {
            let is_dir = rel_path.ends_with('/') || rel_path.ends_with('\\');
            let parts: Vec<&str> = rel_path
                .split(['/', '\\'])
                .filter(|s| !s.is_empty())
                .collect();
            if is_dir {
                let mut node = &mut root_node;
                for &dir in &parts {
                    node = node.subdirs.entry(dir).or_default();
                }
                continue;
            }
            let Some((&file_name, dirs)) = parts.split_last() else {
                continue;
            };
            let mut node = &mut root_node;
            for &dir in dirs {
                node = node.subdirs.entry(dir).or_default();
            }
            node.files.insert(file_name, bytes.as_slice());
        }

        fn scan_inline<'a>(
            directories: &mut Directories,
            diagnostics: &mut Vec<String>,
            at: &[u8],
            virtual_dir: &Path,
            node: &'a InlineNode<'a>,
        ) {
            directories.entry(at.to_vec()).or_default();
            enum Kind<'a> {
                Dir(&'a InlineNode<'a>),
                File(&'a [u8]),
            }
            let mut items: Vec<(&str, Kind<'a>)> = Vec::new();
            for (&name, sub) in &node.subdirs {
                items.push((name, Kind::Dir(sub)));
            }
            for (&name, &bytes) in &node.files {
                items.push((name, Kind::File(bytes)));
            }
            // Match `sorted_entries`: ASCII upper-case, then raw bytes.
            items.sort_by_cached_key(|&(name, _)| {
                let raw = name.as_bytes();
                (raw.to_ascii_uppercase(), raw.to_vec())
            });
            for (entry_name, kind) in items {
                let name = key(&disk_name(std::ffi::OsStr::new(entry_name)));
                let path = virtual_dir.join(entry_name);
                let here = directories.get_mut(at).expect("inserted above");
                match kind {
                    Kind::Dir(sub) => {
                        here.put(name.clone(), Entry::Directory);
                        let child = [at, &name, b"\\"].concat();
                        scan_inline(directories, diagnostics, &child, &path, sub);
                    }
                    Kind::File(bytes) if name.ends_with(b"far") => {
                        here.add(name, Entry::Archive);
                        match archive_members_from_bytes(&path, bytes) {
                            Ok((members, skipped)) => {
                                diagnostics.extend(skipped);
                                mount_inline_archive(directories, at, &path, bytes, members);
                            }
                            Err(error) => diagnostics.push(error.to_string()),
                        }
                    }
                    Kind::File(bytes) => {
                        here.put(name, Entry::InlineFile(path, bytes.to_vec()));
                    }
                }
            }
        }

        let mut directories = Directories::new();
        let mut diagnostics = Vec::new();
        scan_inline(
            &mut directories,
            &mut diagnostics,
            &[],
            Path::new(Self::CHARACTERS),
            &root_node,
        );
        Self::list(&mut self.resources, number, &directories, &[]);
        self.diagnostics.extend(diagnostics);

        self.resources.extend(later.into_iter().map(|mut r| {
            r.mount += 1;
            r
        }));
        Ok(())
    }

    /// Resources whose name matches, ignoring ASCII case, in load order,
    /// with their positions in [`Index::resources`]. A name without a
    /// directory matches a resource's file name, the last component of its
    /// name, so `SofaGlobals.iff` finds the member `sub\SofaGlobals.iff`.
    /// A name with a directory (`\` or `/`) matches the whole
    /// [`Resource::name`], as before.
    pub fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = (usize, &'a Resource)> {
        let qualified = name.contains(['\\', '/']);
        self.resources.iter().enumerate().filter(move |(_, r)| {
            if qualified {
                r.name_cow().eq_ignore_ascii_case(name)
            } else {
                r.file_name_cow().eq_ignore_ascii_case(name)
            }
        })
    }

    /// The files and archive members in one directory of a mount and every
    /// directory below it, in the order the original's file table walks
    /// them (0x4125a2): a subdirectory is gone into where its name falls
    /// (0x412699), as the pattern catalogs' scan asks for every directory
    /// (0x412863, set at 0x4a06e9). Each comes with its file name in key
    /// form. `directory` is the mount's directory on disk, which is
    /// scanned recursively, as the original mounts it, and `at` the
    /// directory's key below it (empty, or ending in `\`).
    pub(crate) fn listing(directory: &Path, at: &[u8]) -> Result<Listing> {
        let mut files = MountedFiles::default();
        files.scan(&[], directory, true, sorted_entries)?;
        let mut listed = Vec::new();
        Self::list_all(&files.directories, at, &mut listed);
        Ok((listed, files.diagnostics))
    }

    /// [`Index::listing`]'s walk of one directory.
    fn list_all(directories: &Directories, at: &[u8], listed: &mut Vec<(Vec<u8>, Resource)>) {
        let Some(here) = directories.get(at) else {
            return;
        };
        for name in here.table().iter() {
            let resource = |path: &PathBuf, member: Option<&Member>| Resource {
                mount: 0,
                path: path.clone(),
                member: member.cloned(),
                inline: None,
            };
            match here.entries.get(name) {
                Some(Entry::File(path)) => listed.push((name.to_vec(), resource(path, None))),
                Some(Entry::Member(path, member)) => {
                    listed.push((name.to_vec(), resource(path, Some(member))))
                }
                Some(Entry::InlineFile(path, bytes)) => listed.push((
                    name.to_vec(),
                    Resource {
                        mount: 0,
                        path: path.clone(),
                        member: None,
                        inline: Some(bytes.clone()),
                    },
                )),
                Some(Entry::InlineMember(path, member, bytes)) => listed.push((
                    name.to_vec(),
                    Resource {
                        mount: 0,
                        path: path.clone(),
                        member: Some(member.clone()),
                        inline: Some(bytes.clone()),
                    },
                )),
                Some(Entry::Directory) => {
                    Self::list_all(directories, &[at, name, b"\\"].concat(), listed)
                }
                Some(Entry::Archive) | None => {}
            }
        }
    }

    /// Lists one mount: gathers its directories, then walks them.
    fn walk(&mut self, mount: usize, directory: &Path, recursive: bool) -> Result<()> {
        let mut files = MountedFiles::default();
        files.scan(&[], directory, recursive, sorted_entries)?;
        Self::list(&mut self.resources, mount, &files.directories, &[]);
        self.diagnostics.extend(files.diagnostics);
        Ok(())
    }

    /// Lists a directory in the order the object scan walks its table
    /// (0x5ba9bd), going into each subdirectory where its name falls.
    fn list(resources: &mut Vec<Resource>, mount: usize, directories: &Directories, at: &[u8]) {
        let Some(directory) = directories.get(at) else {
            // A subdirectory of a mount that is not searched recursively.
            return;
        };
        for name in directory.table().iter() {
            match directory.entries.get(name) {
                // The object scan skips directories named `*.dir` (0x43a436).
                Some(Entry::Directory) => {
                    if !name.ends_with(b".dir") {
                        Self::list(resources, mount, directories, &[at, name, b"\\"].concat());
                    }
                }
                Some(Entry::File(path)) => resources.push(Resource {
                    mount,
                    path: path.clone(),
                    member: None,
                    inline: None,
                }),
                Some(Entry::Member(path, member)) => resources.push(Resource {
                    mount,
                    path: path.clone(),
                    member: Some(member.clone()),
                    inline: None,
                }),
                Some(Entry::InlineFile(path, bytes)) => resources.push(Resource {
                    mount,
                    path: path.clone(),
                    member: None,
                    inline: Some(bytes.clone()),
                }),
                Some(Entry::InlineMember(path, member, bytes)) => resources.push(Resource {
                    mount,
                    path: path.clone(),
                    member: Some(member.clone()),
                    inline: Some(bytes.clone()),
                }),
                // An archive file itself.
                Some(Entry::Archive) | None => {}
            }
        }
    }

    /// Like [`Index::list`], also carrying each resource's exact mounted
    /// directory key (`at`, ending in `\`) so non-UTF-8 directory names keep
    /// their exact mounted identity without lossy string conversion.
    fn list_with_dir_keys(
        resources: &mut Vec<(Vec<u8>, Resource)>,
        mount: usize,
        directories: &Directories,
        at: &[u8],
    ) {
        let Some(directory) = directories.get(at) else {
            return;
        };
        for name in directory.table().iter() {
            match directory.entries.get(name) {
                Some(Entry::Directory) => {
                    if !name.ends_with(b".dir") {
                        Self::list_with_dir_keys(
                            resources,
                            mount,
                            directories,
                            &[at, name, b"\\"].concat(),
                        );
                    }
                }
                Some(Entry::File(path)) => resources.push((
                    at.to_vec(),
                    Resource {
                        mount,
                        path: path.clone(),
                        member: None,
                        inline: None,
                    },
                )),
                Some(Entry::Member(path, member)) => resources.push((
                    at.to_vec(),
                    Resource {
                        mount,
                        path: path.clone(),
                        member: Some(member.clone()),
                        inline: None,
                    },
                )),
                Some(Entry::InlineFile(path, bytes)) => resources.push((
                    at.to_vec(),
                    Resource {
                        mount,
                        path: path.clone(),
                        member: None,
                        inline: Some(bytes.clone()),
                    },
                )),
                Some(Entry::InlineMember(path, member, bytes)) => resources.push((
                    at.to_vec(),
                    Resource {
                        mount,
                        path: path.clone(),
                        member: Some(member.clone()),
                        inline: Some(bytes.clone()),
                    },
                )),
                Some(Entry::Archive) | None => {}
            }
        }
    }
}

/// Directory tables shared by the startup mounts and the later avatar paths.
#[derive(Default)]
pub(crate) struct MountedFiles {
    directories: Directories,
    diagnostics: Vec<String>,
    strict: bool,
}

impl MountedFiles {
    pub(crate) fn new(strict: bool) -> Self {
        Self {
            directories: Directories::new(),
            diagnostics: Vec::new(),
            strict,
        }
    }

    pub(crate) fn is_strict(&self) -> bool {
        self.strict
    }

    pub(crate) fn mount_key(&self, path: &str) -> Result<Vec<u8>> {
        mount_key(path, self.strict)
    }

    /// Register a root-relative path once, preserving any existing virtual
    /// directory supplied by an earlier FAR mount (0x5ba5d8, 0x5b9dbc).
    /// When `strict_archives` is false, unreadable FAR archives are recorded in
    /// `diagnostics` and skipped so the directory scan continues (`0x5ba8d6`),
    /// and non-Windows-1252 filenames are sorted leniently instead of aborting.
    pub(crate) fn register(
        &mut self,
        root: &Path,
        path: &str,
        recursive: bool,
        strict_archives: bool,
    ) -> Result<()> {
        let at = mount_key(path, strict_archives)?;
        if !self.directories.contains_key(&at)
            && let Some(directory) = resolve(root, path)?
            && crate::install::is_directory(&directory)?
        {
            let entries = if strict_archives {
                ntfs_entries
            } else {
                ntfs_entries_lenient
            };
            self.scan(&at, &directory, recursive, entries)?;
            if strict_archives && let Some(reason) = self.diagnostics.first() {
                return Err(Error::Unsupported(format!(
                    "0x5b9dbc wardrobe FAR mount: {reason}"
                )));
            }
        }
        Ok(())
    }

    pub(crate) fn exists(&self, root: &Path, path: &str) -> Result<bool> {
        if let Some((parent, name)) = path.rsplit_once('/') {
            let at = mount_key(parent, self.strict)?;
            let name = key(&disk_name(name.as_ref()));
            if self
                .directories
                .get(&at)
                .is_some_and(|dir| dir.entries.contains_key(&name))
            {
                return Ok(true);
            }
        }
        Ok(resolve(root, path)?.is_some())
    }

    /// Whether a folder is mounted under the exact key `dir_key`.
    pub(crate) fn has_directory(&self, dir_key: &[u8]) -> bool {
        self.directories.contains_key(dir_key)
    }

    pub(crate) fn entry_exists_in_key(&self, dir_key: &[u8], name: &[u8]) -> bool {
        let name = key(name);
        self.directories
            .get(dir_key)
            .is_some_and(|dir| dir.entries.contains_key(&name))
    }

    /// One directory by exact mounted key, in its file-map order.
    pub(crate) fn files_by_key(&self, dir_key: &[u8]) -> Vec<(Vec<u8>, Resource)> {
        let Some(dir) = self.directories.get(dir_key) else {
            return Vec::new();
        };
        dir.table()
            .iter()
            .filter_map(|name| {
                let (path, member, inline) = match &dir.entries[name] {
                    Entry::File(path) => (path.clone(), None, None),
                    Entry::Member(path, member) => (path.clone(), Some(member.clone()), None),
                    Entry::InlineFile(path, bytes) => (path.clone(), None, Some(bytes.clone())),
                    Entry::InlineMember(path, member, bytes) => {
                        (path.clone(), Some(member.clone()), Some(bytes.clone()))
                    }
                    Entry::Directory | Entry::Archive => return None,
                };
                Some((
                    name.to_vec(),
                    Resource {
                        mount: 0,
                        path,
                        member,
                        inline,
                    },
                ))
            })
            .collect()
    }

    pub(crate) fn objects_with_dir_keys(&self, path: &str) -> Result<Vec<(Vec<u8>, Resource)>> {
        let mut resources = Vec::new();
        Index::list_with_dir_keys(
            &mut resources,
            0,
            &self.directories,
            &mount_key(path, self.strict)?,
        );
        Ok(resources)
    }

    /// Looks up `relative` (raw Windows-1252 bytes) under mounted `dir_key`,
    /// matching how `0x5a3810` opens an `.ndx` entry's `dir + catalog.bcf`
    /// through the virtual file system (`0x5b8f64` → `0x5b94ae`).
    pub(crate) fn lookup_by_key(&self, dir_key: &[u8], relative: &[u8]) -> Option<Resource> {
        let rel = key(relative);
        let mut rel = rel.as_slice();
        while let Some(rest) = rel.strip_prefix(b"\\") {
            rel = rest;
        }
        let full = [dir_key, rel].concat();
        let split = full.iter().rposition(|&b| b == b'\\').map_or(0, |n| n + 1);
        let (target_dir, name) = full.split_at(split);
        let entry = self
            .directories
            .get(target_dir)
            .and_then(|dir| dir.entries.get(name))?;
        match entry {
            Entry::File(path) => Some(Resource {
                mount: 0,
                path: path.clone(),
                member: None,
                inline: None,
            }),
            Entry::Member(path, member) => Some(Resource {
                mount: 0,
                path: path.clone(),
                member: Some(member.clone()),
                inline: None,
            }),
            Entry::InlineFile(path, bytes) => Some(Resource {
                mount: 0,
                path: path.clone(),
                member: None,
                inline: Some(bytes.clone()),
            }),
            Entry::InlineMember(path, member, bytes) => Some(Resource {
                mount: 0,
                path: path.clone(),
                member: Some(member.clone()),
                inline: Some(bytes.clone()),
            }),
            Entry::Directory | Entry::Archive => None,
        }
    }

    /// Gathers entries the way the original's directory scan does
    /// (0x5ba5d8): each entry the file system lists goes into its
    /// directory, a subdirectory is scanned as soon as it is reached, and
    /// so is an archive. `at` is the directory's key: its path below the
    /// mount, in key form, ending in `\`.
    fn scan(
        &mut self,
        at: &[u8],
        directory: &Path,
        recursive: bool,
        entries: fn(&Path) -> Result<Vec<PathBuf>>,
    ) -> Result<()> {
        self.directories.entry(at.to_vec()).or_default();
        for path in entries(directory)? {
            let name = key(&disk_name(path.file_name().unwrap_or_default()));
            let here = self.directories.get_mut(at).expect("inserted above");
            if path.is_dir() {
                // A file or directory on disk replaces an archive member of
                // the same name, keeping the member's place in the order.
                here.put(name.clone(), Entry::Directory);
                if recursive {
                    let child = [at, &name, b"\\"].concat();
                    self.scan(&child, &path, true, entries)?;
                }
            } else if name.ends_with(b"far") {
                // The original tests the last three letters, with no dot.
                here.add(name, Entry::Archive);
                match archive_members(&path) {
                    Ok((members, skipped)) => {
                        self.diagnostics.extend(skipped);
                        mount_archive(&mut self.directories, at, &path, members);
                    }
                    // An unreadable archive is skipped, so one bad download
                    // does not stop the game loading.
                    Err(error) => self.diagnostics.push(error.to_string()),
                }
            } else {
                here.put(name, Entry::File(path));
            }
        }
        Ok(())
    }
}

fn mount_key(path: &str, strict: bool) -> Result<Vec<u8>> {
    let name = match far::encode_name(path) {
        Some(encoded) => encoded,
        None if !strict => path
            .split(['/', '\\'])
            .map(|part| disk_name(std::ffi::OsStr::new(part)))
            .collect::<Vec<_>>()
            .join(&b'\\'),
        None => {
            return Err(Error::Unsupported(format!(
                "0x5b96c8 mount path is outside Windows-1252: {path}"
            )));
        }
    };
    let mut at = key(&name);
    at.push(b'\\');
    Ok(at)
}

/// Replay the startup's NTFS upcase ordering for Windows-1252 filenames.
/// The output is insertion order. Callers enumerate the resulting tables.
fn ntfs_entries(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = sorted_entries(directory)?;
    for path in &paths {
        let name = path.file_name().and_then(std::ffi::OsStr::to_str);
        if name.and_then(far::encode_name).is_none() {
            return Err(Error::Unsupported(format!(
                "0x5ba5d8 filename is outside Windows-1252: {}",
                path.display()
            )));
        }
    }
    paths.sort_by_cached_key(|path| {
        path.file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .chars()
            .map(|ch| {
                let mut upper = ch.to_uppercase();
                let first = upper.next().unwrap();
                if upper.next().is_some() {
                    ch as u16
                } else {
                    first as u16
                }
            })
            .collect::<Vec<_>>()
    });
    Ok(paths)
}

/// Like [`ntfs_entries`], preserving identical NTFS upcase ordering on every
/// Windows-1252 filename while tolerating Unicode or non-UTF-8 custom content
/// filenames without aborting startup.
fn ntfs_entries_lenient(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = sorted_entries(directory)?;
    paths.sort_by_cached_key(|path| {
        let raw = path.file_name().unwrap_or_default();
        if let Some(text) = raw.to_str() {
            let folded = text
                .chars()
                .map(|ch| {
                    let mut upper = ch.to_uppercase();
                    let first = upper.next().unwrap_or(ch);
                    if upper.next().is_some() {
                        ch as u32
                    } else {
                        first as u32
                    }
                })
                .collect::<Vec<_>>();
            (0u8, folded, Vec::new())
        } else {
            let bytes = raw.as_encoded_bytes();
            (1u8, Vec::new(), bytes.to_ascii_uppercase())
        }
    });
    Ok(paths)
}

/// Every directory of one mount, by key: its path below the mount in key
/// form, ending in `\`. The mount itself has the empty key.
type Directories = BTreeMap<Vec<u8>, Directory>;

#[derive(Default)]
struct Directory {
    /// Names in the order they were first added.
    order: Vec<Vec<u8>>,
    entries: BTreeMap<Vec<u8>, Entry>,
}

impl Directory {
    /// Adds an entry unless the name is taken. Returns whether it was added.
    fn add(&mut self, name: Vec<u8>, entry: Entry) -> bool {
        if self.entries.contains_key(&name) {
            return false;
        }
        self.order.push(name.clone());
        self.entries.insert(name, entry);
        true
    }

    /// Adds an entry, or replaces the one of that name where it stands.
    fn put(&mut self, name: Vec<u8>, entry: Entry) {
        if !self.entries.contains_key(&name) {
            self.order.push(name.clone());
        }
        self.entries.insert(name, entry);
    }

    /// The original's table for this directory.
    fn table(&self) -> Table {
        let mut table = Table::default();
        for name in &self.order {
            table.insert(name.clone());
        }
        table
    }
}

/// What a name in a directory stands for.
enum Entry {
    Directory,
    File(PathBuf),
    Member(PathBuf, Member),
    InlineFile(PathBuf, Vec<u8>),
    InlineMember(PathBuf, Member, Vec<u8>),
    /// An archive file. Its members are entries of their own.
    Archive,
}

fn mount_inline_archive(
    directories: &mut Directories,
    at: &[u8],
    archive: &Path,
    archive_bytes: &[u8],
    members: Vec<RawMember>,
) {
    let split = |path: &[u8]| path.iter().rposition(|&b| b == b'\\').map_or(0, |n| n + 1);
    for (member, raw_name) in members {
        let Ok(start) = usize::try_from(member.offset) else {
            continue;
        };
        let Ok(size) = usize::try_from(member.size) else {
            continue;
        };
        let Some(slice) = start
            .checked_add(size)
            .and_then(|end| archive_bytes.get(start..end))
        else {
            continue;
        };
        let full = [at, &key(&raw_name)].concat();
        let (directory, name) = full.split_at(split(&full));
        let entry = Entry::InlineMember(archive.to_path_buf(), member, slice.to_vec());
        if !directories
            .entry(directory.to_vec())
            .or_default()
            .add(name.to_vec(), entry)
        {
            continue;
        }
        let mut child = directory;
        while child.len() > at.len() {
            let trimmed = &child[..child.len() - 1];
            let (parent, name) = trimmed.split_at(split(trimmed));
            directories
                .entry(parent.to_vec())
                .or_default()
                .add(name.to_vec(), Entry::Directory);
            child = parent;
        }
    }
}

fn archive_members_from_bytes(path: &Path, bytes: &[u8]) -> Result<(Vec<RawMember>, Vec<String>)> {
    let len = bytes.len() as u64;
    let invalid = |e: sims_formats::Error| {
        Error::io(
            path,
            std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()),
        )
    };
    let header: [u8; 16] = bytes
        .get(..16)
        .ok_or_else(|| {
            Error::io(
                path,
                std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "short FAR header"),
            )
        })?
        .try_into()
        .unwrap();
    let offset = far::manifest_offset(&header, len).map_err(invalid)?;
    let directory_len = far::directory_len(offset, len).map_err(invalid)?;
    let start = usize::try_from(offset).map_err(|_| {
        Error::io(
            path,
            std::io::Error::new(std::io::ErrorKind::InvalidData, "FAR offset overflow"),
        )
    })?;
    let directory = start
        .checked_add(directory_len)
        .and_then(|end| bytes.get(start..end))
        .ok_or_else(|| {
            Error::io(
                path,
                std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "truncated FAR directory"),
            )
        })?;
    let entries = far::directory(directory, len).map_err(invalid)?;
    Ok(listed_members(path, entries))
}

/// Adds an archive's members (0x5b9dbc). A member's name may hold a path,
/// which places it in a subdirectory of the archive's own directory `at`,
/// whether or not that subdirectory exists on disk. A member never
/// replaces an entry that is already there.
///
/// A member's place comes from the bytes of its name as the archive stores
/// them, not from the decoded name: the file table hashes those bytes.
fn mount_archive(
    directories: &mut Directories,
    at: &[u8],
    archive: &Path,
    members: Vec<RawMember>,
) {
    let split = |path: &[u8]| path.iter().rposition(|&b| b == b'\\').map_or(0, |n| n + 1);
    for (member, raw_name) in members {
        let full = [at, &key(&raw_name)].concat();
        let (directory, name) = full.split_at(split(&full));
        let entry = Entry::Member(archive.to_path_buf(), member);
        if !directories
            .entry(directory.to_vec())
            .or_default()
            .add(name.to_vec(), entry)
        {
            continue;
        }
        // Each directory on the member's path becomes an entry of its
        // parent, up to the archive's own directory.
        let mut child = directory;
        while child.len() > at.len() {
            let trimmed = &child[..child.len() - 1];
            let (parent, name) = trimmed.split_at(split(trimmed));
            directories
                .entry(parent.to_vec())
                .or_default()
                .add(name.to_vec(), Entry::Directory);
            child = parent;
        }
    }
}

/// The bytes of a name on disk as the original would see them. 1.91 lists
/// folders with the ANSI calls FindFirstFileA and FindNextFileA (imports
/// 0x666190 and 0x666194, called at 0x5ba63a and 0x5ba911). So a name
/// comes in the system's ANSI code page, Windows-1252 on a Western
/// Windows, which is also how archive member names are stored. A loose
/// file and a member of one name are then one entry. A name that is not
/// valid UTF-8, or has a character the code page lacks, keeps the file
/// system's bytes. The install holds no name outside ASCII.
pub(crate) fn disk_name(name: &std::ffi::OsStr) -> Vec<u8> {
    name.to_str()
        .and_then(far::encode_name)
        .unwrap_or_else(|| name.as_encoded_bytes().to_vec())
}

/// A directory's entries in NTFS name order: ASCII case folded to upper case
/// (NTFS's upcase table agrees with ASCII there), then raw bytes. Case
/// outside ASCII is not folded, so names past ASCII can come in another
/// order than NTFS's; the install has none. This
/// stands in for the order FindNextFileA returns on NTFS. 1.91 never sorts
/// a listing: its scan (0x5ba5d8) takes each entry as the system returns
/// it. That order decides two things:
/// - Which of two names sharing a bucket of the file table comes first.
///   The insert puts a new name at the head of its bucket (0x5bb4c1).
/// - Which archive supplies a member that two archives both hold. A
///   member whose name is already there is not added (0x5ba062, 0x5bb4a0),
///   so the archive listed first wins.
///
/// The capture the catalog order is checked against holds no such pair.
pub(crate) fn sorted_entries(directory: &Path) -> Result<Vec<PathBuf>> {
    // The one listing in this crate; it sorts what it reads.
    #[allow(clippy::disallowed_methods)]
    let entries = std::fs::read_dir(directory).map_err(|e| Error::io(directory, e))?;
    let mut paths = Vec::new();
    for entry in entries {
        paths.push(entry.map_err(|e| Error::io(directory, e))?.path());
    }
    paths.sort_by_cached_key(|path| {
        let name = path.file_name().unwrap_or_default().as_encoded_bytes();
        (name.to_ascii_uppercase(), name.to_vec())
    });
    Ok(paths)
}

/// The most directories an archive member's name may hold. Each one is a
/// directory the index lists, so this bounds that work. The game's own
/// members are at most four deep.
const MAX_MEMBER_DEPTH: usize = 32;
/// The longest archive member name the index takes, in bytes. The game's
/// own are under 100 bytes.
const MAX_MEMBER_NAME: usize = 1024;

/// An archive's members, as [`far_members`] reads them, failing when any
/// member is left out. For directories that hold only the game's own
/// files, where a missing member would silently change what loads.
pub(crate) fn all_far_members(path: &Path) -> Result<Vec<Member>> {
    let (members, mut skipped) = far_members(path)?;
    match skipped.pop() {
        None => Ok(members),
        Some(reason) => Err(Error::Unsupported(reason)),
    }
}

/// An archive's members, and a diagnostic for each member left out.
///
/// FAR 1a stores members as they are. A member whose two sizes differ is
/// left out with a diagnostic, though 1.91 lists it and reads it by its
/// first size (see `listed_members`). A member whose name is longer than
/// 1024 bytes (`MAX_MEMBER_NAME`) or holds more than 32 directories
/// (`MAX_MEMBER_DEPTH`) is left out too. The directory is at most
/// [`far::MAX_DIRECTORY`] bytes, checked before it is read.
pub fn far_members(path: &Path) -> Result<(Vec<Member>, Vec<String>)> {
    let (members, skipped) = archive_members(path)?;
    Ok((
        members.into_iter().map(|(member, _)| member).collect(),
        skipped,
    ))
}

/// An archive member with the bytes of its name as the archive stores them.
type RawMember = (Member, Vec<u8>);

/// Opens `path` for reading with `O_NONBLOCK` where its value is known, so a
/// FIFO does not block the open. The same flags as `sims-antics lift`'s input
/// open. The catalog's loose-file scan uses it too. The later opens of
/// indexed files (`Resource::read`, `pool.rs`) still block if a FIFO replaces
/// a file after indexing; that residual hangs rather than misreads (ADR
/// 20261123-lift-cli-catalog-arities).
fn open_nonblocking(path: &Path) -> std::io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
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
        options.custom_flags(O_NONBLOCK);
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
        options.custom_flags(O_NONBLOCK);
    }
    options.open(path)
}

fn not_regular_file() -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a regular file")
}

/// Opens `path` without blocking on a FIFO ([`open_nonblocking`]) and refuses
/// the handle unless `fstat` says it is a regular file. Regular files ignore
/// O_NONBLOCK, so reads from the returned file behave as usual.
pub(crate) fn open_regular_nonblocking(path: &Path) -> std::io::Result<File> {
    let file = open_nonblocking(path)?;
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(not_regular_file())
    }
}

/// The members of an archive, from its directory `entries`, and a
/// diagnostic for each member left out.
///
/// 1.91's reader (0x5b9dbc) reads each entry's two sizes and keeps the
/// first (0x5b9faa, stored at 0x5ba1f7). It reads the second at 0x5b9fbf
/// and never uses it, so it lists a member whose sizes differ and reads
/// first-size raw bytes. Here such a member is left out, as before: the
/// port's callers in other crates rely on that, and a first size is not
/// bounded by [`far::directory`]. No archive of the install has one.
fn listed_members(path: &Path, entries: Vec<far::Entry>) -> (Vec<RawMember>, Vec<String>) {
    let mut members = Vec::with_capacity(entries.len());
    let mut skipped = Vec::new();
    for entry in entries {
        let depth = entry
            .raw_name
            .iter()
            .filter(|&&b| b == b'\\' || b == b'/')
            .count();
        if depth > MAX_MEMBER_DEPTH || entry.raw_name.len() > MAX_MEMBER_NAME {
            skipped.push(format!(
                "{}: member name of {} bytes in {depth} directories is too long",
                path.display(),
                entry.raw_name.len(),
            ));
            continue;
        }
        if entry.stored_size != entry.unpacked_size {
            skipped.push(format!(
                "{}: compressed member {} ({} bytes stored, {} unpacked) is not supported",
                path.display(),
                entry.name,
                entry.stored_size,
                entry.unpacked_size
            ));
            continue;
        }
        members.push((
            Member {
                name: entry.name,
                offset: u64::from(entry.offset),
                size: u64::from(entry.stored_size),
            },
            entry.raw_name,
        ));
    }
    (members, skipped)
}

/// [`far_members`], each with the bytes of its name.
fn archive_members(path: &Path) -> Result<(Vec<RawMember>, Vec<String>)> {
    let io = |e| Error::io(path, e);
    // A blocking open of a FIFO (e.g. a `*.far` pipe in Downloads) waits for a
    // writer. The path is checked first (for targets without a known
    // O_NONBLOCK), then opened non-blocking and the handle itself checked, so a
    // FIFO swapped in after the first check cannot block either.
    if !std::fs::metadata(path).map_err(io)?.is_file() {
        return Err(io(not_regular_file()));
    }
    let mut file = open_regular_nonblocking(path).map_err(io)?;
    let len = file.metadata().map_err(io)?.len();
    let mut header = [0; 16];
    file.read_exact(&mut header).map_err(io)?;
    let invalid = |e: sims_formats::Error| {
        Error::io(
            path,
            std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()),
        )
    };
    let offset = far::manifest_offset(&header, len).map_err(invalid)?;
    // Bounded before reading: a sparse file may claim gigabytes.
    let directory_len = far::directory_len(offset, len).map_err(invalid)?;
    file.seek(SeekFrom::Start(u64::from(offset))).map_err(io)?;
    let mut directory = vec![0; directory_len];
    file.read_exact(&mut directory).map_err(io)?;
    let entries = far::directory(&directory, len).map_err(invalid)?;
    Ok(listed_members(path, entries))
}

#[cfg(all(test, unix))]
mod fifo_tests {
    use super::open_regular_nonblocking;
    use std::sync::mpsc;
    use std::time::Duration;

    /// The open-then-`fstat` path on its own, past the path pre-check: a FIFO with no
    /// writer is refused without blocking.
    #[test]
    fn open_regular_nonblocking_refuses_a_fifo_without_blocking() {
        let dir =
            std::env::temp_dir().join(format!("sims-content-fifo-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let fifo = dir.join("pipe.far");
        let _ = std::fs::remove_file(&fifo);
        let status = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .expect("mkfifo should be available on Unix");
        assert!(status.success(), "mkfifo failed");

        let (send, receive) = mpsc::channel();
        let path = fifo.clone();
        std::thread::spawn(move || {
            let _ = send.send(open_regular_nonblocking(&path).map(|_| ()));
        });
        let result = receive.recv_timeout(Duration::from_secs(10));
        let _ = std::fs::remove_dir_all(&dir);
        let error = result
            .expect("opening a FIFO blocked")
            .expect_err("a FIFO must be refused");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{error}");
    }
}
