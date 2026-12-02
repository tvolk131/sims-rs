//! Costume specs: which body parts a costume replaces.

/// Costume table entry for Superstar & Makin' Magic suits (`19..=60`).
pub(super) struct CostumeSpec {
    pub(super) body: Option<&'static str>,
    pub(super) body_tex: Option<&'static str>,
    pub(super) head: Option<&'static str>,
    pub(super) head_tex: Option<&'static str>,
    pub(super) hand_left: Option<&'static str>,
    pub(super) hand_right: Option<&'static str>,
}

const fn body_only(body: &'static str, body_tex: &'static str) -> CostumeSpec {
    CostumeSpec {
        body: Some(body),
        body_tex: Some(body_tex),
        head: None,
        head_tex: None,
        hand_left: None,
        hand_right: None,
    }
}

const fn full_costume(
    body: &'static str,
    body_tex: &'static str,
    head: &'static str,
    head_tex: &'static str,
    hand: &'static str,
) -> CostumeSpec {
    CostumeSpec {
        body: Some(body),
        body_tex: Some(body_tex),
        head: Some(head),
        head_tex: Some(head_tex),
        hand_left: Some(hand),
        hand_right: Some(hand),
    }
}

pub(super) fn costume_spec(suit: i16, variant: i16) -> Option<CostumeSpec> {
    match suit {
        19 => Some(body_only(
            "superstar$gaFit_movieactor1",
            "superstar$gaFit$c_movieactor1",
        )),
        20 => Some(body_only(
            "superstar$gaFit_movieactor2",
            "superstar$gaFit$c_movieactor2",
        )),
        21 => Some(body_only(
            "superstar$gaFit_movieactor3",
            "superstar$gaFit$c_movieactor3",
        )),
        22 => Some(body_only(
            "Superstar$gAfit_Doctor",
            "Superstar$gAfit$c_Doctor",
        )),
        23 => Some(body_only(
            "Superstar$gAfit_Relative",
            "Superstar$gAfit$c_Relative",
        )),
        24 => Some(body_only("Runway$gAfit_Coffee", "Runway$gAfit$c_Coffee")),
        25 => Some(body_only("Runway$gAfit_Floral", "Runway$gAfit$c_Floral")),
        26 => Some(body_only(
            "Runway$gAfit_Architectural",
            "Runway$gAfit$c_Architectural",
        )),
        27 => Some(body_only("Runway$gAfit_Formal1", "Runway$gAfit$c_Formal1")),
        28 => Some(body_only("Runway$gAfit_Formal2", "Runway$gAfit$c_Formal2")),
        29 => Some(body_only("Runway$gAfit_Formal3", "Runway$gAfit$c_Formal3")),
        30 => Some(body_only(
            "Runway$gAfit_Lingerie1",
            "Runway$gAfit$c_Lingerie1",
        )),
        31 => Some(body_only(
            "Runway$gAfit_Lingerie2",
            "Runway$gAfit$c_Lingerie2",
        )),
        32 => Some(body_only(
            "Runway$gAfit_Lingerie3",
            "Runway$gAfit$c_Lingerie3",
        )),
        33 => Some(body_only(
            "Superstar$gAfit_JumpSuit",
            "Superstar$gAfit$c_JumpSuit",
        )),
        34 => Some(body_only(
            "Superstar$gAfit_WetSuit",
            "Superstar$gAfit$c_WetSuit",
        )),
        35 => Some(body_only(
            "Superstar$gAFit_BackupDancerDance",
            "Superstar$gAFit$c_BackupDancerDance",
        )),
        36 => Some(body_only(
            "Superstar$gAfit_BackupDancerPop",
            "Superstar$gAfit$c_BackupDancerPop",
        )),
        37 => Some(body_only(
            "Superstar$gAfit_BackupDancerRock",
            "Superstar$gAfit$c_BackupDancerRock",
        )),
        38 => Some(CostumeSpec {
            body: Some("MagicMAFat_BeeKeeper"),
            body_tex: Some("MagicMAFat_BeeKeeper"),
            head: None,
            head_tex: None,
            hand_left: Some("HUA$h_BeeKeeper"),
            hand_right: Some("HUA$h_BeeKeeper"),
        }),
        39 => Some(full_costume(
            "Magic$gAFit_BlueGenie",
            "BMagic$gAFit_BlueGenie",
            "CMagic$gA_BlueGenie",
            "CMagic$gAFit_BlueGenie",
            "H$gA$h_BlueGenie",
        )),
        40 => Some(full_costume(
            "MagicMAFit_Minotaur",
            "BMagicMAFit_Minotaur",
            "CMagicMAFit_Minotaur",
            "CMagicMAFit_Minotaur",
            "HMA$h_Minotaur",
        )),
        41 => Some(body_only(
            "Magic$gAFit_Spookshow",
            "Magic$gAFit$c_Spookshow",
        )),
        42 => Some(body_only("Magic$gAFit_SideShow", "Magic$gAFit$c_SideShow")),
        43 => Some(full_costume(
            "MagicFAFit_Vampire",
            "MagicFAFit_Vampire",
            "CMagicFAFit_Vampire",
            "CMagicFAFit_Vampire",
            "HFA$h_Vampire",
        )),
        44 => Some(full_costume(
            "Magic$gAFit_Werewolf",
            "Magic$gAFit_Werewolf",
            "CMagic$gAFit_Werewolf",
            "CMagic$gAFit_Werewolf",
            "HMA$h_Werewolf",
        )),
        45 => Some(full_costume(
            "MagicMAFit_Headless",
            "MagicMAFit_Headless",
            "CMagicMA_Headless",
            "CMagicMA_Headless",
            "HUA$h_Headless",
        )),
        46 => Some(full_costume(
            "MagicMAFat_Troll",
            "MagicMAFat_Troll",
            "CMagicMAFat_Troll",
            "CMagicMAFat_Troll",
            "HUA$h_Troll",
        )),
        47 => Some(full_costume(
            "MagicMAFat_Hunchback",
            "MagicMAFat_Hunchback",
            "CMagicMAFat_Hunchback",
            "CMagicMAFat_Hunchback",
            "HUA$h_Hunchback",
        )),
        48 => Some(full_costume(
            "Magic$gAFit_Sorcerer",
            "Magic$gAFit_Sorcerer",
            "CMagic$gAFit_Sorcerer",
            "CMagic$gAFit_Sorcerer",
            "HMA$h_Sorcerer",
        )),
        49 => Some(full_costume(
            "MagicFAFit_Witch",
            "MagicFAFit_Witch",
            "CMagicFAFit_Witch",
            "CMagicFAFit_Witch",
            "HUA$h_Hunchback",
        )),
        50 => Some(full_costume(
            "MagicFAFat_Ogress",
            "BMagicFAFat_Ogress",
            "CMagicFAFat_Ogress",
            "CMagicFAFat_Ogress",
            "HFA$h_Ogress",
        )),
        51 => Some(full_costume(
            "MagicFASkn_Crone",
            "BMagicFASkn_Crone",
            "CMagicFASkn_Crone",
            "CMagicFASkn_Crone",
            "HFA$h_Crone",
        )),
        52 => Some(full_costume(
            "MagicFASkn_Nymph",
            "BMagicFASkn_Nymph",
            "CMagicFASkn_Nymph",
            "CMagicFASkn_Nymph",
            "HUA$h_Nymph",
        )),
        53 => Some(full_costume(
            "MagicMCChd_Goblin",
            "MagicMCChd_Goblin",
            "CMagicMCChd_Goblin",
            "CMagicMCChd_Goblin",
            "HUC$h_Goblin",
        )),
        54 => Some(full_costume(
            "MagicFCChd_WizardGirl",
            "MagicFCChd_WizardGirl",
            "CMagicFC_WizardGirl",
            "CMagicFC_WizardGirl",
            "HFC$h_WizardGirl",
        )),
        55 | 56 => match variant {
            0 => Some(full_costume(
                "MagicMAFit_MummyFull",
                "MagicMAFit_Mummy",
                "CMagicMA_Mummy",
                "CMagicMA_Mummy",
                "HUA$h_Mummy",
            )),
            1 => Some(full_costume(
                "MagicMAFit_MummyFull",
                "MagicMAFit_Mummy",
                "CMagicMA_Headless",
                "CMagicMA_Headless",
                "HUA$h_Mummy",
            )),
            2 => Some(full_costume(
                "MagicMAFit_MummyTorso",
                "MagicMAFit_Mummy",
                "CMagicMA_Headless",
                "CMagicMA_Headless",
                "HUA$h_Mummy",
            )),
            3 => Some(CostumeSpec {
                body: Some("MagicMAFit_MummyLegs"),
                body_tex: Some("MagicMAFit_Mummy"),
                head: Some("CMagicMA_Headless"),
                head_tex: Some("CMagicMA_Headless"),
                hand_left: Some("nohandl"),
                hand_right: Some("nohandr"),
            }),
            _ => Some(full_costume(
                "MagicMAFit_MummyFull",
                "MagicMAFit_Mummy",
                "CMagicMA_Mummy",
                "CMagicMA_Mummy",
                "HUA$h_Mummy",
            )),
        },
        57 => Some(CostumeSpec {
            body: None,
            body_tex: None,
            head: Some("CMagicMAFat_Donkey"),
            head_tex: Some("CMagicMAFat_Donkey"),
            hand_left: None,
            hand_right: None,
        }),
        58 => Some(full_costume(
            "MagicMASkn_Vampire",
            "MagicMASkn_Vampire",
            "CMagicMASkn_Vampire",
            "CMagicMASkn_Vampire",
            "HMA$h_Vampire",
        )),
        59 => Some(body_only(
            "MagicMAFit_PrinceCharming",
            "MagicMAFitlgt_PrinceCharming",
        )),
        60 => Some(full_costume(
            "MagicMCChd_Skeleton",
            "MagicMCChd_Skeleton",
            "CMagicMCChd_Skeleton",
            "CMagicMCChd_Skeleton",
            "GUA$h_SkeletonChild",
        )),
        _ => None,
    }
}
