use crate::output::{ok, print_downloading, step, warn};
use espx_core::error::Error;
use espx_core::setup::{self, Progress};
use espx_core::shell::SHELL_LINE;

pub fn run(chip: Option<&str>, shell: bool, probe: bool) -> Result<(), Error> {
    setup::run(chip, shell, probe, &mut print)
}

fn print(progress: Progress) {
    match progress {
        Progress::ReadingManifest => step("reading the tools manifest"),
        Progress::ToolCurrent { tool, version } => {
            ok(&format!("{} {version} already installed", tool.name()));
        }
        Progress::ToolDownloading {
            tool,
            version,
            size,
        } => print_downloading(tool.name(), &version, size),
        Progress::ToolInstalled {
            tool,
            version,
            previous: Some(previous),
        } => ok(&format!("{} {previous} -> {version}", tool.name())),
        Progress::ToolInstalled { tool, version, .. } => {
            ok(&format!("{} {version}", tool.name()));
        }
        Progress::RustSrcPresent => ok("rust-src already installed"),
        Progress::RustSrcAdding => {
            step("adding the rust-src component (rustup component add rust-src)");
        }
        Progress::RustSrcAdded => ok("rust-src"),
        Progress::TargetsPresent(targets) => {
            ok(&format!("{} already installed", targets.join(", ")));
        }
        Progress::TargetsAdding(targets) => step(&format!(
            "adding Rust targets (rustup target add {})",
            targets.join(" ")
        )),
        Progress::TargetsAdded(targets) => ok(&targets.join(", ")),
        Progress::XtensaPresent => ok("esp toolchain (Espressif's Rust fork) already installed"),
        Progress::XtensaInstalling => {
            step("installing Espressif's Rust fork for Xtensa chips (espup install, about 1 GB)");
        }
        Progress::XtensaInstalled { export } => ok(&format!(
            "esp toolchain installed; espx sources {} itself",
            export.display()
        )),
        Progress::ShellLineAdded { rc } => {
            ok(&format!("added `{SHELL_LINE}` to {}", rc.display()));
        }
        Progress::ShellLineFailed { error } => {
            warn(&format!("could not update the shell config: {error}"));
        }
        Progress::Ready { chips, bin } => ok(&format!(
            "ready for {} (tools in {})",
            chips.join(", "),
            bin.display()
        )),
    }
}
