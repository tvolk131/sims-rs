//! Geometry invariants across every control strip: each Buy catalog's own
//! button points, containment in the strip or screen, and no two sibling
//! controls sharing pixels, except the overlaps the original itself has,
//! listed in [`NATIVE_OVERLAPS`] with their sources.
//!
//! The install-free half checks layout rectangles. With `SIMS_INSTALL` the
//! other half measures each button's opaque art and checks it sits inside
//! the strip's bevel and clear of its siblings' art.

use crate::common;
use sims_content::ui_graphics::{US_ENGLISH, UiGraphics};
use sims_content::{Catalog, Index, Install};
use sims_formats::bitmap::Image;
use sims_render::Assets;
use sims_ui::art::Art;
use sims_ui::balloon::Help;
use sims_ui::balloon::Texts;
use sims_ui::build::{self, BuildCatalog, BuildState};
use sims_ui::buy::{
    self, BuyCatalog, BuyItem, BuySort, BuyState, BuyWidgetKind, ROOT_POSITIONS,
    SUBCATEGORY_POSITIONS,
};
use sims_ui::camera::{self, CameraLayout, CameraState, CameraStrings};
use sims_ui::command::{BuildTool, Command, Mode, OptionsHelp, OptionsTab, Panel};
use sims_ui::frame::Rect;
use sims_ui::household::{Faces, Resident, Snapshot, Work};
use sims_ui::hud::{self, CLUSTER, Controls, Item, Kind, STRIP, id};
use sims_ui::options::{self, OptionsState, OptionsTexts};

/// Every Buy catalog the strip can show: the zone and sort that select it.
const BUY_VIEWS: [(buy::BuyZone, BuySort); 7] = [
    (buy::BuyZone::Residential, BuySort::ByRoom),
    (buy::BuyZone::Residential, BuySort::ByFunction),
    (buy::BuyZone::Downtown, BuySort::ByFunction),
    (buy::BuyZone::Vacation, BuySort::ByFunction),
    (buy::BuyZone::Community, BuySort::ByFunction),
    (buy::BuyZone::StudioTown, BuySort::ByFunction),
    (buy::BuyZone::MagicTown, BuySort::ByFunction),
];

const SIZES: [[i32; 2]; 3] = [[800, 600], [1024, 768], [1280, 1024]];

const BUILD_TOOLS: [Option<BuildTool>; 12] = [
    None,
    Some(BuildTool::Terrain),
    Some(BuildTool::Water),
    Some(BuildTool::Wall),
    Some(BuildTool::Wallpaper),
    Some(BuildTool::Floor),
    Some(BuildTool::Doors),
    Some(BuildTool::Windows),
    Some(BuildTool::Stairs),
    Some(BuildTool::Plants),
    Some(BuildTool::Fireplace),
    Some(BuildTool::Roof),
];

/// Roof patterns enough for several pages at every size.
const ROOF_STEMS: [&str; 40] = [
    "r1_", "r2_", "r3_", "r4_", "r5_", "r6_", "r7_", "r8_", "r9_", "r10_", "r11_", "r12_", "r13_",
    "r14_", "r15_", "r16_", "r17_", "r18_", "r19_", "r20_", "r21_", "r22_", "r23_", "r24_", "r25_",
    "r26_", "r27_", "r28_", "r29_", "r30_", "r31_", "r32_", "r33_", "r34_", "r35_", "r36_", "r37_",
    "r38_", "r39_", "r40_",
];

/// A control as the sweep sees it: what it is, where, and its art.
#[derive(Debug, Clone)]
struct Control {
    name: String,
    rect: Rect,
    /// The art resource drawn at rest: its cell `cell` of `cells`.
    art: Option<i32>,
    cells: u32,
    cell: u32,
    /// Whether the art is fitted into the rectangle (centred, and scaled
    /// down when larger) rather than drawn at its corner.
    fitted: bool,
    /// What the native-overlap list matches on.
    key: Key,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Key {
    Button(i32),
    Help(OptionsHelp),
    /// A Buy category's Back button.
    BuyBack,
    /// A need's clickable bar in the Needs panel.
    Need,
    /// A skill's label in the Job panel.
    JobSkill,
    /// One of the Job panel's left-column gadgets.
    JobGadget,
    Other,
}

/// How far a Buy Back button reaches left of the strip: the original puts
/// it at x -2 in the strip's panel, centred down it (`0x50704a..0x507070`).
const BUY_BACK_OVERHANG: i32 = 2;

/// A pair of sibling controls the original lays over each other, the
/// overlap's exact size, and where the positions come from.
struct NativeOverlap {
    a: Key,
    b: Key,
    /// The largest `[width, height]` the two rectangles share.
    most: [i32; 2],
    source: &'static str,
}

/// The overlaps the original has. Every overlap the sweep finds must be
/// one of these and no larger.
const NATIVE_OVERLAPS: [NativeOverlap; 9] = [
    NativeOverlap {
        a: Key::Button(id::ROTATE_RIGHT),
        b: Key::Button(id::ZOOM_IN),
        most: [10, 5],
        source: "27x27 rotate at 0x6f45f8 (9, 127) under zoom in at 0x6f45e8 (26, 105)",
    },
    NativeOverlap {
        a: Key::Button(id::ROTATE_LEFT),
        b: Key::Button(id::ZOOM_IN),
        most: [10, 5],
        source: "27x27 rotate at 0x6f45f0 (43, 127) under zoom in at 0x6f45e8 (26, 105)",
    },
    NativeOverlap {
        a: Key::Button(id::ROTATE_RIGHT),
        b: Key::Button(id::ZOOM_OUT),
        most: [10, 5],
        source: "27x27 rotate at 0x6f45f8 (9, 127) over zoom out at 0x6f45e0 (26, 149)",
    },
    NativeOverlap {
        a: Key::Button(id::ROTATE_LEFT),
        b: Key::Button(id::ZOOM_OUT),
        most: [10, 5],
        source: "27x27 rotate at 0x6f45f0 (43, 127) over zoom out at 0x6f45e0 (26, 149)",
    },
    NativeOverlap {
        a: Key::Button(options::id::CHECKBOX),
        b: Key::Button(options::id::CHECKBOX),
        most: [20, 1],
        source: "21-high checkboxes 20 apart: UIText.iff STR# 145 steps \"(200;20)\"",
    },
    NativeOverlap {
        a: Key::Need,
        b: Key::Need,
        most: [100, 1],
        source: "100x20 need controls 19 apart from (0, 21) (0x519a34..0x519a9e)",
    },
    NativeOverlap {
        a: Key::JobSkill,
        b: Key::JobSkill,
        most: [62, 1],
        source: "skill labels 15 apart at 0x6f4420 and its language tables; their \
                 16 px height is measured from the original's screen, not traced",
    },
    NativeOverlap {
        a: Key::JobGadget,
        b: Key::JobSkill,
        most: [5, 16],
        source: "gadgets 95 wide (0x6f4210) from x 3 (0x6f4270) reach past the skill \
                 labels' x 93 (0x6f4420)",
    },
    NativeOverlap {
        a: Key::Help(OptionsHelp::InterfaceEffects),
        b: Key::Help(OptionsHelp::CharacterDetail),
        most: [12, 6],
        source: "left labels from STR# 145 \"(275;9)\" step 20, right labels \
                 right-aligned to (480, 0x514a77..0x514af0), each box its text's width",
    },
];

fn intersection(a: Rect, b: Rect) -> Option<[i32; 2]> {
    let w = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let h = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    (w > 0 && h > 0).then_some([w, h])
}

/// Checks no two of `controls` overlap beyond [`NATIVE_OVERLAPS`].
fn assert_apart(context: &str, controls: &[Control], bad: &mut Vec<String>) {
    for (i, a) in controls.iter().enumerate() {
        for b in &controls[i + 1..] {
            let Some(shared) = intersection(a.rect, b.rect) else {
                continue;
            };
            let native = NATIVE_OVERLAPS
                .iter()
                .find(|n| (n.a == a.key && n.b == b.key) || (n.a == b.key && n.b == a.key));
            match native {
                Some(n) if shared[0] <= n.most[0] && shared[1] <= n.most[1] => {}
                Some(n) => bad.push(format!(
                    "{context}: {} and {} share {shared:?}, more than the native {:?} ({})",
                    a.name, b.name, n.most, n.source
                )),
                None => bad.push(format!(
                    "{context}: {} {:?} overlaps {} {:?}",
                    a.name, a.rect, b.name, b.rect
                )),
            }
        }
    }
}

fn assert_inside(context: &str, controls: &[Control], parent: Rect, bad: &mut Vec<String>) {
    for c in controls {
        let r = c.rect;
        let left = if c.key == Key::BuyBack {
            parent.x - BUY_BACK_OVERHANG
        } else {
            parent.x
        };
        if r.x < left
            || r.y < parent.y
            || r.x + r.width > parent.x + parent.width
            || r.y + r.height > parent.y + parent.height
        {
            bad.push(format!("{context}: {} {r:?} leaves {parent:?}", c.name));
        }
    }
}

/// A household of two adults and a child, the first adult selected, so
/// every Live panel lays out its interior.
fn snapshot() -> Snapshot {
    let mut world = sims_sim::World::empty();
    world.budget.funds = 2500;
    let mut snapshot = Snapshot::read(&world, &[]);
    snapshot.show_money = true;
    snapshot.residential = true;
    snapshot.residents = [(21, false), (18, false), (16, true)]
        .into_iter()
        .map(|(object, child)| Resident {
            object,
            guid: u32::from(object),
            motives: [50.; 16],
            personality: [500; 5],
            zodiac: Some(3),
            skills: [300; 6],
            job: [0; 2],
            has_career: false,
            needs: [0; 6],
            child,
            school_age: child,
            female: false,
            pet: false,
            pet_kind: None,
            performance: 0,
            school_grade: String::new(),
            fame_score: 0,
            fame_level: 0,
            fame_title: String::new(),
            fame_needs: [0; 6],
            fame_friends_text: String::new(),
            work: Work::default(),
            interests: [500; 19],
            portrait_words: [0; 2],
            sign_word: 3,
        })
        .collect();
    snapshot.selected = Some(21);
    snapshot
}

/// The HUD views the sweep lays out: each live panel, the edit modes and
/// each Options tab.
fn hud_views() -> Vec<(String, Controls)> {
    let mut views = Vec::new();
    for panel in [
        None,
        Some(Panel::Needs),
        Some(Panel::Personality),
        Some(Panel::Job),
        Some(Panel::Relationships),
        Some(Panel::House),
        Some(Panel::Interests),
        Some(Panel::Gifts),
    ] {
        views.push((
            format!("live {panel:?}"),
            Controls {
                mode: Mode::Live,
                expanded: true,
                panel,
                ..Controls::default()
            },
        ));
    }
    // An adult's 15 interests take three pages at 800 px, two at 1024.
    for page in 1..3 {
        views.push((
            format!("live Interests page {page}"),
            Controls {
                mode: Mode::Live,
                expanded: true,
                panel: Some(Panel::Interests),
                interests_page: page,
                ..Controls::default()
            },
        ));
    }
    for mode in [Mode::Buy, Mode::Build] {
        views.push((
            format!("{mode:?}"),
            Controls {
                mode,
                expanded: true,
                ..Controls::default()
            },
        ));
    }
    for tab in [
        None,
        Some(OptionsTab::Graphics),
        Some(OptionsTab::Sound),
        Some(OptionsTab::Play),
    ] {
        views.push((
            format!("options {tab:?}"),
            Controls {
                mode: Mode::Options,
                expanded: true,
                options: OptionsState {
                    tab,
                    ..OptionsState::default()
                },
                ..Controls::default()
            },
        ));
    }
    views
}

fn hud_controls(items: &[Item]) -> Vec<Control> {
    items
        .iter()
        .filter(|item| item.command.is_some())
        .map(|item| {
            let (key, art, cells, cell) = match item.kind {
                // `hud::draw` draws a selected button's cell 1 at rest.
                Kind::Button {
                    id,
                    cells,
                    selected,
                } => (Key::Button(id), Some(id), cells, u32::from(selected)),
                // `options::draw_toggle` cuts six cells, 1 when checked.
                Kind::Toggle { id, checked } => (Key::Button(id), Some(id), 6, u32::from(checked)),
                _ => match item.command {
                    Some(Command::OptionsHelp(help)) => (Key::Help(help), None, 1, 0),
                    Some(Command::Help(Help::Need { .. })) => (Key::Need, None, 1, 0),
                    Some(Command::Help(Help::JobSkill(_))) => (Key::JobSkill, None, 1, 0),
                    Some(Command::Help(Help::JobGadget(_))) => (Key::JobGadget, None, 1, 0),
                    _ => (Key::Other, None, 1, 0),
                },
            };
            let name: String = format!("{:?}", item.kind).chars().take(48).collect();
            Control {
                name,
                rect: item.rect,
                art,
                cells,
                cell,
                fitted: false,
                key,
            }
        })
        .collect()
}

/// The cell a Buy or Build button draws at rest (`buy::draw`,
/// `build::draw`): 3 disabled, 1 selected, else 0.
fn resting_cell(selected: bool, enabled: bool) -> u32 {
    if !enabled { 3 } else { u32::from(selected) }
}

fn buy_controls(layout: &buy::BuyLayout) -> Vec<Control> {
    layout
        .widgets
        .iter()
        .map(|w| match w.kind {
            BuyWidgetKind::Button {
                id,
                selected,
                enabled,
            } => Control {
                name: format!("buy button {id} ({:?})", w.command),
                rect: w.rect,
                art: Some(id),
                cells: 4,
                cell: resting_cell(selected, enabled),
                fitted: false,
                key: if w.command == Some(Command::BuyBack) {
                    Key::BuyBack
                } else {
                    Key::Button(id)
                },
            },
            BuyWidgetKind::Slot { .. } => Control {
                name: format!("buy slot ({:?})", w.command),
                rect: w.rect,
                art: None,
                cells: 1,
                cell: 0,
                fitted: false,
                key: Key::Other,
            },
        })
        .collect()
}

fn build_controls(layout: &build::BuildLayout) -> Vec<Control> {
    let mut controls: Vec<Control> = layout
        .widgets
        .iter()
        .map(|w| match w.kind {
            build::BuildWidgetKind::Button {
                id,
                selected,
                enabled,
            } => Control {
                name: format!("build button {id}"),
                rect: w.rect,
                art: Some(id),
                cells: 4,
                cell: resting_cell(selected, enabled),
                fitted: false,
                key: Key::Button(id),
            },
            build::BuildWidgetKind::Slot { item, .. } => Control {
                name: format!("build slot {item:?}"),
                rect: w.rect,
                art: None,
                cells: 1,
                cell: 0,
                fitted: false,
                key: Key::Other,
            },
        })
        .collect();
    controls.extend(layout.subtools.iter().map(|s| Control {
        name: format!("build subtool {:?}", s.action),
        rect: s.rect,
        art: s.resource_id,
        cells: 4,
        cell: 0,
        fitted: true,
        key: Key::Other,
    }));
    controls
}

fn camera_controls(layout: &CameraLayout) -> Vec<Control> {
    layout
        .buttons
        .iter()
        .map(|b| Control {
            name: format!("camera {:?}", b.button),
            rect: b.rect,
            art: Some(b.button.art_id()),
            cells: 4,
            cell: 0,
            fitted: false,
            key: Key::Button(b.button.art_id()),
        })
        .collect()
}

fn strip_rect(size: [i32; 2]) -> Rect {
    Rect::new(CLUSTER[0], size[1] - STRIP, size[0] - CLUSTER[0], STRIP)
}

/// The Buy layout of `view` at `size`, at the root or in `category`.
fn buy_layout(
    size: [i32; 2],
    catalog: &BuyCatalog,
    art: &Art,
    view: (buy::BuyZone, BuySort),
    category: Option<usize>,
) -> buy::BuyLayout {
    buy_page(size, catalog, art, view, category, 0)
}

/// [`buy_layout`] on `page` of the items.
fn buy_page(
    size: [i32; 2],
    catalog: &BuyCatalog,
    art: &Art,
    view: (buy::BuyZone, BuySort),
    category: Option<usize>,
    page: usize,
) -> buy::BuyLayout {
    let mut state = BuyState::default();
    state.set_zone(view.0);
    state.sort = view.1;
    state.category = category;
    state.page = page;
    buy::layout(size, catalog, &state, art, 50_000)
}

/// A Buy catalog of 120 items in every category and subcategory of every
/// zone, enough for several pages everywhere.
fn paged_buy_catalog() -> BuyCatalog {
    BuyCatalog::from_items(
        (0..120)
            .map(|n| BuyItem {
                guid: 0x1000 + n,
                price: 100,
                name: format!("item {n}"),
                description: String::new(),
                room_sort: 0xff,
                function_sort: 0xff,
                function_subsort: 0xff,
                downtown_sort: 0xff,
                vacation_sort: 0xff,
                community_sort: 0xff,
                studio_sort: 0xff,
                magic_sort: 0xff,
                build_mode_type: 0,
                ratings: [0; 7],
                skill_flags: 0,
                usage_restriction: None,
                group_activity: false,
            })
            .collect(),
    )
}

/// Each Buy catalog's buttons stand at that catalog's own points
/// (`0x506765`): the root at its root table's column points, each
/// category's subcategories at its subcategory table's.
#[test]
fn buy_buttons_take_their_catalogs_own_points() {
    let art = Art::default();
    let catalog = BuyCatalog::default();
    for size in SIZES {
        let strip_y = size[1] - STRIP;
        for view in BUY_VIEWS {
            let table = view.0.catalog(view.1);
            let columns: Vec<usize> = if view.0 == buy::BuyZone::Residential {
                (0..8).collect()
            } else {
                view.0.root_columns()
            };
            let root = buy_layout(size, &catalog, &art, view, None);
            let mut origins = Vec::new();
            for w in &root.widgets {
                if let Some(Command::BuyCategory(i)) = w.command {
                    let [x, y] = ROOT_POSITIONS[table][columns[i]];
                    assert_eq!(
                        [w.rect.x, w.rect.y],
                        [x, strip_y + y],
                        "{view:?} root {i} at {size:?}"
                    );
                    origins.push([x, y]);
                }
            }
            assert_eq!(origins.len(), columns.len(), "{view:?} roots at {size:?}");
            for category in 0..view.0.category_count() {
                let layout = buy_layout(size, &catalog, &art, view, Some(category));
                let mut seen = 0;
                for w in &layout.widgets {
                    if let Some(Command::BuySubcategory(sub)) = w.command {
                        let [x, y] = SUBCATEGORY_POSITIONS[table][sub];
                        assert_eq!(
                            [w.rect.x, w.rect.y],
                            [x, strip_y + y],
                            "{view:?} category {category} subcategory {sub} at {size:?}"
                        );
                        seen += 1;
                    }
                }
                assert!(
                    seen >= 4,
                    "{view:?} category {category}: {seen} subcategories"
                );
            }
        }
    }
    // Every root point sits inside the strip's bevel, right of the
    // cluster, and no two roots of a catalog come closer than 30 px.
    for (table, points) in ROOT_POSITIONS.iter().enumerate() {
        for (i, a) in points.iter().enumerate() {
            assert!(
                a[0] > CLUSTER[0] && (1..=STRIP - 36).contains(&a[1]),
                "root table {table} column {i} at {a:?}"
            );
            for b in &points[i + 1..] {
                let apart = (a[0] - b[0]).abs().max((a[1] - b[1]).abs());
                assert!(apart >= 30, "root table {table}: {a:?} and {b:?}");
            }
        }
    }
}

/// Every HUD view, Buy catalog, Build tool and Camera strip keeps its
/// controls inside the screen or strip and apart, page by page, at each
/// screen size, without art.
#[test]
fn controls_stay_inside_and_apart_without_art() {
    let mut bad = Vec::new();
    let build_catalog = BuildCatalog::default().with_roof_patterns(&ROOF_STEMS);
    let pages = sweep(
        &Art::default(),
        &paged_buy_catalog(),
        &build_catalog,
        "no art",
        &mut bad,
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // The fixtures page: every Buy category, and the Roof tool.
    assert!(pages.buy_categories_paged >= 3 * 5, "{pages:?}");
    assert_eq!(pages.roof_paged, SIZES.len(), "{pages:?}");
}

/// How many layouts the sweep found paged, to show the fixtures reach
/// the arrows.
#[derive(Debug, Default)]
struct Paged {
    buy_categories_paged: usize,
    build_tools_paged: usize,
    roof_paged: usize,
}

/// Checks one layout's page arrows: previous on every page but the first,
/// next on every page but the last, and no others.
fn check_arrows(
    context: &str,
    page: usize,
    pages: usize,
    arrows: [bool; 2],
    bad: &mut Vec<String>,
) {
    let want = [page > 0, page + 1 < pages];
    if arrows != want {
        bad.push(format!(
            "{context}: page {page} of {pages} shows arrows {arrows:?}, wants {want:?}"
        ));
    }
}

/// The sweep. With the strip's art loaded it also checks each layout's
/// opaque art ([`assert_art_inside_and_apart`]).
fn sweep(
    art: &Art,
    buy_catalog: &BuyCatalog,
    build_catalog: &BuildCatalog,
    tag: &str,
    bad: &mut Vec<String>,
) -> Paged {
    let real_art = art.image(id::STRIP).is_some();
    let snapshot = snapshot();
    let texts = OptionsTexts::default();
    let mut paged = Paged::default();
    for size in SIZES {
        let screen = Rect::new(0, 0, size[0], size[1]);
        let strip = strip_rect(size);
        let check = |context: &str, controls: &[Control], parent: Rect, bad: &mut Vec<String>| {
            assert_inside(context, controls, parent, bad);
            assert_apart(context, controls, bad);
            if real_art {
                assert_art_inside_and_apart(context, controls, art, strip, bad);
            }
        };
        let (mut first_page, mut interest_pages) = (0, [false; 2]);
        for (view, controls) in hud_views() {
            let mut items = hud::layout_with_options(size, &snapshot, &controls, &texts, Some(art));
            // The game fits the items to their text and art before use.
            hud::fit(&mut items, art, &Texts::default(), &Faces::default());
            if controls.panel == Some(Panel::Interests) {
                for item in &items {
                    match item.command {
                        Some(Command::Help(Help::Interest(_))) if controls.interests_page == 0 => {
                            first_page += 1
                        }
                        Some(Command::InterestsPage(page)) => {
                            interest_pages[usize::from(page > controls.interests_page)] = true;
                        }
                        _ => {}
                    }
                }
            }
            let all = hud_controls(&items);
            let context = format!("{tag} {size:?} hud {view}");
            assert_inside(&context, &all, screen, bad);
            assert_apart(&context, &all, bad);
            // Whatever stands right of the cluster belongs to the strip.
            let in_strip: Vec<Control> = all.into_iter().filter(|c| c.rect.x >= strip.x).collect();
            assert_inside(&context, &in_strip, strip, bad);
            if real_art {
                assert_art_inside_and_apart(&context, &in_strip, art, strip, bad);
            }
        }
        // Every interest on one page, or arrows both ways across pages.
        if !(first_page == 15 || (first_page >= 6 && interest_pages == [true; 2])) {
            bad.push(format!(
                "{tag} {size:?}: {first_page} interest cells, page arrows {interest_pages:?}"
            ));
        }
        for view in BUY_VIEWS {
            for category in std::iter::once(None).chain((0..view.0.category_count()).map(Some)) {
                let pages = buy_layout(size, buy_catalog, art, view, category)
                    .total_pages
                    .max(1);
                paged.buy_categories_paged += usize::from(category.is_some() && pages > 1);
                for page in 0..pages {
                    let layout = buy_page(size, buy_catalog, art, view, category, page);
                    let mut controls = buy_controls(&layout);
                    let context = format!("{tag} {size:?} buy {view:?} {category:?} page {page}");
                    // Without the strip's art the Buy buttons fall back to
                    // 36 px squares the native points were not made for:
                    // only the catalog slots are checked then.
                    if !real_art {
                        controls.retain(|c| c.name.starts_with("buy slot"));
                    }
                    check(&context, &controls, strip, bad);
                    let arrow = |step| {
                        layout
                            .widgets
                            .iter()
                            .any(|w| w.command == Some(Command::BuyPage(step)))
                    };
                    check_arrows(&context, page, pages, [arrow(-1), arrow(1)], bad);
                }
            }
        }
        for tool in BUILD_TOOLS {
            let state = |page| BuildState {
                tool,
                page,
                ..BuildState::default()
            };
            let layout = |page| {
                build::layout(
                    size,
                    build_catalog,
                    &state(page),
                    art,
                    5000,
                    true,
                    true,
                    None,
                )
            };
            let pages = layout(0).total_pages.max(1);
            paged.build_tools_paged += usize::from(pages > 1);
            paged.roof_paged += usize::from(pages > 1 && tool == Some(BuildTool::Roof));
            for page in 0..pages {
                let layout = layout(page);
                let context = format!("{tag} {size:?} build {tool:?} page {page}");
                check(&context, &build_controls(&layout), strip, bad);
                let arrow = |step| {
                    layout
                        .widgets
                        .iter()
                        .any(|w| w.command == Some(Command::BuildPage(step)))
                };
                check_arrows(&context, page, pages, [arrow(-1), arrow(1)], bad);
            }
        }
        let layout = CameraLayout::compute(
            strip,
            &CameraState::default(),
            &CameraStrings::default(),
            art,
        );
        check(
            &format!("{tag} {size:?} camera"),
            &camera_controls(&layout),
            strip,
            bad,
        );
    }
    paged
}

/// Where `control`'s resting art is opaque on screen, drawn as its strip
/// draws it (`build::draw` fits subtool art into its cell).
fn opaque_bounds(art: &Art, control: &Control) -> Option<Rect> {
    let cell = art.cell(control.art?, control.cells, control.cell)?;
    let [x0, y0, x1, y1] = bounds(&cell)?;
    let rect = control.rect;
    let (w, h) = (cell.width as i32, cell.height as i32);
    if !control.fitted {
        return Some(Rect::new(rect.x + x0, rect.y + y0, x1 - x0, y1 - y0));
    }
    // `draw_image_fitted`: centred when it fits, else scaled to fit.
    let (dw, dh) = if w <= rect.width && h <= rect.height {
        (w, h)
    } else {
        let scale = (rect.width as f32 / w as f32).min(rect.height as f32 / h as f32);
        (
            ((w as f32 * scale).round() as i32).clamp(1, rect.width),
            ((h as f32 * scale).round() as i32).clamp(1, rect.height),
        )
    };
    let [ox, oy] = [
        rect.x + (rect.width - dw) / 2,
        rect.y + (rect.height - dh) / 2,
    ];
    let [sx0, sy0] = [x0 * dw / w, y0 * dh / h];
    let [sx1, sy1] = [(x1 * dw + w - 1) / w, (y1 * dh + h - 1) / h];
    Some(Rect::new(ox + sx0, oy + sy0, sx1 - sx0, sy1 - sy0))
}

fn bounds(image: &Image) -> Option<[i32; 4]> {
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, -1, -1);
    for y in 0..image.height {
        for x in 0..image.width {
            if image.rgba[((y * image.width + x) * 4 + 3) as usize] > 0 {
                x0 = x0.min(x as i32);
                y0 = y0.min(y as i32);
                x1 = x1.max(x as i32);
                y1 = y1.max(y as i32);
            }
        }
    }
    (x1 >= 0).then_some([x0, y0, x1 + 1, y1 + 1])
}

/// The strip's bevel: art inside the strip keeps this far from its top
/// and bottom edges (`STRIP_ART`, 4910, lights its top 4 rows and darkens
/// its bottom 4).
const BEVEL: i32 = 4;

/// Art the original itself draws into the bevel: `(resource, first row
/// allowed, rows allowed below, source)`.
const NATIVE_BEVEL: [(i32, i32, i32, &str); 2] = [
    (
        buy::FUNC_CAT_BMPS[2],
        2,
        BEVEL,
        "by-function column 2 at 0x6f3550 (322, 1)",
    ),
    (
        id::EVERYONE,
        BEVEL,
        3,
        "fourth relationship list button: font 6's height + 1, then each \
         20 px button a pixel below the last (0x51dd1d..0x51ddde), so y 77",
    ),
];

/// Checks each control's opaque art sits inside the strip's bevel and
/// clear of its siblings' art.
fn assert_art_inside_and_apart(
    context: &str,
    controls: &[Control],
    art: &Art,
    strip: Rect,
    bad: &mut Vec<String>,
) {
    let opaque: Vec<Control> = controls
        .iter()
        .filter_map(|c| {
            let rect = opaque_bounds(art, c)?;
            Some(Control { rect, ..c.clone() })
        })
        .collect();
    for c in &opaque {
        let r = c.rect;
        if r.y < strip.y || r.y + r.height > strip.y + strip.height {
            bad.push(format!(
                "{context}: {}'s art {r:?} leaves the strip",
                c.name
            ));
            continue;
        }
        let [top, bottom] = NATIVE_BEVEL
            .iter()
            .find(|n| Some(n.0) == c.art)
            .map_or([BEVEL; 2], |n| [n.1, n.2]);
        if r.y < strip.y + top || r.y + r.height > strip.y + strip.height - bottom {
            bad.push(format!(
                "{context}: {}'s art {:?} rows {}..{} cross the bevel",
                c.name,
                r,
                r.y - strip.y,
                r.y + r.height - strip.y
            ));
        }
    }
    assert_apart(context, &opaque, bad);
}

/// With the install's art and catalogs: every control is apart, and
/// every strip control's opaque art sits inside the strip's bevel and
/// clear of its siblings' art, page by page, across every Buy catalog,
/// Build tool, Camera, Options tab and live panel.
#[test]
fn art_stays_inside_the_bevel_and_apart() {
    let Some(root) = common::install_root() else {
        return;
    };
    let install = Install::detect(&root).unwrap();
    let index = Index::build(&install).unwrap();
    let catalog = Catalog::build(&index).unwrap();
    let ui = UiGraphics::open(&install).unwrap();
    let mut art = Art::load(&ui, US_ENGLISH, &hud::RESOURCES).unwrap();
    for id in build::resource_ids()
        .into_iter()
        .chain(camera::RESOURCES)
        .chain(options::RESOURCES)
        .chain(buy::resource_ids())
    {
        art.load_optional(&ui, US_ENGLISH, id);
    }
    let buy_catalog = BuyCatalog::load(&index, &catalog);
    // The Build catalog as the game loads it (`sims-game`'s
    // `ensure_build_catalog`): built-in floors and wallpapers, plug-ins,
    // and the install's roof patterns.
    let assets = Assets::new(&install, index, catalog).unwrap();
    let build_catalog = BuildCatalog::load(
        &install,
        assets.index(),
        assets.catalog(),
        &assets.builtin_floor_ids(),
        &assets.builtin_wall_ids(),
        assets.floor_plugins(),
        assets.wall_plugins(),
    );
    let mut bad = Vec::new();
    let pages = sweep(&art, &buy_catalog, &build_catalog, "art", &mut bad);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // The install's catalogs page most Buy categories and the ordinary
    // Build tools, Floor and Wallpaper among them.
    assert!(pages.buy_categories_paged >= 3 * 20, "{pages:?}");
    assert!(pages.build_tools_paged >= 3 * 6, "{pages:?}");
    for tool in [BuildTool::Floor, BuildTool::Wallpaper] {
        assert!(build_catalog.items_for(tool).len() > 20, "{tool:?}");
    }
}

/// Build Mode keeps its controls apart when the art is larger than the
/// original's: the procedural art's 36 px roof pitch buttons fall back to
/// a fitted stack instead of the native tops; a previous-page arrow
/// wider than the 12 px before the grid moves left of it rather than
/// turning the strip compact (the tools stay where a 9 px arrow leaves
/// them); and on the Roof tool such an arrow still shows on later pages.
#[test]
fn build_fits_art_larger_than_the_originals() {
    let catalog = BuildCatalog::default().with_roof_patterns(&ROOF_STEMS);
    let roof = |page| BuildState {
        tool: Some(BuildTool::Roof),
        page,
        ..BuildState::default()
    };
    let procedural = Art::clean_room_procedural();
    let mut bad = Vec::new();
    for size in SIZES {
        let layout = build::layout(
            size,
            &catalog,
            &roof(0),
            &procedural,
            5000,
            true,
            true,
            None,
        );
        let pitches: Vec<Control> = build_controls(&layout)
            .into_iter()
            .filter(|c| c.name.contains("RoofPitch"))
            .collect();
        assert_eq!(pitches.len(), 4, "{size:?} roof pitches");
        assert_apart(&format!("procedural {size:?} roof"), &pitches, &mut bad);
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));

    // A previous-page arrow wider than the 12 px before the grid.
    let arrow = |w: u32| {
        let mut art = Art::default();
        art.insert(
            build::id::PREV_ARROW,
            Image {
                width: 4 * w,
                height: 49,
                rgba: vec![255; (4 * w * 49 * 4) as usize],
            },
        );
        art
    };
    let terrain = BuildState {
        tool: Some(BuildTool::Terrain),
        ..BuildState::default()
    };
    let tools = |art: &Art| -> Vec<Rect> {
        build::layout([800, 600], &catalog, &terrain, art, 5000, true, true, None)
            .widgets
            .iter()
            .filter(|w| matches!(w.command, Some(Command::BuildTool(_))))
            .map(|w| w.rect)
            .collect()
    };
    assert_eq!(tools(&Art::default()).len(), 12);
    assert_eq!(
        tools(&arrow(13)),
        tools(&Art::default()),
        "a 13 px arrow moved the tools"
    );
    // On the Roof tool's later pages the wider arrow still shows, clear of
    // the pitch buttons and the patterns.
    for w in [13, 20] {
        let art = arrow(w);
        for size in SIZES {
            let layout = build::layout(size, &catalog, &roof(1), &art, 5000, true, true, None);
            let context = format!("{w} px arrow {size:?} roof page 1");
            assert!(
                layout
                    .widgets
                    .iter()
                    .any(|wd| wd.command == Some(Command::BuildPage(-1))),
                "{context}: no previous-page arrow"
            );
            assert_apart(&context, &build_controls(&layout), &mut bad);
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The Interests pages hold as many columns as fit between the grid's
/// native left edge (`0x51f72b..0x51f742`) and the next-page arrow: at
/// 912 px, three, which a page size reckoned from an older, wider inset
/// cut to two.
#[test]
fn interests_pages_fill_the_columns_that_fit() {
    let snapshot = snapshot();
    let controls = Controls {
        mode: Mode::Live,
        expanded: true,
        panel: Some(Panel::Interests),
        ..Controls::default()
    };
    for (size, cells) in [([800, 600], 6), ([912, 684], 9), ([1024, 768], 9)] {
        let items =
            hud::layout_with_options(size, &snapshot, &controls, &OptionsTexts::default(), None);
        let shown: Vec<Rect> = items
            .iter()
            .filter(|item| matches!(item.command, Some(Command::Help(Help::Interest(_)))))
            .map(|item| item.rect)
            .collect();
        assert_eq!(shown.len(), cells, "{size:?}");
        let next = items
            .iter()
            .find(|item| item.command == Some(Command::InterestsPage(1)))
            .expect("next-page arrow");
        let right = shown.iter().map(|r| r.x + r.width).max().unwrap();
        assert!(
            right <= next.rect.x,
            "{size:?}: cells to {right}, arrow at {:?}",
            next.rect
        );
    }
}
