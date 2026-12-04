//! Opens a saved house for the interface's tests and examples.

#![allow(dead_code)]

use sims_content::ui_graphics::{US_ENGLISH, UiGraphics};
use sims_content::{Index, Install, Neighborhood};
use sims_ui::art::Art;
use sims_ui::house;
use sims_ui::household::{Acquaintances, Careers, Faces, Fame, Snapshot};
use sims_vm::boot::{Frames, Lot};
use std::path::{Path, PathBuf};

/// The Goth family's house in the install's first neighborhood.
pub const GOTH_HOUSE: &str = "UserData/Houses/House05.iff";

pub struct Opened {
    pub careers: Careers,
    pub fame: Fame,
    pub house: house::Tuning,
    /// The architecture's prices, as the load's catalogs key them.
    pub prices: house::Prices,
    pub kinds: house::Kinds,
    pub snapshot: Snapshot,
    pub art: Art,
    pub faces: Faces,
    pub install: Install,
    /// The lot's world after the load, and the index and catalog it was
    /// loaded from.
    pub world: sims_sim::World,
    pub index: Index,
    pub catalog: sims_content::Catalog,
}

/// The install `SIMS_INSTALL` names, or None to skip.
pub fn install_root() -> Option<PathBuf> {
    std::env::var_os("SIMS_INSTALL").map(PathBuf::from)
}

/// The install `SIMS_INSTALL` names, or None to skip when it is unset or
/// not a folder.
pub fn install_dir() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("SIMS_INSTALL")?);
    path.is_dir().then_some(path)
}

/// The install `SIMS_INSTALL` names, detected, or None to skip when it is
/// unset or not an install.
pub fn detected_install() -> Option<Install> {
    let path = PathBuf::from(std::env::var_os("SIMS_INSTALL")?);
    Install::detect(&path).ok()
}

/// The middle of `r`, rounded toward its top left.
pub fn center(r: sims_ui::frame::Rect) -> (i32, i32) {
    (r.x + r.width / 2, r.y + r.height / 2)
}

/// Whether two rectangles overlap (touching edges do not), where an empty
/// rectangle (zero or negative width or height) overlaps nothing.
pub fn rects_overlap(a: sims_ui::frame::Rect, b: sims_ui::frame::Rect) -> bool {
    a.width > 0
        && a.height > 0
        && b.width > 0
        && b.height > 0
        && a.x < b.x + b.width
        && a.x + a.width > b.x
        && a.y < b.y + b.height
        && a.y + a.height > b.y
}

/// A `width` by `height` image of one opaque color.
pub fn solid_image(width: u32, height: u32, rgb: [u8; 3]) -> sims_formats::bitmap::Image {
    sims_formats::bitmap::Image {
        width,
        height,
        rgba: [rgb[0], rgb[1], rgb[2], 255].repeat((width * height) as usize),
    }
}

/// Whether two rectangles overlap (touching edges do not).
pub fn intersects(a: sims_ui::frame::Rect, b: sims_ui::frame::Rect) -> bool {
    let ax1 = i64::from(a.x) + i64::from(a.width);
    let ay1 = i64::from(a.y) + i64::from(a.height);
    let bx1 = i64::from(b.x) + i64::from(b.width);
    let by1 = i64::from(b.y) + i64::from(b.height);
    i64::from(a.x) < bx1 && ax1 > i64::from(b.x) && i64::from(a.y) < by1 && ay1 > i64::from(b.y)
}

/// Opens `house` below the install at `root` and reads what the control
/// panel shows.
///
/// The house is loaded as the game loads it (`sims_vm::boot::Lot`), up to
/// the frame before the first tick: steps 17 and 18 set the funds to the
/// family's and select its first member, and the neighborhood's people
/// are read for the relationship panel. The original showed $2,542 and
/// Mortimer selected after loading the Goths' house, and the house file
/// alone says 2,515 and nobody.
pub fn open(root: &Path, house: &str) -> Opened {
    let install = Install::detect(root).unwrap();
    let mut index = Index::build(&install).unwrap();
    let house = root.join(house);
    let neighborhood = Neighborhood::open(house.parent().unwrap().parent().unwrap()).unwrap();
    if let Some(characters) = neighborhood.characters().unwrap() {
        index.add_characters(&characters).unwrap();
    }
    let lot = Lot::load(
        root,
        &house,
        &[],
        Frames {
            after: Vec::new(),
            every: Vec::new(),
        },
    )
    .unwrap();
    let report = lot.load_report();
    assert!(
        report.finished.is_some(),
        "the load stopped: {:?}",
        report.stopped
    );
    let (world, catalog) = (lot.world(), lot.catalog());
    let number = neighborhood
        .houses()
        .unwrap()
        .into_iter()
        .find(|(_, path)| path.file_name() == house.file_name())
        .map(|(n, _)| n)
        .unwrap();
    let (_, family) = neighborhood.family_in(number).unwrap();
    let careers = Careers::load(&index).unwrap();
    let fame = Fame::load(&install).unwrap();
    // The friendship threshold the original's tuning gives (0x6c4398).
    let known = Acquaintances::read(&index, catalog, install.expansions, 50);
    let snapshot = Snapshot::read(world, &family.members)
        .with_careers(&careers)
        .with_fame(world, &known, &fame)
        .with_relations(world, &family.members, &known);
    let house = house::Tuning::load(&index, catalog).unwrap();
    // The architecture's prices, by the pattern catalogs the load keyed
    // the lot's floors and walls by.
    let prices = house::Prices::load(&install, lot.surfaces());
    let mut kinds = house::Kinds::default();
    kinds.learn(world, &index, catalog);
    let snapshot = snapshot.with_house(world, &house, &kinds);
    let ui = UiGraphics::open(&install).unwrap();
    let mut art = Art::load(&ui, US_ENGLISH, &sims_ui::hud::RESOURCES).unwrap();
    for id in sims_ui::hud::OPTIONAL_RESOURCES {
        art.load_optional(&ui, US_ENGLISH, id);
    }
    let faces = Faces::load(&index, catalog, &family.members).unwrap();
    Opened {
        careers,
        fame,
        house,
        prices,
        kinds,
        snapshot,
        art,
        faces,
        install,
        world: world.clone(),
        catalog: catalog.clone(),
        index,
    }
}
