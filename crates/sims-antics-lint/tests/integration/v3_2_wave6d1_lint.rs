//! `.antics` v3.2 Wave 6D-1 syntax under the linter: `Mutex<()>` / `Mutex<ObjectId>` fields,
//! `MutexGuard`s from `try_lock` (`let .. else`, `?`, `if let`), `on_drop` `ScopeGuard`s,
//! `drop(g)` and `g.defuse()` format canonically and lint clean (no `unused_decl` on a
//! guard). All sources are synthetic.

use crate::v2_helpers::{check_fmt_and_lint, compile_bytes, none};

const SRC: &str = r#"#[derive(Default)]
struct Bench {
    occupied: Mutex<()>,
    user: Mutex<ObjectId>,
    n: i16,
}

impl Object for Bench {
    const NAME: &str = "Bench";
    const GUID: u32 = 0x7E00_6D10;
}

impl Bench {
    #[bhav(id = 4301)]
    fn sit(&mut self, sim: &mut Sim) -> bool {
        let Some(_g) = self.occupied.try_lock() else {
            return false;
        };
        self.n += 1;
        true
    }

    #[bhav(id = 4302)]
    fn rest(&mut self, sim: &mut Sim) -> bool {
        let _g = self.user.try_lock(sim.id)?;
        if let Some(_h) = self.user.holder() {
            self.n = 1;
        }
        while self.n < 4 {
            if let Some(_k) = self.occupied.try_lock() {
                if self.n == 2 {
                    break;
                }
                self.n += 1;
            } else {
                return false;
            }
        }
        true
    }

    #[bhav(id = 4303)]
    fn stock(&mut self, sim: &mut Sim) -> bool {
        let rollback = on_drop(|| {
            self.n -= 1;
        });
        self.n += 1;
        if self.n > 5 {
            return false;
        }
        rollback.defuse();
        true
    }

    #[bhav(id = 4304)]
    fn tidy(&mut self, sim: &mut Sim) {
        let _cleanup = on_drop(|| {
            self.n = 0;
        });
        let g = self.occupied.try_lock()?;
        self.n = 3;
        drop(g);
        self.n = 4;
    }

    #[bhav(id = 4305)]
    fn free(&self, sim: &Sim) -> bool {
        !self.occupied.is_locked() && self.n > 0
    }
}
"#;

#[test]
fn wave6d1_syntax_formats_and_lints_clean() {
    compile_bytes(SRC);
    check_fmt_and_lint("wave6d1.antics", SRC);
    for rule in ["unused_decl", "needless_mut", "missing_mut"] {
        none(SRC, rule);
    }
}
