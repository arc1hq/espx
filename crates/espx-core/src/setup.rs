use crate::chips::{self, Arch, Chip};
use crate::error::Error;
use crate::fetch;
use crate::manifest;
use crate::paths;
use crate::rustup;
use crate::shell;
use crate::tools::{self, Sync, Tool};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    ReadingManifest,
    ToolCurrent {
        tool: Tool,
        version: String,
    },
    ToolDownloading {
        tool: Tool,
        version: String,
        size: Option<u64>,
    },
    ToolInstalled {
        tool: Tool,
        version: String,
        previous: Option<String>,
    },
    RustSrcPresent,
    RustSrcAdding,
    RustSrcAdded,
    TargetsPresent(Vec<String>),
    TargetsAdding(Vec<String>),
    TargetsAdded(Vec<String>),
    XtensaPresent,
    XtensaInstalling,
    XtensaInstalled {
        export: PathBuf,
    },
    ShellLineAdded {
        rc: PathBuf,
    },
    ShellLineFailed {
        error: String,
    },
    Ready {
        chips: Vec<&'static str>,
        bin: PathBuf,
    },
}

pub type ProgressSink<'a> = &'a mut dyn FnMut(Progress);

pub fn run(
    chip: Option<&str>,
    shell_line: bool,
    probe: bool,
    progress: ProgressSink,
) -> Result<(), Error> {
    let target = fetch::target_triple()
        .ok_or_else(|| Error::UnsupportedPlatform(fetch::platform_description()))?;
    let selected = match chip {
        Some(list) => chips::select(list).map_err(Error::UnknownChip)?,
        None => chips::riscv(),
    };
    let xtensa = selected.iter().any(|chip| chip.arch == Arch::Xtensa);

    rustup::ensure()?;

    progress(Progress::ReadingManifest);
    let url = format!("{}/v1/tools.txt?target={target}", fetch::tools_url());
    let available = manifest::parse_tools(&fetch::text(&url)?)?;
    for tool in Tool::CORE {
        sync_tool(tool, &available, progress)?;
    }
    if xtensa {
        sync_tool(Tool::Espup, &available, progress)?;
    }
    let mirrored = available.contains_key(Tool::ProbeRs.name());
    if probe || (mirrored && Tool::ProbeRs.is_installed()) {
        sync_tool(Tool::ProbeRs, &available, progress)?;
    }

    sync_rustup(&selected, progress)?;
    if xtensa {
        sync_xtensa(&selected, progress)?;
    }

    if shell_line {
        progress(match shell::add_line() {
            Ok(rc) => Progress::ShellLineAdded { rc },
            Err(e) => Progress::ShellLineFailed {
                error: e.to_string(),
            },
        });
    }

    progress(Progress::Ready {
        chips: selected.iter().map(|chip| chip.id).collect(),
        bin: paths::bin_dir(),
    });
    Ok(())
}

fn sync_tool(tool: Tool, available: &manifest::Tools, progress: ProgressSink) -> Result<(), Error> {
    match tools::plan(tool, available)? {
        Sync::UpToDate(version) => progress(Progress::ToolCurrent { tool, version }),
        Sync::Install {
            version,
            size,
            previous,
        } => {
            progress(Progress::ToolDownloading {
                tool,
                version: version.clone(),
                size,
            });
            tools::install(tool, available)?;
            progress(Progress::ToolInstalled {
                tool,
                version,
                previous,
            });
        }
    }
    Ok(())
}

fn sync_rustup(selected: &[&Chip], progress: ProgressSink) -> Result<(), Error> {
    let targets = chips::riscv_targets(selected.iter().copied());
    if targets.is_empty() {
        return Ok(());
    }

    if rustup::missing(&["rust-src"], &rustup::installed_components()?).is_empty() {
        progress(Progress::RustSrcPresent);
    } else {
        progress(Progress::RustSrcAdding);
        rustup::add_component("rust-src")?;
        progress(Progress::RustSrcAdded);
    }

    let missing = rustup::missing(&targets, &rustup::installed_targets()?);
    if missing.is_empty() {
        progress(Progress::TargetsPresent(owned(&targets)));
    } else {
        progress(Progress::TargetsAdding(owned(&missing)));
        rustup::add_targets(&missing)?;
        progress(Progress::TargetsAdded(owned(&missing)));
    }
    Ok(())
}

fn sync_xtensa(selected: &[&Chip], progress: ProgressSink) -> Result<(), Error> {
    let export = paths::export_file();
    if rustup::has_toolchain(rustup::XTENSA_TOOLCHAIN) && export.is_file() {
        progress(Progress::XtensaPresent);
        return Ok(());
    }
    progress(Progress::XtensaInstalling);
    tools::espup_install(selected)?;
    progress(Progress::XtensaInstalled { export });
    Ok(())
}

fn owned(items: &[&str]) -> Vec<String> {
    items.iter().map(ToString::to_string).collect()
}
