//! The clipboard, player badge colours, the install manifest, the default player name and the iroh runtime.

use super::*;

/// Fallback process-local clipboard buffer used when native OS clipboard tools
/// are unavailable (or in headless tests).
static FALLBACK_CLIPBOARD: OnceLock<Mutex<String>> = OnceLock::new();

/// Copies `text` to the system clipboard (macOS `pbcopy`, plus in-process
/// fallback).
pub fn clipboard_copy(text: &str) -> Result<(), String> {
    if let Ok(mut guard) = FALLBACK_CLIPBOARD
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
    {
        *guard = text.to_owned();
    }
    #[cfg(target_os = "macos")]
    {
        use std::io::Write;
        use std::process::{Command as ProcessCommand, Stdio};
        let mut child = ProcessCommand::new("pbcopy")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("could not launch pbcopy: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| format!("could not write to pbcopy: {e}"))?;
        }
        let status = child
            .wait()
            .map_err(|e| format!("pbcopy wait failed: {e}"))?;
        if !status.success() {
            return Err(format!("pbcopy exited with {status}"));
        }
    }
    Ok(())
}

/// Reads text from the system clipboard (macOS `pbpaste`, falling back to the
/// process-local clipboard buffer).
pub fn clipboard_paste() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        use std::process::Command as ProcessCommand;
        if let Ok(output) = ProcessCommand::new("pbpaste").output()
            && output.status.success()
            && let Ok(text) = String::from_utf8(output.stdout)
            && !text.is_empty()
        {
            return Some(text);
        }
    }
    FALLBACK_CLIPBOARD
        .get_or_init(|| Mutex::new(String::new()))
        .lock()
        .ok()
        .map(|g| g.clone())
        .filter(|s| !s.is_empty())
}

/// Distinct RGB badge/plumbob accent color for `player_id`.
pub const fn player_badge_color(player_id: PlayerId) -> [u8; 3] {
    const PALETTE: [[u8; 3]; 8] = [
        [80, 232, 112],  // P1 (Host): Sims emerald green
        [64, 212, 255],  // P2: bright cyan
        [255, 178, 56],  // P3: warm amber
        [236, 108, 255], // P4: vivid orchid
        [255, 112, 128], // P5: coral rose
        [168, 240, 88],  // P6: lime
        [136, 160, 255], // P7: periwinkle
        [255, 230, 102], // P8: sunlit yellow
    ];
    let idx = (player_id.0.saturating_sub(1) as usize) % PALETTE.len();
    PALETTE[idx]
}

/// Predicate selecting simulation-relevant game files and custom content for
/// [`FileManifest::from_directory`] so mismatched installs or `Downloads/` CC
/// are rejected cleanly on join without hashing pure audio directories.
pub fn is_coop_manifest_file(rel: &str) -> bool {
    let ext_ok = rel.ends_with(".iff")
        || rel.ends_with(".far")
        || rel.ends_with(".flr")
        || rel.ends_with(".wll");
    if !ext_ok {
        return false;
    }
    if rel.starts_with("downloads/") || rel.starts_with("templatenpcs/") {
        return true;
    }
    if rel.starts_with("gamedata/") {
        return rel.starts_with("gamedata/objects/")
            || rel.starts_with("gamedata/userobjects/")
            || rel.starts_with("gamedata/global/")
            || rel.starts_with("gamedata/globals/")
            || rel.starts_with("gamedata/behavior/")
            || rel.starts_with("gamedata/animation/")
            || rel.starts_with("gamedata/floors/")
            || rel.starts_with("gamedata/walls/")
            || rel == "gamedata/build.iff"
            || rel == "gamedata/work.iff"
            || rel == "gamedata/fame.iff"
            || rel == "gamedata/tuning.iff"
            || rel == "gamedata/social.iff";
    }
    if (rel.starts_with("expansionpack")
        || rel.starts_with("expansionshared/")
        || rel.starts_with("deluxe/"))
        && !rel.contains("/sound/")
        && !rel.contains("/music/")
    {
        return true;
    }
    false
}

/// Deterministically builds the game-file and custom-content [`FileManifest`]
/// for `install_root`.
pub fn build_install_manifest(install_root: &Path) -> Result<FileManifest, ManifestError> {
    FileManifest::from_directory(install_root, is_coop_manifest_file)
}

/// Cooperatively cancellable manifest scan for background startup tasks: once
/// `cancelled` is set, remaining files are skipped immediately without reading
/// or hashing them, and `Err("co-op startup cancelled")` is returned.
pub(super) fn build_install_manifest_cancellable(
    install_root: &Path,
    cancelled: &AtomicBool,
) -> Result<FileManifest, String> {
    let manifest = FileManifest::from_directory(install_root, |rel| {
        !cancelled.load(Ordering::Relaxed) && is_coop_manifest_file(rel)
    })
    .map_err(|e| format!("manifest scan failed: {e}"))?;
    if cancelled.load(Ordering::Relaxed) {
        return Err("co-op startup cancelled".to_owned());
    }
    Ok(manifest)
}

/// Default local co-op display name derived from environment (`USER` / `USERNAME`)
/// or fallback `fallback`.
pub fn default_player_name(fallback: &str) -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty() && s.len() <= 32)
        .unwrap_or_else(|| fallback.to_owned())
}

/// Builds a dedicated background Tokio runtime for `iroh` P2P networking.
pub(super) fn build_iroh_runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("sims-coop-iroh")
        .build()
        .map_err(|e| format!("could not start co-op async runtime: {e}"))
}
