//! The run's settings: the arguments, the environment, the manifest's path and text, where
//! difference images go, and replacing the manifest.

use super::*;

fn manifest_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ratchet.txt")
}

/// The checkout this test was built from, links resolved.
fn checkout_root() -> Result<PathBuf, String> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .map_err(|e| format!("the checkout's folder: {e}"))
}

/// What libtest's arguments ask of this binary.
#[derive(Debug, Default)]
pub(super) struct Args {
    pub(super) list: bool,
    exact: bool,
    ignored_only: bool,
    include_ignored: bool,
    pub(super) help: bool,
    filters: Vec<String>,
    skips: Vec<String>,
}

impl Args {
    /// Reads the arguments once, as libtest does: a flag that takes a value
    /// takes the next word whatever it is (`--skip --list` skips the name
    /// `--list`), and every word after `--` is a filter. What libtest
    /// refuses is an error here too, before any filter or list decides
    /// anything: an unknown flag, a flag without its value, a value given
    /// to a flag that takes none (`--list=foo`), a bad value, and
    /// `--ignored` with `--include-ignored`.
    pub(super) fn parse(words: &[String]) -> Result<Args, String> {
        const PLAIN: [&str; 17] = [
            "--list",
            "--exact",
            "--ignored",
            "--include-ignored",
            "--force-run-in-process",
            "--exclude-should-panic",
            "--test",
            "--bench",
            "--nocapture",
            "--no-capture",
            "--quiet",
            "-q",
            "--show-output",
            "--report-time",
            "--ensure-time",
            "--shuffle",
            "--help",
        ];
        const WITH_VALUE: [&str; 7] = [
            "--test-threads",
            "--skip",
            "--logfile",
            "--format",
            "--color",
            "--shuffle-seed",
            "-Z",
        ];
        let mut args = Args::default();
        let mut words = words.iter();
        while let Some(word) = words.next() {
            if word == "--" {
                args.filters.extend(words.by_ref().cloned());
                break;
            }
            if !word.starts_with('-') || word == "-" {
                args.filters.push(word.clone());
                continue;
            }
            let (flag, inline) = match word.split_once('=') {
                Some((flag, value)) => (flag, Some(value.to_string())),
                None => (word.as_str(), None),
            };
            if PLAIN.contains(&flag) || flag == "-h" {
                if inline.is_some() {
                    return Err(format!("{flag} takes no value: {word:?}"));
                }
                match flag {
                    "--list" => args.list = true,
                    "--exact" => args.exact = true,
                    "--ignored" => args.ignored_only = true,
                    "--include-ignored" => args.include_ignored = true,
                    "--help" | "-h" => args.help = true,
                    _ => {}
                }
                continue;
            }
            if !WITH_VALUE.contains(&flag) {
                return Err(format!("unknown flag {word:?}"));
            }
            let value = inline
                .or_else(|| words.next().cloned())
                .ok_or(format!("{flag} needs a value"))?;
            let good = match flag {
                "--test-threads" => value.parse::<usize>().is_ok_and(|n| n > 0),
                "--format" => ["pretty", "terse", "json", "junit"].contains(&value.as_str()),
                "--color" => ["auto", "always", "never"].contains(&value.as_str()),
                "--shuffle-seed" => value.parse::<u64>().is_ok(),
                "-Z" => value == "unstable-options",
                _ => true,
            };
            if !good {
                return Err(format!("{flag} {value:?} is not a value it takes"));
            }
            if flag == "--skip" {
                args.skips.push(value);
            }
        }
        if args.ignored_only && args.include_ignored {
            return Err("--ignored and --include-ignored are mutually exclusive".into());
        }
        Ok(args)
    }

    /// Whether these arguments run the test `name` (which is not ignored).
    pub(super) fn selects(&self, name: &str) -> bool {
        let matches = |pattern: &String| {
            if self.exact {
                pattern == name
            } else {
                name.contains(pattern.as_str())
            }
        };
        (!self.ignored_only || self.include_ignored)
            && (self.filters.is_empty() || self.filters.iter().any(matches))
            && !self.skips.iter().any(matches)
    }
}

/// The run's settings, from the environment, each already checked.
pub(super) struct Config {
    pub(super) install: PathBuf,
    /// `SIMS_RATCHET`, links resolved.
    pub(super) references: PathBuf,
    pub(super) update: bool,
    pub(super) new: Vec<String>,
    /// `SIMS_RATCHET_DIFF`, links resolved and allowed.
    pub(super) diff: Option<PathBuf>,
    pub(super) manifest: Manifest,
}

/// The manifest as the run read it.
pub(super) struct Manifest {
    pub(super) path: PathBuf,
    /// Its SHA-256 when read, so a write can tell it is unchanged.
    pub(super) read: String,
    pub(super) text: String,
    pub(super) scenes: Vec<Scene>,
}

impl Manifest {
    fn read() -> Result<Manifest, String> {
        let path = manifest_path();
        let bytes = std::fs::read(&path).map_err(|e| format!("{path:?}: {e}"))?;
        let read = sha256(&bytes);
        let text = String::from_utf8(bytes).map_err(|e| format!("{path:?}: {e}"))?;
        let scenes = parse(&text).map_err(|e| format!("{path:?}: {e}"))?;
        Ok(Manifest {
            path,
            read,
            text,
            scenes,
        })
    }
}

impl Config {
    /// Every check on the settings, in one place: `main` calls it first,
    /// before the arguments, a list or a filter can end the run, so a bad
    /// setting fails however the test exits. `None` when `SIMS_RATCHET`
    /// is not set (the skip); an error for any other partial, empty,
    /// unknown or wrong setting. `SIMS_INSTALL` is checked whenever it is
    /// set, on the skip too.
    pub(super) fn from_env() -> Result<Option<Config>, String> {
        const SETTINGS: [&str; 3] = [
            "SIMS_RATCHET_UPDATE",
            "SIMS_RATCHET_NEW",
            "SIMS_RATCHET_DIFF",
        ];
        let var = |key: &str| -> Result<Option<String>, String> {
            match std::env::var_os(key) {
                None => Ok(None),
                Some(v) if v.is_empty() => Err(format!("{key} is set but empty")),
                Some(v) => v
                    .into_string()
                    .map(Some)
                    .map_err(|v| format!("{key} is not text: {v:?}")),
            }
        };
        // Every SIMS_RATCHET_ variable, whatever its value: a misspelt one
        // must not be ignored.
        // matched on the key's bytes, so a key that is not text is caught too.
        let mut set: Vec<String> = std::env::vars_os()
            .filter(|(k, _)| k.as_encoded_bytes().starts_with(b"SIMS_RATCHET_"))
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        set.sort();
        if let Some(unknown) = set.iter().find(|k| !SETTINGS.contains(&k.as_str())) {
            return Err(format!(
                "{unknown} is not a setting (the settings are {})",
                SETTINGS.join(", ")
            ));
        }
        let install = var("SIMS_INSTALL")?.map(PathBuf::from);
        if let Some(install) = &install {
            holds_a_file("SIMS_INSTALL", install)?;
        }
        let Some(references) = var("SIMS_RATCHET")?.map(PathBuf::from) else {
            if !set.is_empty() {
                return Err(format!(
                    "{} is set, but SIMS_RATCHET is not",
                    set.join(" and ")
                ));
            }
            return Ok(None);
        };
        let install = install.ok_or("SIMS_RATCHET is set, but SIMS_INSTALL is not")?;
        holds_a_file("SIMS_RATCHET", &references)?;
        let update = match var("SIMS_RATCHET_UPDATE")?.as_deref() {
            None | Some("0") => false,
            Some("1") => true,
            Some(other) => return Err(format!("SIMS_RATCHET_UPDATE is 1 or 0, not {other:?}")),
        };
        let references = references
            .canonicalize()
            .map_err(|e| format!("SIMS_RATCHET {references:?}: {e}"))?;
        let manifest = Manifest::read()?;
        let new: Vec<String> = var("SIMS_RATCHET_NEW")?
            .map(|v| v.split(',').map(str::to_string).collect())
            .unwrap_or_default();
        for name in &new {
            if BASELINE.contains(&name.as_str()) {
                return Err(format!(
                    "SIMS_RATCHET_NEW names {name:?}, a baseline scene: its floors are never \
                     set anew"
                ));
            }
            match manifest.scenes.iter().find(|s| &s.name == name) {
                Some(s) if s.new => {}
                Some(_) => {
                    return Err(format!(
                        "SIMS_RATCHET_NEW names {name:?}, which has floors: only a scene \
                         written with `floors = none` is new"
                    ));
                }
                None => return Err(format!("SIMS_RATCHET_NEW names no scene {name:?}")),
            }
        }
        let diff = match var("SIMS_RATCHET_DIFF")?.map(PathBuf::from) {
            Some(parent) => {
                let parent = parent
                    .canonicalize()
                    .map_err(|e| format!("SIMS_RATCHET_DIFF {parent:?}: {e}"))?;
                if !parent.is_dir() {
                    return Err(format!("SIMS_RATCHET_DIFF {parent:?} is not a folder"));
                }
                DiffOut::allowed(&parent, &checkout_root()?)?;
                Some(parent)
            }
            None => None,
        };
        Ok(Some(Config {
            install,
            references,
            update,
            new,
            diff,
            manifest,
        }))
    }
}

/// An error unless `dir` is a folder holding at least one regular file,
/// at any depth: a folder of empty folders is as good as none. A link to
/// a file counts; a link to a folder is not followed.
fn holds_a_file(key: &str, dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("{key} {dir:?} is not a folder"));
    }
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        // Only whether any file exists: the order does not matter.
        #[allow(clippy::disallowed_methods)]
        let entries = std::fs::read_dir(&folder).map_err(|e| format!("{key} {folder:?}: {e}"))?;
        for entry in entries {
            let path = entry.map_err(|e| format!("{key} {folder:?}: {e}"))?.path();
            if path.is_file() {
                return Ok(());
            }
            if path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
                folders.push(path);
            }
        }
    }
    Err(format!("{key} {dir:?} holds no file"))
}

/// Where the difference images go: a new folder this run makes inside
/// the folder `SIMS_RATCHET_DIFF` names, so no earlier file or link is
/// written through.
pub(super) struct DiffOut {
    pub(super) dir: PathBuf,
}

impl DiffOut {
    pub(super) fn create(parent: &Path) -> Result<DiffOut, String> {
        let root = checkout_root()?;
        let parent = parent
            .canonicalize()
            .map_err(|e| format!("SIMS_RATCHET_DIFF {parent:?}: {e}"))?;
        Self::allowed(&parent, &root)?;
        // A name no earlier run used: the first free `ratchet-<pid>-<n>`.
        let mut n = 0;
        let dir = loop {
            let dir = parent.join(format!("ratchet-{}-{n}", std::process::id()));
            match std::fs::create_dir(&dir) {
                Ok(()) => break dir,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => n += 1,
                Err(e) => return Err(format!("{dir:?}: {e}")),
            }
        };
        let dir = dir.canonicalize().map_err(|e| format!("{dir:?}: {e}"))?;
        Self::allowed(&dir, &root)?;
        Ok(DiffOut { dir })
    }

    /// Under a folder named `cache`, and outside the checkout (its own
    /// `cache/` included), links already resolved.
    fn allowed(dir: &Path, root: &Path) -> Result<(), String> {
        if dir.starts_with(root) {
            return Err(format!(
                "SIMS_RATCHET_DIFF {dir:?} is inside the checkout {root:?}"
            ));
        }
        if !dir.components().any(|c| c.as_os_str() == "cache") {
            return Err(format!(
                "SIMS_RATCHET_DIFF {dir:?} is not under a folder named `cache`"
            ));
        }
        Ok(())
    }

    /// Writes a new file; an existing file or link of that name fails.
    pub(super) fn write(&self, file: &str, bytes: &[u8]) -> Result<(), String> {
        let path = self.dir.join(file);
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|mut f| f.write_all(bytes))
            .map_err(|e| format!("{path:?}: {e}"))
    }
}

/// Replaces the manifest whole, if it is unchanged since the run read it
/// (`read` is its SHA-256 then): a new file beside it, then a rename.
pub(super) fn replace_manifest(path: &Path, read: &str, text: &str) -> Result<(), String> {
    let now = std::fs::read(path).map_err(|e| format!("{path:?}: {e}"))?;
    if sha256(&now) != read {
        return Err(format!(
            "{path:?} changed since the run read it: nothing written; run again"
        ));
    }
    let new = path.with_extension(format!("txt.new-{}", std::process::id()));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&new)
        .and_then(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.sync_all()))
        .and_then(|()| std::fs::rename(&new, path));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&new);
        return Err(format!("{path:?}: {e}"));
    }
    Ok(())
}
