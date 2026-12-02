//! The lifecycle tests and their shared fixtures.

use super::base_house::orphans_of;
use super::evict::should_remove_on_evict_or_bulldoze;
use super::store::{inserted_first_by_file_name, spliced_first_by_file_name};
use super::*;
use sims_sim::neighbors::Row;
use std::sync::atomic::{AtomicU64, Ordering};

mod bulldozing;
mod evicting;
mod lots;
mod outfits;
mod saves;

static TEST_DB_ID: AtomicU64 = AtomicU64::new(0);

struct TempDb(PathBuf);

impl TempDb {
    fn new(label: &str) -> Self {
        let n = TEST_DB_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "sims-vm-lifecycle-unit-{label}-{}-{n}.redb",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        Self(path)
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
