//! What the Buy and Build Mode object tool (`cMoveTool`, vtable
//! `0x667cd0`) takes an object for when it is armed from a catalog
//! (`0x4878f3`) or picks an object up (`0x487ae6`), and the pointer bits
//! its Hand Tool writes into an object's flags word (`0x486d95`).
//!
//! **The build lists.** The tool's constructor (`0x485780`, from
//! `0x485870`) fills seven lists once, walking every registered
//! definition in registration order (`0x43ab85`, `0x43ac3a`): a definition
//! whose room word (`+0x4e`) is 0 and whose build type (`+0x8a`) is 1 to 7
//! adds its GUID (`0x4572af`) to list `type − 1` (`0x6e57a8`, `0x6e5790`,
//! `0x6e5778`, `0x6e5760`, `0x6e5748`, `0x6e5730`, `0x6e5718`, 0x18
//! bytes apart). List `n`'s catalog indices start at `−20000 + 2000·n`
//! (`0x48563d`..`0x485756` → `0x48565d`). [`crate::Interpreter::build_list`] is
//! the list an object's master is in.
//!
//! **Arming** (`0x4878f3`, the tool's virtual `+0x30`). The tool is first
//! deactivated (virtual `+0x60`, `0x487191`, which clears the held
//! definition `+0x44`), then the catalog index is classified:
//!
//! - −1: nothing in hand ([`ToolClass::EMPTY`]).
//! - An index in build list `n` (`0x487ab6`: `index − first` within the
//!   list's length, not the 2000 to the next list's first, so only a list
//!   of more than 2000 could overlap the next; the lists are tried in
//!   order and the first wins): mode `n + 3` ([`ToolClass::armed`]).
//! - Otherwise the Buy catalog's row (`0x43ac3a`): mode 2 if there is
//!   one, 1 if not.
//!
//! Then, for a definition in hand, word 96 (`+0xc0`) equal to 1 with the
//! tutorial global 26 (simulator `+0x44`) at 0 sets the repeat flag `+0x76`
//! (`0x487a71`..`0x487a8d`), and the budget category `+0x24` becomes 7 for
//! a nonzero build type and 6 otherwise (`0x487a91`..`0x487aa2`), as
//! [`crate::Interpreter::buy_start`] has it. With nothing in hand the held
//! definition is already null, so `0x487a68` skips both and the category
//! stays as it was. The held sprite's screen offset `+0x50`/`+0x54` is
//! cleared (`0x487aa9`).
//!
//! **Picking up** (`0x487ae6`) classifies the object's master
//! (`0x45728d`) by the list its GUID is in (`0x48692b`), the same way but
//! with no repeat and no new purchase ([`ToolClass::picked_up`]).
//!
//! **The repeat flag** decides, after a new purchase is put down, whether
//! the tool arms another of the same (`0x486806`..`0x48684c`): with the
//! purchase flag `+0x75` set, either `+0x76` or Shift held re-arms it when
//! the household can still pay (`0x46d8c9`). So every object armed from a
//! build list repeats, whatever its word 96 says.
//!
//! **Door and window offsets** (`0x487241`, virtual `+0x3c`, run when the
//! view changes): for modes 3 and 4 with an object in hand, the held
//! sprite's screen offset (`+0x50`/`+0x54`) is taken from the globals
//! `0x6e57c0`..`0x6e57cc`, shifted right by 2, 1 or 0 for zoom 1, 2 or 3
//! (`0x4a6736`), and negated by quarter turns of the view's rotation
//! (`0x4a679f`) against a direction word of the held object's wall part
//! (`+0x4c`, plus 4 when its `+0x64` bit 0 is set; `0x487323`..
//! `0x48734e`). Every other mode clears the offset. That is the interface's drawing,
//! not the simulation, and is not ported here.

use super::SellRefund;

/// Which catalog armed the tool: the Buy catalog's rows, or a Build Mode
/// list of build objects (`0x4878f3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogSource {
    /// A Buy catalog row (`0x43ac3a`): mode 2.
    Buy,
    /// A build list's index (`0x487ab6`): mode `3 + list`.
    Build,
}

/// The fields `0x4878f3` and `0x487ae6` set on the tool for what it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolClass {
    /// The tool's mode (`+0x34`): 1 nothing or an unknown object, 2 a Buy
    /// catalog object, `3 + n` an object of build list `n` (build type
    /// `n + 1`).
    pub mode: u8,
    /// `+0x75`: a new purchase, paid for when it is put down.
    pub new_purchase: bool,
    /// `+0x76`: arm another of the same after a purchase is put down
    /// (`0x486814`).
    pub repeat: bool,
    /// `+0x77`: a sale refunds 80 % ([`SellRefund::Scaled`]).
    pub scaled: bool,
    /// `+0x78`: a sale refunds at all.
    pub refunds: bool,
    /// `+0x28`: build types 1 and 2 (modes 3 and 4), whose held sprite
    /// takes the offsets of `0x487241`.
    pub special: bool,
    /// `+0xad`: build type 4 (mode 6).
    pub subtype: bool,
}

impl ToolClass {
    /// Nothing in hand (`0x4878f3` with −1, `0x48791c`..`0x487938`), and the
    /// constructor's mode (`0x4857a5`).
    pub const EMPTY: Self = Self {
        mode: 1,
        new_purchase: false,
        repeat: false,
        scaled: false,
        refunds: true,
        special: false,
        subtype: false,
    };

    /// The class `0x4878f3` gives an object of build list `list` (its
    /// build type, 1 to 7), or with `None` a Buy catalog row when `row` is
    /// true and nothing when it is false, before the word 96 rule
    /// ([`Self::with_word_96`]).
    pub fn armed(list: Option<i16>, row: bool) -> Self {
        let group = |mode: u8| Self {
            mode,
            new_purchase: true,
            repeat: true,
            scaled: true,
            refunds: true,
            special: false,
            subtype: false,
        };
        match list {
            // `0x48794f`, `0x487984` → `0x487956`.
            Some(t @ (1 | 2)) => Self {
                special: true,
                ..group(t as u8 + 2)
            },
            // `0x4879b4`..`0x4879d0`.
            Some(4) => Self {
                refunds: false,
                subtype: true,
                ..group(6)
            },
            // `0x48799c`, `0x4879eb`, `0x4879ff`, `0x487a17` → `0x487a1e`.
            Some(t @ (3 | 5..=7)) => group(t as u8 + 2),
            // `0x487a2c`..`0x487a5f`.
            _ if row => Self {
                mode: 2,
                new_purchase: true,
                ..Self::EMPTY
            },
            _ => Self::EMPTY,
        }
    }

    /// `self` after `0x4878f3`'s word 96 rule (`0x487a71`..`0x487a8d`): a
    /// definition in hand whose word 96 is 1, with the tutorial global 26
    /// at 0, repeats. `EMPTY` holds no definition.
    pub fn with_word_96(self, word_96: i16, tutorial: i16) -> Self {
        Self {
            repeat: self.repeat || (self.mode != 1 && word_96 == 1 && tutorial == 0),
            ..self
        }
    }

    /// The class `0x487ae6` gives a picked-up object whose master is in
    /// build list `list` (its build type, 1 to 7), or in none.
    pub fn picked_up(list: Option<i16>) -> Self {
        let group = |mode: u8| Self {
            mode,
            new_purchase: false,
            repeat: false,
            scaled: true,
            refunds: true,
            special: false,
            subtype: false,
        };
        match list {
            // `0x487b33`, `0x487b66` → `0x487b3a`.
            Some(t @ (1 | 2)) => Self {
                special: true,
                ..group(t as u8 + 2)
            },
            // `0x487b96`..`0x487bac`.
            Some(4) => Self {
                refunds: false,
                subtype: true,
                ..group(6)
            },
            // `0x487b7e`, `0x487bc4`, `0x487bdc` → `0x487be3`.
            Some(t @ (3 | 5 | 6)) => group(t as u8 + 2),
            // `0x487bfe` → `0x487c0e`: refunds in full.
            Some(7) => Self {
                mode: 9,
                ..Self::EMPTY
            },
            // `0x487c07`.
            _ => Self::EMPTY,
        }
    }

    /// How a sale refunds an object held as `self` (`0x487e88`..`0x487eac`).
    pub fn sell_refund(self) -> SellRefund {
        match (self.refunds, self.scaled) {
            (false, _) => SellRefund::Nothing,
            (true, true) => SellRefund::Scaled,
            (true, false) => SellRefund::Full,
        }
    }
}

/// The pointer's bits of an object's flags word (object `+0x114`, bits 0
/// to 4), as the Hand Tool writes them through `0x4320da`.
///
/// Bit 0 lights the object as pointed, bit 1 is the selected person
/// ([`sims_sim::Object::selected`]), and bit 4 marks the wall object of
/// the door/window drag ([`Self::reached`]). The masks keep the pointed
/// tile's bits 1 to 3.
///
/// `0x4320da` writes the five bits and keeps the rest of the word
/// ([`Self::store`]). For a multi-tile object, unless its type has a
/// dynamic update function (callback 8, `0x42344e`), it writes the same
/// five bits to every part, from the lead (`+0x190`, or the object itself
/// when that is null) along `+0x18c`. So a part takes the pointed tile's
/// bits 1 to 3 too (`0x432145`..`0x432169`). Otherwise it writes to the
/// pointed tile alone. For each object whose bits change, `0x434101` climbs
/// to the outermost holder and starts that moving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PointerBits(pub u8);

impl PointerBits {
    /// The bits of the flags word `word`.
    pub fn of(word: u32) -> Self {
        Self((word & 0x1f) as u8)
    }

    /// The bits `0x486d95` writes to the object the pointer leaves: those
    /// of `self` with bits 0 and 4 cleared (`0x486db1`, `& 0xe`).
    pub fn left(self) -> Self {
        Self(self.0 & 0x0e)
    }

    /// The bits `0x486d95` writes to the object the pointer reaches,
    /// read from that object (or the pointed tile of a group): bit 0 set,
    /// bits 1 to 4 kept, and bit 4 set too when `drag` (`0x486dd1`..
    /// `0x486de7`).
    ///
    /// `drag` is true only at `0x485b08` when it is reached from
    /// `0x485ae7`: the door/window drag, with Control held (VK `0x11`,
    /// `0x485a43`) in mode 3 or 4 with `+0x77`. There the object is the one
    /// on the wall cell `0x4a68a5` finds. The pointer moving normally
    /// (`0x485b00` → `0x485b08`, `0x485b15`), the object in hand
    /// (`0x485cbd`) and the clears (`0x4865ff`, `0x4870b9`, `0x48716c`) pass
    /// false.
    pub fn reached(self, drag: bool) -> Self {
        Self((self.0 & 0x1e) | if drag { 0x11 } else { 0x01 })
    }

    /// `word` with its low five bits set to `self`, or `None` when they
    /// already are, which leaves the object as it is (`0x4320da`: the
    /// compare at `0x432127`, `0x432156` and `0x432182`, then
    /// `and al, 0xe0` / `or`).
    pub fn store(self, word: u32) -> Option<u32> {
        let bits = u32::from(self.0 & 0x1f);
        (word & 0x1f != bits).then_some((word & !0x1f) | bits)
    }
}
