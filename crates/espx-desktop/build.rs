use std::io::{self, Write};
use std::path::Path;

fn main() -> io::Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "cargo:rerun-if-changed=resources/espx.res")?;
    let windows = std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|env| env == "msvc");
    if windows {
        let root = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
        let icon = Path::new(&root).join("resources").join("espx.res");
        writeln!(out, "cargo:rustc-link-arg-bins={}", icon.display())?;
    }
    Ok(())
}
