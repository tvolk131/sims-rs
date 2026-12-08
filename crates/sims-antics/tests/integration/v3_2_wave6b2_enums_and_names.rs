//! `.antics` v3.2 Wave 6B-2: enum state machines, `#[rel_row]` relationship columns, the
//! named person words and `Expansions` bits, and extern contexts with `#[temp(N)]`
//! parameters. Each typed spelling compiles to the bytes of the numbered one it stands for.
//! All sources are synthetic.

use crate::v2_helpers::{compile_named, expect_err};

/// The IFF bytes `src` compiles to.
#[track_caller]
fn iff(name: &str, src: &str) -> Vec<u8> {
    compile_named(name, src).iff_bytes
}

/// Asserts two sources compile to the same IFF bytes.
#[track_caller]
fn same(case: &str, a: &str, b: &str) {
    let (ia, ib) = (iff("a.antics", a), iff("b.antics", b));
    assert!(
        ia == ib,
        "{case}: the two spellings differ\n--- a ---\n{a}\n--- b ---\n{b}"
    );
}

// ---- enum state machines -------------------------------------------------------------------

/// A plant whose `state` field has type `ty`, with `items` before it and the tree `t`
/// (id 4200) running `body`.
fn plant(items: &str, ty: &str, body: &str) -> String {
    format!(
        r#"{items}

#[derive(Default)]
struct Plant {{
    state: {ty},
    n: i16,
}}

impl Object for Plant {{
    const NAME: &str = "Plant";
    const GUID: u32 = 0x7F40_0290;
}}

impl Plant {{
    #[bhav(id = 4200)]
    fn t(&mut self, sim: &mut Sim) {{ {body} }}

    #[bhav(id = 4201)]
    fn water(&mut self, sim: &mut Sim, to: {ty}) {{
        self.state = to;
    }}
}}
"#
    )
}

const ENUM: &str = "enum PlantState { Healthy, Thirsty, Wilted = 5 }";
const CONSTS: &str = "const HEALTHY: i16 = 0;\nconst THIRSTY: i16 = 1;\nconst WILTED: i16 = 5;";

/// The same body over the enum (`P::X` spellings) and over `i16` constants.
#[track_caller]
fn enum_same(case: &str, typed: &str, numbered: &str) {
    same(
        case,
        &plant(ENUM, "PlantState", typed),
        &plant(CONSTS, "i16", numbered),
    );
}

#[test]
fn an_enum_field_compiles_to_the_bytes_of_an_i16_field() {
    enum_same(
        "compare and assign",
        "if self.state == PlantState::Thirsty { self.state = PlantState::Wilted; } \
         if self.state != PlantState::Healthy { self.n = 1; }",
        "if self.state == THIRSTY { self.state = WILTED; } if self.state != HEALTHY { self.n = 1; }",
    );
    enum_same(
        "exhaustive match",
        "match self.state { \
             PlantState::Healthy => { self.n = 2; } \
             PlantState::Thirsty => { self.n = 3; } \
             PlantState::Wilted => { self.n = 4; } \
         }",
        "match self.state { HEALTHY => { self.n = 2; } THIRSTY => { self.n = 3; } _ => { self.n = 4; } }",
    );
    enum_same(
        "locals and value match",
        "let mut s: PlantState = PlantState::Healthy; s = self.state; \
         self.n = match s { PlantState::Healthy => 1, PlantState::Thirsty | PlantState::Wilted => 2 };",
        "let mut s: i16 = HEALTHY; s = self.state; \
         self.n = match s { HEALTHY => 1, _ => 2 };",
    );
    enum_same(
        "parameter",
        "self.water(sim, PlantState::Thirsty);",
        "self.water(sim, THIRSTY);",
    );
}

#[test]
fn a_derive_default_enum_field_starts_at_its_zero_variant() {
    // `#[derive(Default)]` gives every field 0 with no init code: an enum field whose variant
    // 0 is declared is the `i16` field's bytes.
    enum_same("default", "self.n = 1;", "self.n = 1;");
    expect_err(
        &plant(
            "enum PlantState { Healthy = 1, Thirsty = 2 }",
            "PlantState",
            "self.n = 1;",
        ),
        "state 'state' @ 0 of enum type 'PlantState' requires an explicit initializer: it starts at zero, which is not one of its variants",
    );
}

#[test]
fn enum_mismatches_are_refused() {
    let other = "enum PlantState { Healthy, Thirsty, Wilted = 5 }\nenum Other { A, B }";
    expect_err(
        &plant(
            other,
            "PlantState",
            "if self.state == Other::A { self.n = 1; }",
        ),
        "cannot compare 'PlantState' with 'Other'",
    );
    expect_err(
        &plant(ENUM, "PlantState", "if self.state == 1 { self.n = 1; }"),
        "cannot compare 'PlantState' with 'i16'",
    );
    expect_err(
        &plant(ENUM, "PlantState", "self.state = self.n;"),
        "cannot assign 'i16' expression to 'PlantState' target",
    );
    expect_err(
        &plant(
            ENUM,
            "PlantState",
            "match self.state { PlantState::Healthy => { self.n = 1; } PlantState::Thirsty => { self.n = 2; } }",
        ),
        "missing variant 'Wilted'",
    );
    expect_err(
        &plant(
            ENUM,
            "PlantState",
            "match self.state { 1 => { self.n = 1; } _ => { self.n = 2; } }",
        ),
        "integer pattern 1 cannot match 'PlantState'",
    );
}

// ---- #[rel_row] ----------------------------------------------------------------------------

/// An object with `items` whose tree 4200 runs `body`.
fn rel(items: &str, body: &str) -> String {
    format!(
        r#"{items}

#[derive(Default)]
struct Friend {{
    n: i16,
}}

impl Object for Friend {{
    const NAME: &str = "Friend";
    const GUID: u32 = 0x7F40_0291;
}}

impl Friend {{
    #[bhav(id = 4200)]
    fn t(&mut self, sim: &mut Sim, world: &World) {{ {body} }}
}}
"#
    )
}

const BOND: &str = "#[rel_row]\nenum Bond { Met = 3, Gifts = 4 }";

#[test]
fn a_rel_row_column_compiles_to_its_number() {
    same(
        "rel_row enum",
        &rel(
            BOND,
            "Rel::from_me().column(Bond::Met).set(1); let mut v: i16 = 0; \
             if Rel::to_me().column(Bond::Gifts).try_get(&mut v) { self.n = v; }",
        ),
        &rel(
            BOND,
            "Rel::from_me().column(3).set(1); let mut v: i16 = 0; \
             if Rel::to_me().column(4).try_get(&mut v) { self.n = v; }",
        ),
    );
    // `std::engine::RelColumn` is a `#[rel_row]` enum.
    same(
        "RelColumn",
        &rel("", "Rel::from_me().column(RelColumn::Lifetime).set(2);"),
        &rel("", "Rel::from_me().column(1).set(2);"),
    );
    // A constant still names a column.
    same(
        "const",
        &rel("const MET: i16 = 3;", "Rel::from_me().column(MET).set(1);"),
        &rel("", "Rel::from_me().column(3).set(1);"),
    );
}

#[test]
fn a_column_of_another_std_enum_or_a_flag_is_refused() {
    // The file's own enum without `#[rel_row]` still names a column, as before.
    same(
        "own enum",
        &rel(
            "enum Bond { Met = 3 }",
            "Rel::from_me().column(Bond::Met).set(1);",
        ),
        &rel("enum Bond { Met = 3 }", "Rel::from_me().column(3).set(1);"),
    );
    // `as i16` passes another enum's number on purpose.
    same(
        "as i16",
        &rel(
            "enum Bond { Met = 3 }",
            "Rel::from_me().column(Bond::Met as i16).set(1);",
        ),
        &rel("enum Bond { Met = 3 }", "Rel::from_me().column(3).set(1);"),
    );
    expect_err(
        &rel("", "Rel::from_me().column(Direction::North).set(1);"),
        "not a constant of enum 'Direction'",
    );
    expect_err(
        &rel("", "Rel::from_me().column(Expansions::Dating).set(1);"),
        "not a constant of bitflags 'Expansions'",
    );
    // `T::from_raw(c)` is a `T` as much as a variant is (Sol review).
    expect_err(
        &rel("", "Rel::from_me().column(Direction::from_raw(3)).set(1);"),
        "not a constant of enum 'Direction'",
    );
    expect_err(
        &rel("", "Rel::from_me().column(Expansions::from_raw(1)).set(1);"),
        "not a constant of bitflags 'Expansions'",
    );
    expect_err(
        &rel(
            "",
            "Rel::from_me().column(Expansions::Dating | Expansions::from_raw(1)).set(1);",
        ),
        "not a constant of bitflags 'Expansions'",
    );
    same(
        "RelColumn::from_raw",
        &rel("", "Rel::from_me().column(RelColumn::from_raw(3)).set(1);"),
        &rel("", "Rel::from_me().column(3).set(1);"),
    );
}

#[test]
fn rel_row_declarations_are_checked() {
    expect_err(
        &rel(
            "#[rel_row]\nenum Bond { Met = 256 }",
            "Rel::from_me().column(3).set(1);",
        ),
        "'#[rel_row]' enum 'Bond' variant 'Met' is column 256, but a relationship column is 0..=255",
    );
    expect_err(
        &rel(
            "#[rel_row]\nenum Bond { Met = -1 }",
            "Rel::from_me().column(3).set(1);",
        ),
        "is column -1",
    );
    expect_err(
        &rel(
            "#[rel_row]\n#[bitflags]\nenum Bond { Met = 3 }",
            "Rel::from_me().column(3).set(1);",
        ),
        "'#[rel_row]' names relationship columns, so it does not go with '#[bitflags]'",
    );
    expect_err(
        &rel(
            "#[rel_row(3)]\nenum Bond { Met = 3 }",
            "Rel::from_me().column(3).set(1);",
        ),
        "'#[rel_row]' takes no arguments",
    );
}

// ---- named person words and Expansions bits ------------------------------------------------

/// An object whose tree 4200 runs `body`.
fn obj(body: &str) -> String {
    rel("", body)
}

#[test]
fn the_named_person_words_are_their_numbers() {
    for (name, index) in [
        ("interest_exercise", 13),
        ("interest_food", 14),
        ("interest_parties", 16),
        ("interest_style", 20),
        ("interest_film", 26),
        ("interest_travel", 46),
        ("interest_money", 47),
        ("interest_politics", 48),
        ("interest_sixties", 49),
        ("interest_weather", 50),
        ("interest_sports", 51),
        ("interest_music", 52),
        ("interest_outdoors", 53),
        ("interest_technology", 54),
        ("interest_romance", 55),
        ("zodiac", 70),
        ("next_footprint_extension", 72),
    ] {
        same(
            name,
            &obj(&format!(
                "self.n = sim.{name}; sim.{name} = 3; if stack_obj.{name} > 1 {{ self.n = 2; }}"
            )),
            &obj(&format!(
                "unsafe {{ self.n = sim.person[{index}]; sim.person[{index}] = 3; \
                 if stack_obj.person[{index}] > 1 {{ self.n = 2; }} }}"
            )),
        );
    }
}

#[test]
fn the_named_expansion_bits_are_their_numbers() {
    for (name, bit) in [("Extras", 1), ("Parties", 2), ("BonusObjects", 5)] {
        same(
            name,
            &obj(&format!(
                "if world.expansions.contains(Expansions::{name}) {{ self.n = 1; }}"
            )),
            &obj(&format!(
                "if world.expansions.has_bit({bit}) {{ self.n = 1; }}"
            )),
        );
    }
}

// ---- extern contexts and #[temp(N)] parameters --------------------------------------------

/// An object with the extern module `g` whose tree 4200, with every context, runs `body`.
fn ext(body: &str) -> String {
    format!(
        r#"#[derive(Default)]
struct Plant {{
    n: i16,
}}

impl Object for Plant {{
    const NAME: &str = "Plant";
    const GUID: u32 = 0x7F40_0292;
}}

extern mod g {{
    #[id(280)]
    fn idle(lot: &Lot, world: &World, #[temp(0)] ticks: i16) -> Result;
    #[id(281)]
    fn near(world: &World, #[stack_obj] o: Object, #[temp(1)] x: i16, y: i16) -> bool;
    #[id(282)]
    #[ret(temp = 0)]
    fn find(lot: &mut Lot, #[temp(2)] x: i16) -> Option<i16>;
    #[id(283)]
    fn pair(neighborhood: &Neighborhood, #[temp(0)] x: i16, #[temp(1)] y: i16) -> Result;
}}

// `g::near` and `g::find` with their temps staged by hand.
extern mod h {{
    #[id(281)]
    fn near(world: &World, #[stack_obj] o: Object, y: i16) -> bool;
    #[id(282)]
    #[ret(temp = 0)]
    fn find(lot: &mut Lot) -> Option<i16>;
}}

impl Plant {{
    #[bhav(id = 4200)]
    fn t(&mut self, sim: &mut Sim, lot: &mut Lot, world: &World, neighborhood: &Neighborhood) {{
        {body}
    }}
}}
"#
    )
}

#[test]
fn an_extern_call_with_contexts_stages_its_temps_like_temps() {
    let typed = ext("g::pair(self.n, 2)?;");
    same("temps(..)", &typed, &ext("g::pair(temps(self.n, 2))?;"));
    same(
        "manual staging",
        &typed,
        &ext("unsafe { temp[0] = self.n; temp[1] = 2; } g::pair(temps)?;"),
    );
    same(
        "one temp",
        &ext("g::idle(7)?;"),
        &ext("g::idle(temps(7))?;"),
    );
    same(
        "one temp, manual",
        &ext("g::idle(7)?;"),
        &ext("unsafe { temp[0] = 7; } g::idle(temps)?;"),
    );
    same(
        "#[temp] binding passed through",
        &ext("#[temp(0)] let mut roll = random(4); roll += 2; g::idle(temps(roll))?;"),
        &ext("#[temp(0)] let mut roll = random(4); roll += 2; g::idle(temps)?;"),
    );
}

#[test]
fn an_extern_call_mixes_stack_obj_temps_and_params() {
    // `near` takes `o` in the stack object, `x` in temp[1] and `y` as its first parameter.
    same(
        "stack_obj + temp + param",
        &ext("if g::near(stack_obj, self.n, 4) { self.n = 1; }"),
        &ext("unsafe { temp[1] = self.n; } if h::near(stack_obj, 4) { self.n = 1; }"),
    );
    same(
        "Option return",
        &ext("let Some(v) = g::find(self.n + 1) else { return; }; self.n = v;"),
        &ext(
            "unsafe { temp[2] = self.n + 1; } let Some(v) = h::find() else { return; }; self.n = v;",
        ),
    );
}
