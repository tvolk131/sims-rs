//! The panel's resource ids (`UIGraphics/Res_CPanel.h`).

/// Background patch (`kBackPatch`, `CPanel/Backgrounds/BackPatch.bmp`, `52×100`)
/// drawn at `(168, height - 100)` behind `CLUSTER` whenever the bottom strip
/// is expanded (`0x50a19b`, `0x50a5e0..0x50a619`, `0x6f3630 = (168, 50)`).
pub const BACK_PATCH: i32 = 2036;
pub const CLUSTER: i32 = 2037;
pub const STRIP: i32 = 4910;
pub const GAUGE: i32 = 4911;
pub const LIVE: i32 = 2010;
pub const BUY: i32 = 2008;
pub const BUILD: i32 = 2003;
pub const OPTIONS: i32 = 2009;
pub const ROTATE_RIGHT: i32 = 2011;
pub const ROTATE_LEFT: i32 = 2012;
pub const ZOOM_IN: i32 = 2013;
pub const ZOOM_OUT: i32 = 2014;
pub const FLOOR_DOWN: i32 = 2023;
pub const FLOOR_UP: i32 = 2024;
pub const PAUSE: i32 = 2026;
pub const WALLS_DOWN: i32 = 2007;
pub const CUTAWAY: i32 = 2004;
pub const WALLS_UP: i32 = 2006;
pub const ROOF: i32 = 2025;
pub const PHOTO: i32 = 2034;
pub const NEEDS: i32 = 4500;
pub const PERSONALITY: i32 = 4501;
pub const HOUSE: i32 = 4502;
pub const JOB: i32 = 4503;
pub const RELATIONSHIPS: i32 = 4504;
pub const INTERESTS: i32 = 4505;
pub const GREEN_BARS: i32 = 4506;
pub const GIFTS: i32 = 4507;
pub const RED_BARS: i32 = 4510;
/// A personality bar, full and empty (0x520f67).
pub const TRAIT_FULL: i32 = 4900;
pub const TRAIT_EMPTY: i32 = 4903;
/// A skill bar, full and empty, in a western language (0x52f356).
pub const SKILL_FULL: i32 = 4901;
pub const SKILL_EMPTY: i32 = 4920;
/// The house panel's empty rating bar (0x52dd4e); its full one is
/// [`TRAIT_FULL`].
pub const RATING_EMPTY: i32 = 4919;
/// The job panel's career icons, and the salary's, performance's and
/// friends' icons (0x52fc27, 0x66dfdc).
pub const CAREERS: i32 = 4902;
pub const SALARY: i32 = 4981;
pub const PERFORMANCE: i32 = 4982;
pub const FRIENDS_NEEDED: i32 = 4983;
/// The relationship panel's page arrows (0x5193d6) and list buttons,
/// in the panel's order (0x51a5ba).
pub const PAGE_BACK: i32 = 100;
pub const PAGE_ON: i32 = 101;
pub const FAMILY: i32 = 4108;
pub const FRIENDS: i32 = 4109;
pub const STARS: i32 = 4111;
pub const EVERYONE: i32 = 4110;
/// A relationship's icons: friends, and the two hearts (0x5281cb).
pub const FRIENDS_ICON: i32 = 4105;
pub const PINK_HEART: i32 = 4106;
pub const RED_HEART: i32 = 4107;
pub const TEMPLATE: i32 = crate::household::TEMPLATE;
pub const NORMAL: i32 = 4705;
pub const FAST: i32 = 4706;
pub const ULTRA: i32 = 4707;
pub const LIVE_TRIM: i32 = 4803;
pub const BUY_TRIM: i32 = 4804;
pub const BUILD_TRIM: i32 = 4805;
pub const OPTIONS_TRIM: i32 = 4806;
/// The cluster's `?` help button (`kHelpBtn`, `0x538f41`).
pub const HELP: i32 = 4993;
/// Needs & Pet Needs Social help balloon icon (`kSocialPopupIcon`, `0xea6`,
/// `0x51974c`, `0x51995d`).
pub const SOCIAL_POPUP: i32 = 3750;
/// Career & School help balloon icon strip (`kJobPopupComposite`, `0x1329`,
/// 22 rows of 84x63; row 11 is School for Report Card at `0x530a7b(0xb)`).
pub const JOB_POPUP: i32 = 4905;
/// Superstar / Fame panel art (`0x52bbeb..0x52bc7c`, `0x66daac`):
/// full and empty 5-star bars (`80x16`), friend starpower smiley button
/// (`88x20`, 4 cells), and fame-level help balloon bitmaps (`0x11..=0x13`).
pub const FAME_RUNWAY: i32 = 278;
pub const FAME_MOVIE_SET: i32 = 279;
pub const FAME_MUSIC_VIDEO: i32 = 280;
pub const FAME_BAR_FULL: i32 = 4822;
pub const FAME_BAR_EMPTY: i32 = 4823;
pub const FAME_FRIENDS: i32 = 4984;
/// Interests panel (`cWinInterests`, `0x50f3c0..0x50f6f0`): the 19
/// `Interest*.bmp` icons (`1600..=1618`, `75×25/26`) and the full/empty
/// 10-segment bar art (`40×16`, 4 px per point).
pub const INTEREST_ICONS: [i32; 19] = [
    1600, 1601, 1602, 1603, 1604, 1605, 1606, 1607, 1608, 1609, 1610, 1611, 1612, 1613, 1614, 1615,
    1616, 1617, 1618,
];
pub const INTEREST_BARS: i32 = 1619;
pub const INTEREST_BARS_BG: i32 = 1620;
/// Gifts / Inventory panel sort buttons (`0x51aa96..0x51ac9e`, 4 cells of
/// `20×20` each): Gift (`4112`), Magic (`4113`), and Other (`4114`).
pub const INVENTORY_GIFT_SORT: i32 = 4112;
pub const INVENTORY_MAGIC_SORT: i32 = 4113;
pub const INVENTORY_OTHER_SORT: i32 = 4114;
/// The whole-portrait replacement picture drawn over a resident whose
/// person data 86 is positive (43×43, loaded at `0x51ec49`, set on the
/// portrait at `0x51ede9..0x51ee80`).
pub const REPLACEMENT_PORTRAIT: i32 = 4908;
/// The follow marker on the followed person's portrait (loaded at
/// `0x51a082` into the panel's `+0x318`).
pub const FOLLOW_MARKER: i32 = 4601;
