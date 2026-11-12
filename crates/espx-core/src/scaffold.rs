use crate::boards::{self, Board};
use crate::chips::{Arch, Chip};
use crate::config::ProjectConfig;
use crate::context;
use crate::error::Error;
use crate::exec::Sink;
use crate::rustup;
use crate::tools::{self, Tool};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy)]
pub struct Target {
    pub chip: &'static Chip,
    pub board: Option<&'static Board>,
}

pub struct NewProject<'a> {
    pub name: &'a str,
    pub dir: &'a Path,
    pub port: Option<&'a str>,
    pub board_id: Option<&'a str>,
    pub options: &'a [String],
    pub interactive: bool,
}

pub fn resolve(chip: Option<&str>, board: Option<&str>) -> Result<Target, Error> {
    let chip = boards::select(chip, board)?;
    let board = board.map(boards::find).transpose()?;
    tools::ensure(&[Tool::EspGenerate])?;
    if chip.arch == Arch::Xtensa && !rustup::has_toolchain(rustup::XTENSA_TOOLCHAIN) {
        return Err(Error::XtensaToolchainMissing {
            chip: chip.id.to_string(),
        });
    }
    Ok(Target { chip, board })
}

pub const NAME_LIMIT: usize = 64;

const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "Self", "static", "struct", "super", "trait", "true", "try", "type",
    "typeof", "unsafe", "unsized", "use", "virtual", "where", "while", "yield",
];

const BUILT_IN: &[&str] = &["alloc", "core", "proc_macro", "proc-macro", "std", "test"];

const CARGO_DIRS: &[&str] = &["build", "deps", "examples", "incremental"];

const WINDOWS_DEVICES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

fn name_problem(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("it is empty")
    } else if name.len() > NAME_LIMIT {
        Some("keep it to 64 characters")
    } else if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Some("use only ASCII letters, digits, `-` and `_`")
    } else if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        Some("start it with a letter")
    } else if KEYWORDS.contains(&name) {
        Some("it is a Rust keyword")
    } else if BUILT_IN.contains(&name) {
        Some("it is the name of a crate built into Rust")
    } else if CARGO_DIRS.contains(&name) {
        Some("cargo uses it for its own build folders")
    } else if WINDOWS_DEVICES.contains(&name.to_ascii_lowercase().as_str()) {
        Some("it is a reserved device name on Windows")
    } else {
        None
    }
}

pub fn check_name(name: &str) -> Result<(), Error> {
    match name_problem(name) {
        Some(reason) => Err(Error::BadProjectName {
            name: name.to_string(),
            reason,
        }),
        None => Ok(()),
    }
}

pub fn check_location(dir: &Path, name: &str) -> Result<(), Error> {
    if dir.exists() && !dir.is_dir() {
        return Err(Error::NotADirectory(dir.display().to_string()));
    }
    let project = dir.join(name);
    if project.exists() {
        return Err(Error::ProjectExists(project.display().to_string()));
    }
    Ok(())
}

pub fn create(target: Target, new: &NewProject, sink: Sink) -> Result<PathBuf, Error> {
    check_name(new.name)?;
    check_location(new.dir, new.name)?;
    std::fs::create_dir_all(new.dir).map_err(|source| Error::WriteFailed {
        path: new.dir.display().to_string(),
        source,
    })?;
    let project = new.dir.join(new.name);
    let generated = tools::generate_project(
        target.chip.id,
        new.name,
        new.dir,
        new.options,
        new.interactive,
        sink,
    );
    if let Err(error) = generated {
        if project.exists() {
            std::fs::remove_dir_all(&project).ok();
        }
        return Err(error);
    }
    if let Some(id) = new.board_id {
        write(
            &ProjectConfig::path(&project),
            &ProjectConfig::bound_to(id).text(),
        )?;
    }
    finish(&project, new.name, target, new.port)?;
    Ok(project)
}

fn finish(project: &Path, name: &str, target: Target, port: Option<&str>) -> Result<(), Error> {
    if let Some(port) = port {
        write(&project.join("espflash_ports.toml"), &ports_file(port))?;
    }
    let mut text = readme(name, target.chip.name);
    if let Some(board) = target.board {
        let _ = write!(
            text,
            "\nBoard: `{}` — [{}]({}). Run `espx board {}` for pin facts.\n",
            board.id, board.name, board.link, board.id
        );
    }
    write(&project.join("README.md"), &text)?;
    write_agents(project, target.board.map(|board| board.id))
}

pub fn write_agents(project: &Path, board: Option<&str>) -> Result<(), Error> {
    let context = context::gather(project, board)?;
    write(&project.join(AGENTS_FILE), &context::markdown(&context))
}

pub const AGENTS_FILE: &str = "AGENTS.md";

fn write(path: &Path, content: &str) -> Result<(), Error> {
    std::fs::write(path, content).map_err(|source| Error::WriteFailed {
        path: path.display().to_string(),
        source,
    })
}

pub fn ports_file(port: &str) -> String {
    format!("[connection]\nserial = \"{port}\"\n")
}

fn readme(name: &str, chip: &str) -> String {
    format!(
        "# {name}\n\
         \n\
         Bare-metal Rust (esp-hal) for the {chip}, generated by esp-generate through espx.\n\
         \n\
         ## Build, flash, monitor\n\
         \n\
         ```sh\n\
         espx run       # build, flash and open the serial monitor\n\
         espx build     # cargo build --release\n\
         espx flash     # cargo espflash flash --release\n\
         espx monitor   # espflash monitor\n\
         ```\n\
         \n\
         With one board connected no port is needed. Otherwise pass `--port`, or pin\n\
         it in `espflash_ports.toml`:\n\
         \n\
         ```toml\n\
         [connection]\n\
         serial = \"/dev/cu.usbmodem101\"\n\
         ```\n\
         \n\
         Plain cargo works too: run `eval \"$(espx env)\"` once in your shell, then\n\
         `cargo run --release` builds, flashes and opens the monitor through the runner\n\
         in `.cargo/config.toml`.\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_what_cargo_and_esp_generate_accept() {
        for good in ["blinky", "My-App", "ok_name", "c6", "a"] {
            assert_eq!(name_problem(good), None, "{good}");
        }
        assert_eq!(name_problem(""), Some("it is empty"));
        assert_eq!(name_problem(&"a".repeat(NAME_LIMIT)), None);
        assert_eq!(
            name_problem(&"a".repeat(NAME_LIMIT + 1)),
            Some("keep it to 64 characters")
        );
        for bad in ["a b", "héllo", "dots.in.name", "slash/name"] {
            assert_eq!(
                name_problem(bad),
                Some("use only ASCII letters, digits, `-` and `_`"),
                "{bad}"
            );
        }
        assert_eq!(name_problem("1abc"), Some("start it with a letter"));
        assert_eq!(name_problem("_hidden"), Some("start it with a letter"));
        assert_eq!(name_problem("fn"), Some("it is a Rust keyword"));
        assert_eq!(name_problem("Self"), Some("it is a Rust keyword"));
        assert_eq!(
            name_problem("test"),
            Some("it is the name of a crate built into Rust")
        );
        assert_eq!(
            name_problem("deps"),
            Some("cargo uses it for its own build folders")
        );
        assert_eq!(
            name_problem("CON"),
            Some("it is a reserved device name on Windows")
        );
        let message = check_name("fn").unwrap_err().to_string();
        assert!(message.starts_with("`fn` cannot be a project name"));
        assert!(message.ends_with("Pick another name."));
    }

    #[test]
    fn a_location_is_a_folder_that_does_not_hold_the_project_yet() {
        let root = std::env::temp_dir().join(format!("espx-scaffold-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        assert!(check_location(&root.join("not-yet"), "blinky").is_ok());
        std::fs::create_dir_all(root.join("taken")).unwrap();
        assert!(check_location(&root, "blinky").is_ok());
        assert!(matches!(
            check_location(&root, "taken"),
            Err(Error::ProjectExists(path)) if path.ends_with("taken")
        ));
        std::fs::write(root.join("file"), "").unwrap();
        assert!(matches!(
            check_location(&root.join("file"), "blinky"),
            Err(Error::NotADirectory(_))
        ));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn create_refuses_a_bad_name_before_running_anything() {
        let root = std::env::temp_dir().join(format!("espx-scaffold-bad-{}", std::process::id()));
        let target = Target {
            chip: crate::chips::find("esp32c6").unwrap(),
            board: None,
        };
        let new = NewProject {
            name: "1abc",
            dir: &root,
            port: None,
            board_id: None,
            options: &[],
            interactive: false,
        };
        assert!(matches!(
            create(target, &new, Sink::Lines(&mut |_| {})),
            Err(Error::BadProjectName { .. })
        ));
        assert!(!root.exists());
    }

    #[test]
    fn ports_file_is_what_espflash_reads() {
        assert_eq!(
            ports_file("/dev/cu.usbmodem101"),
            "[connection]\nserial = \"/dev/cu.usbmodem101\"\n"
        );
    }

    #[test]
    fn readme_names_the_project_and_chip() {
        let text = readme("blinky", "ESP32-C6");
        assert!(text.starts_with("# blinky\n"));
        assert!(text.contains("ESP32-C6"));
        assert!(text.contains("espx run"));
    }
}
