//! The dialog formatter tests.

use super::may_hold_career_token;

#[test]
fn a_career_token_past_the_first_character_or_the_start_of_one_at_the_end() {
    for text in ["a $Job", "x$JobDesc:0", "Clerk $Jo", "B$", "$$Job"] {
        assert!(may_hold_career_token(text), "{text}");
    }
    for text in [
        "$Job",
        "B004MA$b_01",
        "business$g$c_01",
        "Clerk",
        "",
        "$JobOffer",
    ] {
        assert!(!may_hold_career_token(text), "{text}");
    }
}
