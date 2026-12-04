//! The Family Bin's member portraits: atlas cells of the portrait template
//! (`0x5435ab`), cell 2 under the pointer (`0x543287`). Needs an install.

use sims_ui::family_bin::{FamilyBinLayout, FamilyBinMode, member_cell};

/// Opens neighborhood 1's shell over a fresh save store, or None without
/// an install.
pub(super) fn shell() -> Option<(crate::neighborhood::NeighborhoodShell, Dir)> {
    // Tests running at once can read the same clock: a count keeps each
    // store its own.
    static OPENED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let install = std::env::var_os("SIMS_INSTALL").map(std::path::PathBuf::from)?;
    let dir = Dir(std::env::temp_dir().join(format!(
        "sims-game-family-bin-{}-{}-{}",
        std::process::id(),
        OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    )));
    std::fs::create_dir_all(&dir.0).expect("temp dir");
    let shell = crate::neighborhood::NeighborhoodShell::open(
        install,
        dir.0.join("saves.redb"),
        1,
        false,
        Vec::new(),
        crate::Frames::default(),
    )
    .expect("open the neighborhood shell");
    Some((shell, dir))
}

pub(super) struct Dir(std::path::PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_family_bin_shows_atlas_cells_and_the_hovered_member_cell_two() {
    let Some((mut shell, _dir)) = shell() else {
        return;
    };
    shell.resize([800, 600]);
    shell.open_family_bin();
    let guids: Vec<Vec<u32>> = shell
        .stored
        .family_bin()
        .into_iter()
        .map(|(_, fam)| fam.members.clone())
        .collect();
    assert!(
        guids.iter().any(|members| !members.is_empty()),
        "neighborhood 1's bin has a family with members"
    );
    let cell = |shell: &crate::neighborhood::NeighborhoodShell, guid, cell| {
        shell
            .faces
            .portrait(&shell.dialog_art, guid, cell)
            .expect("the template and the face")
    };
    let check = |shell: &crate::neighborhood::NeighborhoodShell,
                 hovered: Option<(usize, usize)>| {
        for (f, members) in guids.iter().enumerate() {
            for (m, &guid) in members.iter().enumerate() {
                let want = if hovered == Some((f, m)) {
                    member_cell::HOVERED
                } else {
                    member_cell::NORMAL
                };
                let shown = shell.family_bin_entries()[f].members[m]
                    .portrait
                    .as_ref()
                    .expect("a portrait");
                assert_eq!([shown.width, shown.height], [45, 45], "({f}, {m})");
                assert!(
                    *shown == cell(shell, guid, want),
                    "({f}, {m}) wants cell {want}"
                );
            }
        }
    };
    check(&shell, None);
    // The two cells differ, so the checks tell them apart.
    let (f0, guid0) = guids
        .iter()
        .enumerate()
        .find_map(|(f, members)| members.first().map(|&g| (f, g)))
        .expect("a member");
    assert!(
        cell(&shell, guid0, 0) != cell(&shell, guid0, 2),
        "family {f0}"
    );

    // Find a member's button under the pointer.
    let layout = FamilyBinLayout::compute(
        800,
        600,
        guids.len(),
        shell.family_bin().scroll_offset(),
        FamilyBinMode::Standard,
    );
    let row = layout.row_rects[0];
    let hovered = (row.y..row.y + row.height)
        .step_by(2)
        .flat_map(|y| (row.x..row.x + row.width).step_by(2).map(move |x| [x, y]))
        .find_map(|point| {
            shell.hover(point);
            shell.family_bin().hovered_member()
        })
        .expect("a member button in the first row");
    shell.render();
    check(&shell, Some(hovered));

    // Leaving the window puts the member back to cell 0.
    shell.leave();
    assert_eq!(shell.family_bin().hovered_member(), None);
    shell.render();
    check(&shell, None);
}
