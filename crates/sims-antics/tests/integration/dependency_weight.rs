//! The compiler and the linter, tests included, must not pull in the VM, the simulation or
//! the networking and storage crates they depend on; only `sims-antics-verify` and
//! `sims-antics-lift` do
//! (`docs/decisions/20261206-sims-antics-crate-split.md`).

use std::process::Command;

#[test]
fn compiler_and_linter_skip_the_vm_and_networking() {
    let output = Command::new(env!("CARGO"))
        .args([
            "tree",
            "--offline",
            "--manifest-path",
            concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"),
            "-p",
            "sims-antics",
            "-p",
            "sims-antics-lint",
            "-e",
            "normal,dev",
            "--prefix",
            "none",
        ])
        .output()
        .expect("run cargo tree");
    assert!(
        output.status.success(),
        "cargo tree failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let tree = String::from_utf8_lossy(&output.stdout);
    let heavy: Vec<&str> = tree
        .lines()
        .filter(|line| {
            let name = line.split_whitespace().next().unwrap_or_default();
            matches!(
                name,
                "sims-vm" | "sims-sim" | "sims-content" | "sims-net" | "iroh" | "tokio" | "redb"
            )
        })
        .collect();
    assert!(
        heavy.is_empty(),
        "the compiler or linter depends on {heavy:?}"
    );
}
