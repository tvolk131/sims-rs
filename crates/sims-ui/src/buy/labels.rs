//! Rating and sell labels, and the catalog card header.

use super::*;

/// Catalog popup rating labels loaded from `GameData/UIText.iff STR# 160`
/// (`0x508168` → `0x50845d`, all 20 entries in Complete Collection 1.91).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RatingLabels {
    labels: [String; 20],
}

impl Default for RatingLabels {
    fn default() -> Self {
        Self {
            labels: [
                "Hunger: %d".into(),
                "Comfort: %d".into(),
                "Hygiene: %d".into(),
                "Bladder: %d".into(),
                "Energy: %d".into(),
                "Fun: %d".into(),
                "Room: %d".into(),
                "+ Cooking".into(),
                "+ Mechanical".into(),
                "+ Logic".into(),
                "+ Body".into(),
                "+ Creativity".into(),
                "+ Charisma".into(),
                "+ Study".into(),
                "Can only be used by adults".into(),
                "Can only be used by kids".into(),
                "Group Activity".into(),
                "Can only be used by pets".into(),
                "Can only be used by dogs".into(),
                "Can only be used by cats".into(),
            ],
        }
    }
}

impl RatingLabels {
    /// All 20 localized `STR# 160` rating & restriction labels.
    pub fn labels(&self) -> &[String; 20] {
        &self.labels
    }

    /// Reads `STR# 160` (`0xa0`) from `GameData/UIText.iff`, falling back to
    /// built-in US English strings for any missing entry.
    pub fn load(install: &Install) -> Self {
        let mut out = Self::default();
        let Ok(path) = install.file("GameData/UIText.iff") else {
            return out;
        };
        let Ok(bytes) = std::fs::read(path) else {
            return out;
        };
        let Ok(iff) = Iff::parse(bytes) else {
            return out;
        };
        let Some(chunk) = iff.get(b"STR#", 160) else {
            return out;
        };
        let Ok(table) = StringTable::parse(iff.data(chunk)) else {
            return out;
        };
        let us: Vec<&str> = table
            .entries
            .iter()
            .filter(|e| e.language == US_ENGLISH)
            .map(|e| e.text.as_str())
            .collect();
        for (i, slot) in out.labels.iter_mut().enumerate() {
            if let Some(&text) = us.get(i)
                && !text.is_empty()
            {
                *slot = text.to_owned();
            }
        }
        out
    }

    /// Formats all nonzero motive ratings, set skill flags, user restriction
    /// notice, and group-activity flag for `item` (`0x50845d..0x50878e`).
    pub fn format(&self, item: &BuyItem) -> Vec<String> {
        let mut lines = Vec::new();
        for (i, &val) in item.ratings.iter().enumerate() {
            if val != 0 {
                lines.push(self.labels[i].replace("%d", &val.to_string()));
            }
        }
        for bit in 0..7 {
            if (item.skill_flags & (1u16 << bit)) != 0 {
                lines.push(self.labels[7 + bit].clone());
            }
        }
        if let Some(restriction) = item.usage_restriction {
            lines.push(self.labels[restriction.str160_index()].clone());
        }
        if item.group_activity {
            lines.push(self.labels[16].clone());
        }
        lines
    }
}

/// Buy/Build Mode sell/dispose prompt templates loaded from
/// `GameData/UIText.iff STR# 136` (`0x50a343` → `0x50cb3d` → `0x50cd82`).
///
/// Entries `0..=2` (1-based `1..=3` in `0x50cddd..0x50cde6`) apply to Buy Mode
/// objects (`OBJD + 0x8a == 0`); entries `3..=5` (1-based `4..=6` in
/// `0x50cdf1..0x50ce04`) apply to Build Mode objects (`OBJD + 0x8a != 0`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SellLabels {
    /// Entry 0: Buy Mode free disposal (`can_delete && refund == 0`).
    pub dispose: String,
    /// Entry 1: Buy Mode paid sale (`can_delete && refund != 0`).
    pub sell: String,
    /// Entry 2: Buy Mode non-deletable (`!can_delete`).
    pub cannot_delete: String,
    /// Entry 3: Build Mode free disposal (`can_delete && refund == 0`).
    pub build_dispose: String,
    /// Entry 4: Build Mode paid sale (`can_delete && refund != 0`).
    pub build_sell: String,
    /// Entry 5: Build Mode non-deletable (`!can_delete`).
    pub build_cannot_delete: String,
}

impl Default for SellLabels {
    fn default() -> Self {
        let dispose = "Press \"Delete\" or click here \r\nto dispose of %.".to_owned();
        let sell = "Press \"Delete\" or click here \r\nto sell % for $.".to_owned();
        let cannot_delete = "% cannot be deleted.".to_owned();
        Self {
            build_dispose: dispose.clone(),
            build_sell: sell.clone(),
            build_cannot_delete: cannot_delete.clone(),
            dispose,
            sell,
            cannot_delete,
        }
    }
}

impl SellLabels {
    /// Reads `STR# 136` (`0x88`) from `GameData/UIText.iff`, falling back to
    /// built-in US English templates for any missing entry.
    pub fn load(install: &Install) -> Self {
        let Ok(path) = install.file("GameData/UIText.iff") else {
            return Self::default();
        };
        let Ok(bytes) = std::fs::read(path) else {
            return Self::default();
        };
        let Ok(iff) = Iff::parse(bytes) else {
            return Self::default();
        };
        let Some(chunk) = iff.get(b"STR#", 136) else {
            return Self::default();
        };
        let Ok(table) = StringTable::parse(iff.data(chunk)) else {
            return Self::default();
        };
        Self::from_table(&table)
    }

    /// Parses Buy (`0..=2`) and Build (`3..=5`) dispose templates from a
    /// `STR# 136` table, falling back to Buy entries for missing Build entries.
    pub fn from_table(table: &StringTable) -> Self {
        let mut out = Self::default();
        let us: Vec<&str> = table
            .entries
            .iter()
            .filter(|e| e.language == US_ENGLISH)
            .map(|e| e.text.as_str())
            .collect();
        if let Some(&text) = us.first()
            && !text.is_empty()
        {
            out.dispose = text.to_owned();
            out.build_dispose = text.to_owned();
        }
        if let Some(&text) = us.get(1)
            && !text.is_empty()
        {
            out.sell = text.to_owned();
            out.build_sell = text.to_owned();
        }
        if let Some(&text) = us.get(2)
            && !text.is_empty()
        {
            out.cannot_delete = text.to_owned();
            out.build_cannot_delete = text.to_owned();
        }
        if let Some(&text) = us.get(3)
            && !text.is_empty()
        {
            out.build_dispose = text.to_owned();
        }
        if let Some(&text) = us.get(4)
            && !text.is_empty()
        {
            out.build_sell = text.to_owned();
        }
        if let Some(&text) = us.get(5)
            && !text.is_empty()
        {
            out.build_cannot_delete = text.to_owned();
        }
        out
    }

    /// Formats the sell/dispose/cannot-delete prompt lines for `info`
    /// (`0x50a343` → `0x50cb3d`), substituting `%` (`0x6cc78c`) with the
    /// object name (or `"<Unknown>"` when empty, `0x50ce80`) and `$`
    /// (`0x6c10a0`) with the refund as the interface writes money:
    /// `0x50cec3..0x50ced4` asks the app (`[0x6fe90c]`, vtable +4, its locale
    /// at +0x188) to format it through vtable +0x7c, a thunk (`0x5fdc5c`) to
    /// the locale's currency formatter (`0x6007df`,
    /// [`crate::currency::simoleons`]): `$1,250`. The Sims UI font draws `$`
    /// as the Simoleon glyph.
    pub fn format(&self, info: &SellInfo) -> Vec<String> {
        let (dispose, sell, cannot_delete) = if info.is_build_object {
            (
                &self.build_dispose,
                &self.build_sell,
                &self.build_cannot_delete,
            )
        } else {
            (&self.dispose, &self.sell, &self.cannot_delete)
        };
        let template = if !info.can_delete {
            cannot_delete
        } else if info.refund != 0 {
            sell
        } else {
            dispose
        };
        let display_name = if info.name.is_empty() {
            "<Unknown>"
        } else {
            info.name.as_str()
        };
        let price = crate::currency::simoleons(i64::from(info.refund));
        let mut rendered = String::with_capacity(template.len() + display_name.len() + price.len());
        for ch in template.chars() {
            match ch {
                '%' => rendered.push_str(display_name),
                '$' => rendered.push_str(&price),
                other => rendered.push(other),
            }
        }
        rendered
            .split('\n')
            .map(|line| line.trim_end_matches(['\r', ' ']).to_owned())
            .filter(|line| !line.is_empty())
            .collect()
    }
}

/// The Buy popup's first line: the object's name, then its price as the
/// interface writes money ([`crate::currency::simoleons`]: `$1,250`).
pub fn card_header(name: &str, price: i32) -> String {
    format!("{name}    {}", crate::currency::simoleons(i64::from(price)))
}
