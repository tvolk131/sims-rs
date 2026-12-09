//! Wave 6H: behavioral lifts drop a pinned local nothing reads, with its pure writes, where
//! the tree is proven as before without it; strict lifts keep every pin. Every object is
//! synthetic (GUIDs in the clean-room 0x7E00_xxxx range).

use crate::common::wrap_object;
use crate::v2_helpers::lift_source;

/// The text of the tree `#[bhav(id = ID ..` in `lifted`, to the next tree.
fn tree(lifted: &str, id: u16) -> &str {
    let head = format!("#[bhav(id = {id}");
    let at = lifted
        .find(&head)
        .unwrap_or_else(|| panic!("no tree {id}:\n{lifted}"));
    let rest = &lifted[at..];
    let end = rest[head.len()..]
        .find("#[bhav(")
        .map_or(rest.len(), |e| e + head.len());
    &rest[..end]
}

/// Tree 4300 stores into a local nothing reads; `extra` follows it.
fn dead_store(extra: &str) -> &'static str {
    wrap_object(&format!(
        "
    #[bhav(id = 4300)]
    fn work(&mut self) {{
        raw {{
            @n0: expr(local[0] := my.attr[0]) -> true: @n1, false: @n1;
            @n1: expr(local[1] := 3) -> true: @n2, false: @n2;
            @n2: expr(my.attr[1] := local[1]) -> true: true, false: true;
        }}
    }}
{extra}"
    ))
}

#[test]
fn a_behavioral_lift_drops_a_pinned_local_nothing_reads() {
    let src = dead_store(
        "
    #[bhav(id = 4301)]
    fn copy(&mut self) {
        raw {
            @n0: expr(my.attr[2] := my.attr[0]) -> true: true, false: true;
        }
    }
",
    );
    let strict = lift_source(src, false);
    assert!(
        tree(&strict, 4300).contains("#[slot(0)] let slot_0: i16 = self.attr_0;"),
        "{strict}"
    );
    let behavioral = lift_source(src, true);
    let work = tree(&behavioral, 4300);
    assert!(
        !work.contains("slot_0") && !work.contains("#[slot("),
        "{behavioral}"
    );
    assert!(work.contains("self.attr_1 = slot_1;"), "{behavioral}");
}

/// The store is the only read of the state it copies: without it the lint would report the
/// state unused, so the local stays (pinned) where no other tree reads the state.
#[test]
fn a_dead_local_whose_drop_would_leave_state_unused_stays() {
    let behavioral = lift_source(dead_store(""), true);
    assert!(
        tree(&behavioral, 4300).contains("#[slot(0)] let slot_0: i16 = self.attr_0;"),
        "{behavioral}"
    );
}
