use crate::jobs::{Job, Jobs};
use crate::params;
use crate::replay::{self, Recordings};
use crate::reply::{plural, seconds, value, Reply};
use crate::shape::{self, plain, Limits, Shaped};
use espx_core::board::BoardId;
use espx_core::boot::BootReason;
use espx_core::cargo::{self, Diagnostic, Project};
use espx_core::chips::Chip;
use espx_core::config::{self, Action, AgentPolicy, BoardTarget, Names, ProjectConfig, Selection};
use espx_core::error::Error;
use espx_core::espflash::FlashOutput;
use espx_core::event::Event;
use espx_core::exec::Sink;
use espx_core::hub::{
    self, Backend, BoardState, Cursor, Filter, FlashOptions, Handle, Hub, MonitorOptions,
    Sequenced, Server, SessionId,
};
use espx_core::memory::RegionKind;
use espx_core::paths::{self, resolve_dir};
use espx_core::peek::{self, ValueKind};
use espx_core::plot::{Plot, Summary};
use espx_core::recover::{self, Flashed};
use espx_core::scaffold::{self, NewProject};
use espx_core::setup::{self, Progress};
use espx_core::size::Size;
use espx_core::tools::{self as toolset, Tool};
use espx_core::watch::Watch as Script;
use espx_core::{boards, chips, context, deps, doctor, espflash, footprint, image, probe};
use regex_lite::Regex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};

const READ_SLICE: Duration = Duration::from_millis(250);
const BOOT_WAIT: Duration = Duration::from_secs(3);
const MAX_EVENTS: usize = 2000;
const MAX_DIAGNOSTICS: usize = 10;
const BODY_BYTES: usize = 12 * 1024;
const CLIENT: &str = "espx mcp";
const REPLAY_SESSIONS: u64 = 1_000_001;

#[derive(Debug, Clone)]
pub struct Meta {
    pub board: BoardId,
    pub port: String,
    pub root: Option<PathBuf>,
    pub cursor: Cursor,
}

pub struct Shared {
    hub: RwLock<Arc<Handle>>,
    replays: Option<Arc<Handle>>,
    server: Mutex<Option<Server>>,
    pub recordings: Arc<Recordings>,
    pub jobs: Jobs,
    pub cwd: PathBuf,
    sessions: Mutex<HashMap<SessionId, Meta>>,
    flash_sizes: Mutex<HashMap<String, u64>>,
}

impl Shared {
    pub fn new(cwd: PathBuf) -> Shared {
        let recordings = Arc::new(Recordings::default());
        let (hub, server) = connect(&recordings);
        let replays = hub.is_remote().then(|| {
            let replays = local(&recordings).sessions_from(REPLAY_SESSIONS);
            Arc::new(Handle::local(Arc::new(replays)))
        });
        Shared {
            hub: RwLock::new(Arc::new(hub)),
            replays,
            server: Mutex::new(server),
            recordings,
            jobs: Jobs::default(),
            cwd,
            sessions: Mutex::new(HashMap::new()),
            flash_sizes: Mutex::new(HashMap::new()),
        }
    }

    pub fn remember_flash(&self, board: &str, size: Option<u64>) {
        if BoardId(board.to_string()).is_path() {
            return;
        }
        if let Some(size) = size {
            self.flash_sizes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(board.to_ascii_lowercase(), size);
        }
    }

    pub fn flash_of(&self, board: &str) -> Option<u64> {
        self.flash_sizes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&board.to_ascii_lowercase())
            .copied()
    }

    pub fn flash_for(&self, dir: &Path) -> Option<u64> {
        let target = config::resolve_board(Some(dir), None).ok()?;
        self.flash_of(&target.id)
    }

    fn sessions(&self) -> MutexGuard<'_, HashMap<SessionId, Meta>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn session_list(&self) -> Vec<(SessionId, Meta)> {
        let mut list: Vec<(SessionId, Meta)> = self
            .sessions()
            .iter()
            .map(|(id, meta)| (*id, meta.clone()))
            .collect();
        list.sort_by_key(|(id, _)| id.0);
        list
    }

    pub fn session_for(&self, board: &str) -> Option<(SessionId, Meta)> {
        self.session_list().into_iter().find(|(_, meta)| {
            meta.board.as_str() == board
                || meta.port == board
                || Path::new(&meta.port)
                    .file_name()
                    .is_some_and(|name| name == board)
        })
    }

    pub fn hub_for(&self, board: &str) -> Arc<Handle> {
        match &self.replays {
            Some(replays) if replay::is_replay(board) => Arc::clone(replays),
            _ => self.hub(),
        }
    }

    fn hub(&self) -> Arc<Handle> {
        let current = Arc::clone(&self.hub.read().unwrap_or_else(PoisonError::into_inner));
        if current.alive() {
            return current;
        }
        let mut hub = self.hub.write().unwrap_or_else(PoisonError::into_inner);
        if !hub.alive() {
            let (handle, server) = connect(&self.recordings);
            *hub = Arc::new(handle);
            *self.server.lock().unwrap_or_else(PoisonError::into_inner) = server;
        }
        Arc::clone(&hub)
    }

    pub fn boards(&self) -> Vec<BoardState> {
        let mut boards = self.hub().boards().unwrap_or_default();
        if let Some(replays) = &self.replays {
            boards.extend(
                replays
                    .boards()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|state| replay::is_replay(&state.port.path)),
            );
        }
        boards
    }

    pub fn shutdown(&self) {
        self.jobs.cancel_all();
        for (session, meta) in self.session_list() {
            self.hub_for(meta.board.as_str()).detach(session);
        }
        drop(
            self.server
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
    }
}

fn local(recordings: &Arc<Recordings>) -> Hub {
    let backend: Arc<dyn Backend> = Arc::clone(recordings) as Arc<dyn Backend>;
    Hub::with_backend(backend, hub::LIMITS).probe_locks(paths::probe_locks())
}

fn connect(recordings: &Arc<Recordings>) -> (Handle, Option<Server>) {
    let hub = Handle::connect_at(&paths::hub_socket(), CLIENT, || Arc::new(local(recordings)));
    let server = hub.serve(CLIENT).ok();
    (hub, server)
}

pub fn key(target: &BoardTarget) -> BoardId {
    BoardId(target.id.clone())
}

#[derive(Default)]
pub struct Involved {
    pub board: Option<String>,
    pub project: Option<PathBuf>,
}

pub struct Call {
    pub shared: Arc<Shared>,
    pub client: String,
    pub involved: Involved,
}

impl Call {
    pub fn dir(&self, dir: Option<&str>) -> PathBuf {
        let path = dir.map_or_else(|| self.shared.cwd.clone(), |dir| self.shared.cwd.join(dir));
        resolve_dir(&path.to_string_lossy())
    }

    fn project(&self, dir: Option<&str>) -> Result<Project, Error> {
        Project::open(&self.dir(dir))
    }

    fn optional_project(&self, dir: Option<&str>) -> Result<Option<Project>, Error> {
        match (dir, self.project(dir)) {
            (_, Ok(project)) => Ok(Some(project)),
            (None, Err(_)) => Ok(None),
            (Some(_), Err(error)) => Err(error),
        }
    }

    fn target(&mut self, dir: Option<&Path>, port: Option<&str>) -> Result<BoardTarget, Error> {
        let target = match port.filter(|port| replay::is_replay(port)) {
            Some(path) => BoardTarget {
                id: path.to_string(),
                port: path.to_string(),
                name: None,
                selected_by: Selection::Flag,
            },
            None => config::resolve_board(dir, port)?,
        };
        self.involved.board = Some(target.id.clone());
        self.involved.project = dir.map(Path::to_path_buf);
        Ok(target)
    }

    fn allow(action: Action, target: &BoardTarget, dir: Option<&Path>) -> Result<(), Error> {
        if replay::is_replay(&target.port) {
            return Ok(());
        }
        AgentPolicy::load(dir)?.check(action, &target.id)
    }

    fn hub(&self, board: &str) -> Arc<Handle> {
        self.shared.hub_for(board)
    }

    fn holder(&self) -> String {
        format!("{CLIENT} ({})", self.client)
    }
}

pub fn doctor() -> Reply {
    let checks = doctor::checks();
    let failing: Vec<&str> = checks
        .iter()
        .filter(|check| !check.optional && !matches!(check.status, doctor::Status::Ok(_)))
        .map(|check| check.name.as_str())
        .collect();
    let summary = if failing.is_empty() {
        format!(
            "All {} required checks pass; espx can build and flash RISC-V chips.",
            checks.iter().filter(|check| !check.optional).count()
        )
    } else {
        format!(
            "{} need attention: {}. Run the setup tool to install them.",
            plural(failing.len(), "check", "checks"),
            failing.join(", ")
        )
    };
    Reply::ok(summary, json!({ "checks": checks }))
}

fn describe_setup(progress: &Progress) -> String {
    match progress {
        Progress::ReadingManifest => "reading the tool manifest".to_string(),
        Progress::ToolCurrent { tool, version } => format!("{} {version} is current", tool.name()),
        Progress::ToolDownloading { tool, version, .. } => {
            format!("downloading {} {version}", tool.name())
        }
        Progress::ToolInstalled { tool, version, .. } => {
            format!("installed {} {version}", tool.name())
        }
        Progress::RustSrcPresent => "rust-src is installed".to_string(),
        Progress::RustSrcAdding => "adding rust-src".to_string(),
        Progress::RustSrcAdded => "added rust-src".to_string(),
        Progress::TargetsPresent(targets) => format!("targets present: {}", targets.join(", ")),
        Progress::TargetsAdding(targets) => format!("adding targets {}", targets.join(", ")),
        Progress::TargetsAdded(targets) => format!("added targets {}", targets.join(", ")),
        Progress::XtensaPresent => "the esp toolchain is installed".to_string(),
        Progress::XtensaInstalling => "installing the esp toolchain with espup".to_string(),
        Progress::XtensaInstalled { export } => {
            format!(
                "installed the esp toolchain; exports in {}",
                export.display()
            )
        }
        Progress::ShellLineAdded { rc } => format!("added the shell line to {}", rc.display()),
        Progress::ShellLineFailed { error } => format!("could not add the shell line: {error}"),
        Progress::Ready { chips, bin } => {
            format!(
                "ready for {} with tools in {}",
                chips.join(", "),
                bin.display()
            )
        }
    }
}

pub fn setup(args: &params::Setup, job: &Job) -> Result<Reply, Error> {
    let mut ready = None;
    setup::run(args.chip.as_deref(), false, false, &mut |progress| {
        let text = describe_setup(&progress);
        job.line(text.clone());
        job.progress(text, None);
        if let Progress::Ready { chips, bin } = progress {
            ready = Some((chips, bin));
        }
    })?;
    let (chips, bin) = ready.unwrap_or_default();
    Ok(Reply::ok(
        format!(
            "Setup is done: the tools are in {} and the toolchain is ready for {}.",
            bin.display(),
            chips.join(", ")
        ),
        json!({ "chips": chips, "bin": bin, "log": job.lines() }),
    ))
}

pub fn chips() -> Reply {
    let stable: Vec<&str> = chips::CHIPS
        .iter()
        .filter(|chip| chip.stable)
        .map(|chip| chip.id)
        .collect();
    Reply::ok(
        format!(
            "espx supports {} chips; stable: {}. The default is {}.",
            chips::CHIPS.len(),
            stable.join(", "),
            chips::DEFAULT
        ),
        json!({ "chips": chips::CHIPS }),
    )
}

fn board_facts(board: &boards::Board) -> String {
    let led = board.led.map_or_else(
        || format!("no user LED ({})", board.led_kind),
        |pin| format!("LED on GPIO{pin} ({})", board.led_kind),
    );
    format!(
        "{} ({}, chip {}): {led}, button on GPIO{}, UART TX GPIO{} / RX GPIO{}. Docs: {}",
        board.name, board.id, board.chip, board.button, board.uart_tx, board.uart_rx, board.link
    )
}

pub fn board_catalog(args: &params::BoardCatalog) -> Result<Reply, Error> {
    if let Some(id) = &args.board {
        let board = boards::find(id)?;
        return Ok(Reply::ok(board_facts(board), json!({ "board": board })));
    }
    let ids: Vec<&str> = boards::BOARDS.iter().map(|board| board.id).collect();
    Ok(Reply::ok(
        format!(
            "espx knows {} boards: {}. Pass one as `board` for its pins.",
            ids.len(),
            ids.join(", ")
        ),
        json!({ "boards": boards::BOARDS }),
    ))
}

pub fn devices(call: &Call) -> Reply {
    let names = Names::load().unwrap_or_default();
    let boards: Vec<Value> = call
        .shared
        .boards()
        .into_iter()
        .map(|state| {
            let mut entry = value(&state);
            entry["name"] = json!(names.name_of(state.id.as_str()));
            entry["interface"] = json!(state
                .port
                .usb
                .as_ref()
                .map(espx_core::espflash::Usb::describe));
            entry
        })
        .collect();
    let mut summary = match boards.len() {
        0 => "No dev board is attached. Ask a person to plug one in with a data cable.".to_string(),
        n => format!("{} attached:", plural(n, "board", "boards")),
    };
    for entry in &boards {
        let _ = write!(
            summary,
            " {} on {}",
            entry["id"].as_str().unwrap_or("?"),
            entry["port"]["path"].as_str().unwrap_or("?")
        );
        if let Some(interface) = entry["interface"].as_str() {
            let _ = write!(summary, " ({interface})");
        }
        if let Some(name) = entry["name"].as_str() {
            let _ = write!(summary, " named {name}");
        }
        if entry["connected"] == false {
            summary.push_str(", not on the bus right now");
        }
        if let Some(session) = entry["session"].as_u64() {
            let _ = write!(summary, ", monitor session {session} open");
        }
        if let Some(lease) = entry["lease"].as_str() {
            let _ = write!(summary, ", in use by {lease}");
        }
        if let Some(warning) = entry["port"]["warning"]["message"].as_str() {
            let _ = write!(
                summary,
                ". Warning: {warning} Tell the user before flashing; retrying will not help"
            );
        }
        summary.push(';');
    }
    let summary = summary.trim_end_matches(';').to_string();
    Reply::ok(summary, json!({ "boards": boards }))
}

pub fn board_info(call: &mut Call, args: &params::Board) -> Result<Reply, Error> {
    toolset::ensure(&[Tool::Espflash])?;
    let dir = call.dir(args.dir.as_deref());
    let target = call.target(Some(&dir), args.port.as_deref())?;
    let info = call
        .hub(&target.port)
        .borrow(&key(&target), Some(&call.holder()), |port| {
            espflash::board_info(Some(&port.path))
        })?;
    call.shared.remember_flash(&target.id, info.flash_bytes());
    let mut summary = format!("{} on {}", info.chip, target.port);
    for (label, item) in [
        ("revision", &info.revision),
        ("flash", &info.flash_size),
        ("crystal", &info.crystal),
        ("MAC", &info.mac),
    ] {
        if let Some(item) = item {
            let _ = write!(summary, ", {label} {item}");
        }
    }
    summary.push_str(". Reading it reset the board.");
    Ok(Reply::ok(summary, json!({ "board": target, "info": info })))
}

const FLASH_HEX_LIMIT: u64 = 4096;

pub fn board_firmware(call: &mut Call, args: &params::Board) -> Result<Reply, Error> {
    toolset::ensure(&[Tool::Espflash])?;
    let dir = call.dir(args.dir.as_deref());
    let project = call.optional_project(args.dir.as_deref())?;
    let target = call.target(Some(&dir), args.port.as_deref())?;
    let read = call
        .hub(&target.port)
        .borrow(&key(&target), Some(&call.holder()), |port| {
            image::read_board(&port.path)
        })?;
    call.shared.remember_flash(&target.id, read.flash_size);
    let build = project.as_ref().map(image::build_of);
    let flash = read.flash(
        build
            .as_ref()
            .map(|(name, sha256)| (name.as_str(), sha256.as_str())),
    );
    let mut summary = format!("The board on {} runs {}", target.port, flash.describe());
    match (&project, &build) {
        (Some(project), Some((_, sha256))) if sha256.is_empty() => {
            let _ = write!(
                summary,
                "; {} has no release build to compare with, so build it first",
                project.name
            );
        }
        (None, _) => summary.push_str("; no project was given to compare with"),
        _ => {}
    }
    summary.push('.');
    let partitions: Vec<String> = flash
        .partitions
        .iter()
        .map(|partition| {
            let offset = partition
                .offset
                .map_or_else(String::new, |offset| format!(" at {offset:#x}"));
            format!("{} {}{offset}", partition.name, kib(partition.size))
        })
        .collect();
    if !partitions.is_empty() {
        let _ = write!(summary, " Partitions: {}", partitions.join(", "));
        if let Some(size) = flash.flash_size {
            let _ = write!(summary, ", on {} of flash", kib(size));
        }
        summary.push('.');
    }
    summary.push_str(" Reading it reset the board.");
    Ok(Reply::ok(
        summary,
        json!({ "board": target, "flash": flash }),
    ))
}

pub fn flash_read(call: &mut Call, args: &params::FlashRead) -> Result<Reply, Error> {
    let (Some(address), Some(length)) = (args.address.value(), args.length.value()) else {
        return Ok(Reply::invalid(
            "flash_read",
            "address and length are numbers, in decimal or as 0x hex",
        ));
    };
    espflash::check_range(address, length, None)?;
    if args.path.is_none() && length > FLASH_HEX_LIMIT {
        return Ok(Reply::invalid(
            "flash_read",
            format!("{length} bytes is more than the {FLASH_HEX_LIMIT} returned as hex; pass path to write them to a file"),
        ));
    }
    toolset::ensure(&[Tool::Espflash])?;
    let dir = call.dir(args.dir.as_deref());
    let target = call.target(Some(&dir), args.port.as_deref())?;
    let hub = call.hub(&target.port);
    let holder = call.holder();
    let board = key(&target);
    if let Some(path) = &args.path {
        let path = dir.join(path);
        let flash = hub.borrow(&board, Some(&holder), |port| {
            espflash::read_flash(&port.path, address, length, &path)
        })?;
        call.shared.remember_flash(&target.id, flash);
        let sha256 = std::fs::read(&path)
            .map(|bytes| espx_core::fetch::sha256_bytes(&bytes))
            .unwrap_or_default();
        return Ok(Reply::ok(
            format!(
                "Wrote {length} bytes of the board's flash from {address:#x} to {}. Reading it reset the board.",
                path.display()
            ),
            json!({ "board": target, "address": address, "length": length, "path": path, "sha256": sha256 }),
        ));
    }
    let (bytes, flash) = hub.borrow(&board, Some(&holder), |port| {
        espflash::read_flash_bytes(&port.path, address, length)
    })?;
    call.shared.remember_flash(&target.id, flash);
    let erased = bytes.iter().all(|byte| *byte == 0xff);
    let mut summary = format!("Read {length} bytes of the board's flash from {address:#x}");
    if erased {
        summary.push_str("; every byte is 0xff, so that part of the flash is erased");
    }
    summary.push_str(". Reading it reset the board.");
    let body = image::hex_lines(address, &bytes).join("\n");
    Ok(Reply::ok(
        summary,
        json!({ "board": target, "address": address, "length": length, "hex": espx_core::event::hex(&bytes) }),
    )
    .with_body(body))
}

pub fn project_new(call: &Call, args: &params::New) -> Result<Reply, Error> {
    let target = scaffold::resolve(args.chip.as_deref(), args.board.as_deref())?;
    let dir = call.dir(args.dir.as_deref());
    std::fs::create_dir_all(&dir).map_err(|source| Error::WriteFailed {
        path: dir.display().to_string(),
        source,
    })?;
    let mut log = Vec::new();
    let path = scaffold::create(
        target,
        &NewProject {
            name: &args.name,
            dir: &dir,
            port: args.port.as_deref(),
            board_id: args.board_id.as_deref(),
            options: &args.options,
            interactive: false,
        },
        Sink::Lines(&mut |line| log.push(line)),
    )?;
    let project = Project::open(&path)?;
    let mut summary = format!(
        "Created {} in {}. Its AGENTS.md describes the espx loop",
        project.describe(),
        path.display()
    );
    if let Some(board) = target.board {
        let _ = write!(summary, " and the {} pins", board.name);
    }
    summary.push('.');
    match &args.board_id {
        Some(id) => {
            let _ = write!(summary, " espx.toml binds board {id}, so flash and reset are allowed on it.");
        }
        None => summary.push_str(" No board is bound: pass board_id (from devices) to allow flashing, or add [board] id to espx.toml."),
    }
    let _ = write!(summary, " Next: build with dir `{}`.", path.display());
    let tail: Vec<String> = log.iter().rev().take(20).rev().cloned().collect();
    Ok(Reply::ok(
        summary,
        json!({
            "project": project,
            "agents": path.join(scaffold::AGENTS_FILE),
            "board_id": args.board_id,
            "log": tail,
        }),
    ))
}

fn binary_bytes(project: &Project) -> Option<u64> {
    project
        .release_binary()
        .and_then(|path| std::fs::metadata(path).ok())
        .map(|meta| meta.len())
}

pub fn project_info(call: &Call, args: &params::Dir) -> Result<Reply, Error> {
    let project = call.project(args.dir.as_deref())?;
    let config = ProjectConfig::load(&project.dir)?;
    let locked = deps::read(&project).ok();
    let mut summary = format!("{} in {}", project.describe(), project.dir.display());
    match project.release_binary() {
        Some(path) => {
            let _ = write!(summary, "; release binary {}", path.display());
        }
        None => summary.push_str("; not built yet"),
    }
    if let Some(id) = config.board_id() {
        let _ = write!(summary, "; bound to board {id}");
    }
    summary.push('.');
    Ok(Reply::ok(
        summary,
        json!({
            "project": project,
            "binary": project.release_binary(),
            "binary_bytes": binary_bytes(&project),
            "config": config,
            "crates": locked,
        }),
    ))
}

pub fn deps(call: &Call, args: &params::Dir) -> Result<Reply, Error> {
    let project = call.project(args.dir.as_deref())?;
    let crates = deps::read(&project)?;
    let listed: Vec<String> = crates
        .iter()
        .map(|dep| format!("{} {}", dep.name, dep.version))
        .collect();
    Ok(Reply::ok(
        format!("Cargo.lock resolves {}.", listed.join(", ")),
        json!({ "crates": crates }),
    ))
}

const MEMORY_TOP: usize = 20;
const MEMORY_TOP_LIMIT: usize = 200;
const MEMORY_SUMMARY: usize = 5;

fn region_text(region: &footprint::RegionUse) -> String {
    let mut text = format!("{} {}", region.name, kib(region.used));
    if let (Some(capacity), Some(fraction)) = (region.capacity, region.fraction()) {
        let _ = write!(
            text,
            " of {} {} ({:.0}%)",
            kib(capacity),
            region.kind.capacity(),
            fraction * 100.0
        );
        if let Some(basis) = region.basis {
            let _ = write!(text, " {}", basis.describe());
        }
    }
    if let Some(stack) = region.stack {
        let _ = write!(text, ", the rest ({}) is the stack", kib(stack));
    }
    text
}

pub fn memory_map(call: &Call, args: &params::MemoryMap) -> Result<Reply, Error> {
    let project = call.project(args.dir.as_deref())?;
    let query = footprint::Query {
        region: args.region.clone(),
        section: None,
        krate: args.krate.clone(),
        top: Some(args.top.unwrap_or(MEMORY_TOP).clamp(1, MEMORY_TOP_LIMIT)),
    };
    let map =
        footprint::of_project(&project, call.shared.flash_for(&project.dir))?.narrow(&query)?;
    let regions: Vec<String> = map
        .regions
        .iter()
        .filter(|region| region.used > 0)
        .map(region_text)
        .collect();
    let mut summary = format!("{}: {}.", project.describe(), regions.join("; "));
    let within = match &args.region {
        Some(name) => map.region_named(name)?.name.clone(),
        None => map
            .region(RegionKind::Flash)
            .next()
            .map_or_else(String::new, |flash| flash.name.clone()),
    };
    let crates: Vec<String> = map
        .crates
        .iter()
        .filter(|crate_use| crate_use.region == within)
        .take(MEMORY_SUMMARY)
        .map(|crate_use| {
            format!(
                "{} {}",
                footprint::crate_label(crate_use.name.as_deref()),
                kib(crate_use.bytes)
            )
        })
        .collect();
    if !crates.is_empty() {
        let _ = write!(
            summary,
            " Biggest crates in {within}: {}.",
            crates.join(", ")
        );
    }
    let symbols: Vec<String> = map
        .symbols
        .iter()
        .take(MEMORY_SUMMARY)
        .map(|symbol| format!("{} {}", symbol.name, kib(symbol.size)))
        .collect();
    if symbols.is_empty() {
        summary.push_str(" No symbols match.");
    } else {
        let _ = write!(summary, " Biggest symbols: {}.", symbols.join(", "));
    }
    Ok(Reply::ok(summary, json!({ "footprint": map })))
}

fn probed(
    call: &mut Call,
    dir: Option<&str>,
    port: Option<&str>,
    chip: Option<&str>,
) -> Result<(BoardTarget, &'static Chip), Error> {
    let path = call.dir(dir);
    let project = call.optional_project(dir)?;
    let target = call.target(Some(&path), port)?;
    let attached = peek::port_of(&target);
    let chip = peek::chip_of(chip, project.as_ref(), attached.as_ref(), &target.port)?;
    probe::chip(chip.id)?;
    Ok((target, chip))
}

pub fn memory_read(call: &mut Call, args: &params::MemoryRead) -> Result<Reply, Error> {
    let what = match (
        &args.symbol,
        args.address.as_ref().map(params::Number::value),
    ) {
        (Some(symbol), None) => symbol.clone(),
        (None, Some(Some(address))) => format!("{address:#x}"),
        (None, Some(None)) => {
            return Ok(Reply::invalid(
                "memory_read",
                "address is a number, in decimal or as 0x hex",
            ))
        }
        _ => {
            return Ok(Reply::invalid(
                "memory_read",
                "give symbol or address, one of the two",
            ))
        }
    };
    let kind = match args.kind.as_deref().map(ValueKind::named) {
        None => None,
        Some(Some(kind)) => Some(kind),
        Some(None) => {
            return Ok(Reply::invalid(
                "memory_read",
                "as is one of u8, u16, u32, u64, i8, i16, i32, i64, f32, f64, bool or hex",
            ))
        }
    };
    let length = match args.length.as_ref().map(params::Number::value) {
        None => None,
        Some(Some(length)) => Some(length),
        Some(None) => {
            return Ok(Reply::invalid(
                "memory_read",
                "length is a number, in decimal or as 0x hex",
            ))
        }
    };
    let (target, chip) = probed(
        call,
        args.dir.as_deref(),
        args.port.as_deref(),
        args.chip.as_deref(),
    )?;
    let dir = call.dir(args.dir.as_deref());
    let mut wanted = peek::target(&what, length, kind, || {
        footprint::of_project(&Project::open(&dir)?, None)
    })?;
    let kind = kind.unwrap_or_else(|| ValueKind::guess(wanted.size));
    if let Some(width) = kind.width().filter(|width| *width > wanted.size) {
        wanted.size = width;
    }
    let reading = peek::read(
        &call.hub(&target.port),
        &key(&target),
        chip,
        &wanted,
        kind,
        Some(&call.holder()),
    )?;
    let section = wanted
        .section
        .as_deref()
        .map_or_else(String::new, |section| format!(" in {section}"));
    let mut summary = format!(
        "{} at {:#010x} ({}{section}) on {} reads {} as {}",
        wanted.label(),
        wanted.address,
        plural(
            usize::try_from(wanted.size).unwrap_or(usize::MAX),
            "byte",
            "bytes"
        ),
        target.port,
        reading.value,
        kind.name()
    );
    if reading.truncated {
        summary.push_str("; only its first 1024 bytes were read");
    }
    summary.push('.');
    if wanted.name.is_some() {
        summary.push_str(" The address comes from the project's release build; if the board may run another build, flash it first (board_firmware tells).");
    }
    let bytes = espx_core::event::unhex(&reading.hex).unwrap_or_default();
    let body = image::hex_lines(wanted.address, &bytes).join("\n");
    Ok(Reply::ok(
        summary,
        json!({ "board": target, "chip": chip.id, "reading": reading }),
    )
    .with_body(body))
}

pub fn pins_read(call: &mut Call, args: &params::PinsRead) -> Result<Reply, Error> {
    let (target, chip) = probed(
        call,
        args.dir.as_deref(),
        args.port.as_deref(),
        args.chip.as_deref(),
    )?;
    let mut pins = peek::read_pins(
        &call.hub(&target.port),
        &key(&target),
        chip,
        Some(&call.holder()),
    )?;
    if let Some(wanted) = &args.gpio {
        pins.pins.retain(|pin| wanted.contains(&pin.gpio));
    }
    let level = |high: bool| if high { "high" } else { "low" };
    let outputs: Vec<String> = pins
        .pins
        .iter()
        .filter(|pin| pin.is_output() && pin.label.is_none())
        .map(|pin| format!("GPIO{} {}", pin.gpio, level(pin.shown_level())))
        .collect();
    let functions: Vec<String> = pins
        .pins
        .iter()
        .filter_map(|pin| {
            let label = pin.label.as_ref()?;
            Some(format!("GPIO{} {label}", pin.gpio))
        })
        .collect();
    let inputs = pins
        .pins
        .iter()
        .filter(|pin| !pin.is_output() && pin.label.is_none() && pin.pad.input_enabled)
        .map(|pin| format!("GPIO{} {}", pin.gpio, level(pin.level)))
        .collect::<Vec<_>>();
    let mut summary = format!(
        "Read {} of the {} on {}",
        plural(pins.pins.len(), "GPIO", "GPIOs"),
        chip.name,
        target.port
    );
    for (title, list) in [
        ("GPIO outputs", &outputs),
        ("Inputs", &inputs),
        ("Peripheral and fixed pins", &functions),
    ] {
        if !list.is_empty() {
            let _ = write!(summary, ". {title}: {}", list.join(", "));
        }
    }
    summary.push('.');
    Ok(Reply::ok(
        summary,
        json!({ "board": target, "chip": chip.id, "pins": pins }),
    ))
}

pub fn context(call: &Call, args: &params::Context) -> Result<Reply, Error> {
    let dir = call.dir(args.dir.as_deref());
    let mut gathered = context::gather(&dir, args.board.as_deref())?;
    let boards = call.shared.boards();
    gathered.attached = Some(boards.iter().map(|state| state.port.clone()).collect());
    let mut text = context::markdown(&gathered);
    let sessions = call.shared.session_list();
    if !sessions.is_empty() {
        text.push_str("\n## Monitor sessions\n\n");
        for (id, meta) in &sessions {
            let _ = writeln!(text, "- session {} on `{}`", id.0, meta.port);
        }
    }
    let summary = format!(
        "{} with esp-hal {}{}.",
        gathered.project.describe(),
        gathered
            .hal()
            .map_or("(unknown version)", |hal| hal.version.as_str()),
        gathered
            .board
            .map(|board| format!(" on a {}", board.name))
            .unwrap_or_default()
    );
    Ok(Reply::ok(
        summary,
        json!({ "context": gathered, "boards": boards, "sessions": sessions.iter().map(|(id, meta)| json!({"session": id.0, "port": meta.port})).collect::<Vec<_>>() }),
    )
    .with_body(text))
}

fn cargo_line(job: &Job, all: &mut Vec<String>, line: String) {
    let trimmed = line.trim_start();
    if [
        "Compiling",
        "Finished",
        "Building",
        "Flashing",
        "Connecting",
        "Chip type",
    ]
    .iter()
    .any(|prefix| trimmed.starts_with(prefix))
    {
        job.progress(trimmed.to_string(), None);
    }
    job.line(line.clone());
    all.push(line);
}

fn rendered(diagnostic: &Diagnostic) -> String {
    diagnostic.rendered.clone().unwrap_or_else(|| {
        let place = diagnostic
            .place()
            .map(|place| format!("\n  --> {place}"))
            .unwrap_or_default();
        format!("{}: {}{place}", diagnostic.level, diagnostic.message)
    })
}

fn diagnostics_body(found: &[Diagnostic]) -> String {
    let mut body = String::new();
    for diagnostic in found.iter().take(MAX_DIAGNOSTICS) {
        let text = rendered(diagnostic);
        if body.len() + text.len() > BODY_BYTES {
            break;
        }
        body.push_str(text.trim_end());
        body.push_str("\n\n");
    }
    body.trim_end().to_string()
}

fn first(kind: &str, found: &[&Diagnostic]) -> String {
    let Some(diagnostic) = found.first() else {
        return String::new();
    };
    let code = diagnostic
        .code
        .as_ref()
        .map(|code| format!("{code} "))
        .unwrap_or_default();
    let place = diagnostic
        .place()
        .map(|place| format!(" at {place}"))
        .unwrap_or_default();
    format!(
        " with {}. First: {code}{}{place}.",
        plural(found.len(), kind, &format!("{kind}s")),
        diagnostic.message
    )
}

fn kib(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes >= 1 << 20 {
        format!("{:.1} MiB", bytes as f64 / f64::from(1u32 << 20))
    } else {
        format!("{} KiB", bytes.div_ceil(1024))
    }
}

fn describe_size(size: &Size) -> String {
    let mut text = format!("flash {}", kib(size.flash));
    if let Some(partition) = size.partition() {
        let _ = write!(
            text,
            " of the {} app partition {} ({:.0}%)",
            kib(partition.size),
            partition.basis.describe(),
            size.flash as f64 * 100.0 / partition.size.max(1) as f64
        );
    }
    let _ = write!(text, ", RAM {}", kib(size.ram));
    text
}

pub struct Built {
    pub size: Option<Size>,
    pub diagnostics: Vec<Diagnostic>,
    pub elapsed_ms: u128,
}

pub enum Compiled {
    Built(Built),
    Failed(Box<Reply>),
}

pub fn compile(
    project: &Project,
    extra: &[String],
    board_flash: Option<u64>,
    job: &Job,
) -> Result<Compiled, Error> {
    let started = Instant::now();
    let mut lines = Vec::new();
    let mut found: Vec<Diagnostic> = Vec::new();
    let mut size = None;
    let result = cargo::build(
        project,
        extra,
        false,
        board_flash,
        Sink::Cancellable(&mut |line| cargo_line(job, &mut lines, line), &job.cancel),
        &mut |event| match event {
            Event::Diagnostic(diagnostic) if !diagnostic.is_summary() => {
                found.push(diagnostic.clone());
            }
            Event::Size(measured) => size = Some(*measured),
            Event::Line { text, .. } => job.line(text.clone()),
            Event::Warning { message } => job.line(format!("warning: {message}")),
            _ => {}
        },
    );
    let elapsed_ms = started.elapsed().as_millis();
    match result {
        Ok(measured) => Ok(Compiled::Built(Built {
            size: measured.or(size),
            diagnostics: found,
            elapsed_ms,
        })),
        Err(Error::Interrupted) => Err(Error::Interrupted),
        Err(error @ (Error::BuildFailed { .. } | Error::ImageTooLarge { .. })) => Ok(
            Compiled::Failed(Box::new(build_failure(&error, &found, size, &lines))),
        ),
        Err(error) => Err(error),
    }
}

fn build_failure(
    error: &Error,
    found: &[Diagnostic],
    size: Option<Size>,
    lines: &[String],
) -> Reply {
    let errors: Vec<&Diagnostic> = found.iter().filter(|d| d.level == "error").collect();
    let mut ordered: Vec<Diagnostic> = errors.iter().map(|d| (*d).clone()).collect();
    ordered.extend(found.iter().filter(|d| d.level != "error").cloned());
    ordered.truncate(MAX_DIAGNOSTICS);
    let summary = match (error, errors.is_empty()) {
        (Error::ImageTooLarge { .. }, _) => format!(
            "{error} {}",
            size.as_ref().map(describe_size).unwrap_or_default()
        ),
        (_, false) => format!("The build failed{}", first("error", &errors)),
        (_, true) => error.to_string(),
    };
    let body = if ordered.is_empty() {
        tail(lines, 30).join("\n")
    } else {
        diagnostics_body(&ordered)
    };
    Reply::fail(
        summary.trim().to_string(),
        json!({
            "error": error.report(),
            "diagnostics": ordered,
            "size": size,
            "tail": if ordered.is_empty() { tail(lines, 30) } else { Vec::new() },
        }),
    )
    .with_body(body)
}

pub fn build(call: &Call, args: &params::Build, job: &Job) -> Result<Reply, Error> {
    let project = call.project(args.dir.as_deref())?;
    let board_flash = call.shared.flash_for(&project.dir);
    let built = match compile(&project, &args.extra, board_flash, job)? {
        Compiled::Built(built) => built,
        Compiled::Failed(reply) => return Ok(*reply),
    };
    let warnings: Vec<&Diagnostic> = built
        .diagnostics
        .iter()
        .filter(|d| d.level != "error")
        .take(MAX_DIAGNOSTICS)
        .collect();
    let mut summary = format!(
        "Built {} in {}",
        project.describe(),
        seconds(built.elapsed_ms)
    );
    if let Some(size) = &built.size {
        let _ = write!(summary, ": {}", describe_size(size));
    }
    if warnings.is_empty() {
        summary.push_str(", no warnings.");
    } else {
        summary.push_str(&first("warning", &warnings));
    }
    let owned: Vec<Diagnostic> = warnings.iter().map(|d| (*d).clone()).collect();
    Ok(Reply::ok(
        summary,
        json!({
            "project": project,
            "binary": project.release_binary(),
            "size": built.size,
            "elapsed_ms": built.elapsed_ms,
            "diagnostics": owned,
        }),
    )
    .with_body(diagnostics_body(&owned)))
}

fn tail(lines: &[String], count: usize) -> Vec<String> {
    lines[lines.len().saturating_sub(count)..].to_vec()
}

fn flash_with_retry(
    call: &Call,
    job: &Job,
    project: &Project,
    board: &BoardId,
    baud: Option<u32>,
    extra: &[String],
) -> Flashed {
    recover::flash_with_retry(
        baud,
        || {
            if job.is_cancelled() {
                return false;
            }
            job.line("espx: the bootloader did not answer; retrying at 115200 baud");
            true
        },
        |baud, lines| {
            call.hub(board.as_str()).flash(
                board,
                project,
                FlashOptions {
                    baud,
                    extra: extra.to_vec(),
                    holder: Some(call.holder()),
                },
                &mut |output| match output {
                    FlashOutput::Line(line) => cargo_line(job, lines, line.to_string()),
                    FlashOutput::Written(written) => job.progress(
                        format!(
                            "Writing {:#x}: {}/{} blocks ({}%)",
                            written.offset,
                            written.done,
                            written.total,
                            written.percent()
                        ),
                        None,
                    ),
                },
            )
        },
    )
}

fn flash_failure(error: &Error, flashed: &Flashed, port: &str) -> Result<Reply, Error> {
    if matches!(error, Error::Interrupted) {
        return Err(Error::Interrupted);
    }
    let busy = recover::busy_port(&flashed.lines, port);
    let mut reply = Reply::from_error(busy.as_ref().unwrap_or(error))
        .with("tail", json!(tail(&flashed.lines, 30)))
        .with("retried", json!(flashed.retried))
        .with_body(tail(&flashed.lines, 30).join("\n"));
    if let Some(needs) = flashed.needs_human() {
        reply.summary = format!("Flashing failed and needs a person: {}", needs.message);
        reply = reply.with("needs_human", value(&needs));
    }
    Ok(reply)
}

fn boot_after(hub: &Handle, session: SessionId, from: Cursor) -> Option<(BootReason, String)> {
    let deadline = Instant::now() + BOOT_WAIT;
    let mut cursor = from;
    while Instant::now() < deadline {
        let left = deadline.saturating_duration_since(Instant::now());
        let batch = hub
            .read(
                session,
                cursor,
                256,
                left.min(READ_SLICE),
                &Filter::default(),
            )
            .ok()?;
        cursor = batch.next;
        for item in batch.events {
            if let Event::Boot { reason, raw, .. } = item.event {
                return Some((reason, raw));
            }
        }
    }
    None
}

fn boot_value(boot: Option<&(BootReason, String)>) -> Value {
    boot.map_or(
        Value::Null,
        |(reason, raw)| json!({ "reason": reason, "raw": raw }),
    )
}

fn project_baud(project: &Project, baud: Option<u32>) -> Result<Option<u32>, Error> {
    Ok(baud.or(ProjectConfig::load(&project.dir)?.baud()))
}

pub fn flash(call: &mut Call, args: &params::Flash, job: &Job) -> Result<Reply, Error> {
    let project = call.project(args.dir.as_deref())?;
    let target = call.target(Some(&project.dir), args.port.as_deref())?;
    Call::allow(Action::Flash, &target, Some(&project.dir))?;
    let baud = project_baud(&project, args.baud)?;
    let started = Instant::now();
    let built = if args.extra.is_empty() {
        match compile(&project, &[], call.shared.flash_of(&target.id), job)? {
            Compiled::Built(built) => Some(built),
            Compiled::Failed(reply) => return Ok(*reply),
        }
    } else {
        None
    };
    let board = key(&target);
    let session = call.shared.session_for(board.as_str()).map(|(id, _)| id);
    let from = session.and_then(|session| call.hub(board.as_str()).end(session).ok());
    let flashed = flash_with_retry(call, job, &project, &board, baud, &args.extra);
    call.shared
        .remember_flash(&target.id, flashed.board_flash(&project.dir, &args.extra));
    if let Err(error) = &flashed.result {
        return flash_failure(error, &flashed, &target.port);
    }
    let boot = session
        .zip(from)
        .and_then(|(session, from)| boot_after(&call.hub(board.as_str()), session, from));
    let mut summary = format!(
        "Flashed {} to {} in {}",
        project.describe(),
        target.port,
        seconds(started.elapsed().as_millis())
    );
    if let Some(size) = built.as_ref().and_then(|built| built.size.as_ref()) {
        let _ = write!(summary, " ({})", describe_size(size));
    }
    summary.push('.');
    match (session, &boot) {
        (Some(id), Some((reason, _))) => {
            let _ = write!(summary, " It booted again ({}); monitor session {} follows the new boot, read it with monitor_read since \"boot\".", reason.describe(), id.0);
        }
        (Some(id), None) => {
            let _ = write!(summary, " Monitor session {} follows the new boot; read it with monitor_read since \"boot\".", id.0);
        }
        (None, _) => summary
            .push_str(" Watch it boot with monitor_start and monitor_read, or use run next time."),
    }
    Ok(Reply::ok(
        summary,
        json!({
            "project": project,
            "board": target,
            "elapsed_ms": started.elapsed().as_millis(),
            "size": built.and_then(|built| built.size),
            "session": session,
            "boot": boot_value(boot.as_ref()),
            "retried": flashed.retried,
        }),
    ))
}

pub fn erase(call: &mut Call, args: &params::Erase, job: &Job) -> Result<Reply, Error> {
    toolset::ensure(&[Tool::Espflash])?;
    let dir = call.dir(args.dir.as_deref());
    let target = call.target(Some(&dir), args.port.as_deref())?;
    Call::allow(Action::Erase, &target, Some(&dir))?;
    let mut lines = Vec::new();
    call.hub(&target.port)
        .borrow(&key(&target), Some(&call.holder()), |port| {
            espflash::erase_flash(
                Some(&port.path),
                Sink::Cancellable(&mut |line| cargo_line(job, &mut lines, line), &job.cancel),
            )
        })?;
    Ok(Reply::ok(
        format!(
            "Erased the whole flash of the board on {}. It has no firmware until the next flash.",
            target.port
        ),
        json!({ "board": target }),
    ))
}

pub fn reset(call: &mut Call, args: &params::Board) -> Result<Reply, Error> {
    let dir = call.dir(args.dir.as_deref());
    let target = call.target(Some(&dir), args.port.as_deref())?;
    Call::allow(Action::Reset, &target, Some(&dir))?;
    let board = key(&target);
    let session = call.shared.session_for(board.as_str()).map(|(id, _)| id);
    let from = session.and_then(|session| call.hub(board.as_str()).end(session).ok());
    call.hub(board.as_str())
        .reset(&board, Some(&call.holder()))?;
    let boot = session
        .zip(from)
        .and_then(|(session, from)| boot_after(&call.hub(board.as_str()), session, from));
    let summary = match (session, &boot) {
        (Some(id), Some((reason, raw))) => format!(
            "Reset the board on {}; it booted again ({}, `{raw}`). Session {} sees the new boot; read it with monitor_read since \"boot\".",
            target.port,
            reason.describe(),
            id.0
        ),
        (Some(id), None) => format!(
            "Reset the board on {}. Session {} sees the new boot; read it with monitor_read since \"boot\".",
            target.port, id.0
        ),
        (None, _) => format!(
            "Reset the board on {}. Open a session with monitor_start to watch it boot.",
            target.port
        ),
    };
    Ok(Reply::ok(
        summary,
        json!({ "board": target, "session": session, "boot": boot_value(boot.as_ref()) }),
    ))
}

pub struct Watched {
    pub events: Vec<Sequenced>,
    pub next: Cursor,
    pub dropped: u64,
    pub expected: Vec<String>,
    pub matched: Option<String>,
    pub rejected: Option<(String, String)>,
    pub full: bool,
}

pub struct Watch<'a> {
    pub session: SessionId,
    pub cursor: Cursor,
    pub filter: &'a Filter,
    pub script: &'a Script,
    pub wait: Duration,
    pub max: usize,
    pub cancel: &'a AtomicBool,
}

fn event_text(event: &Event) -> Option<String> {
    match event {
        Event::Line { text, .. } => Some(plain(text)),
        Event::Panic { message, .. } => Some(message.clone()),
        Event::Exception { kind, .. } => Some(kind.clone()),
        _ => None,
    }
}

fn waits(script: &Script) -> bool {
    !script.expect.is_empty() || !script.reject.is_empty()
}

pub fn watch(hub: &Handle, watch: &Watch) -> Result<Watched, Error> {
    let deadline = Instant::now() + watch.wait;
    let script = watch.script;
    let mut watched = Watched {
        events: Vec::new(),
        next: watch.cursor,
        dropped: 0,
        expected: Vec::new(),
        matched: None,
        rejected: None,
        full: false,
    };
    loop {
        if watch.cancel.load(Ordering::SeqCst) {
            return Err(Error::Interrupted);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        let room = watch.max.saturating_sub(watched.events.len());
        let batch = hub.read(
            watch.session,
            watched.next,
            room,
            left.min(READ_SLICE),
            watch.filter,
        )?;
        watched.dropped += batch.dropped;
        watched.next = batch.next;
        for item in batch.events {
            let seq = item.seq;
            let text = event_text(&item.event);
            watched.events.push(item);
            let Some(text) = text else {
                continue;
            };
            if let Some(reject) = script.reject.iter().find(|re| re.is_match(&text)) {
                watched.rejected = Some((reject.as_str().to_string(), text));
                watched.next = Cursor(seq + 1);
                return Ok(watched);
            }
            let Some(expect) = script
                .expect
                .get(watched.expected.len())
                .filter(|re| re.is_match(&text))
            else {
                continue;
            };
            watched.expected.push(expect.as_str().to_string());
            if watched.expected.len() == script.expect.len() {
                watched.matched = Some(expect.as_str().to_string());
                watched.next = Cursor(seq + 1);
                return Ok(watched);
            }
        }
        if watched.events.len() >= watch.max {
            watched.full = true;
            return Ok(watched);
        }
        if !waits(script) && !watched.events.is_empty() {
            return Ok(watched);
        }
        if Instant::now() >= deadline {
            return Ok(watched);
        }
    }
}

fn compile_pattern(pattern: Option<&str>) -> Result<Option<Regex>, Error> {
    pattern
        .map(|pattern| {
            Regex::new(pattern).map_err(|e| Error::BadPattern {
                pattern: pattern.to_string(),
                message: e.to_string(),
            })
        })
        .transpose()
}

fn script(until: Option<&String>, expect: &[String], reject: &[String]) -> Result<Script, Error> {
    let expect: Vec<String> = until.into_iter().chain(expect).cloned().collect();
    Script::script(&expect, reject, None)
}

fn first_crash(shaped: &Shaped) -> Option<String> {
    shaped
        .events
        .iter()
        .find(|event| matches!(event["event"].as_str(), Some("panic" | "exception")))
        .map(|event| {
            let headline = match event["event"].as_str() {
                Some("exception") => {
                    let address = event["address"]
                        .as_u64()
                        .map(|address| format!(" at {address:#010x}"))
                        .unwrap_or_default();
                    format!(
                        "the CPU raised {}{address}",
                        event["kind"].as_str().unwrap_or("an exception")
                    )
                }
                _ => format!(
                    "the firmware panicked: {}",
                    event["message"].as_str().unwrap_or("")
                ),
            };
            let place = event["frames"]
                .as_array()
                .and_then(|frames| frames.iter().find(|frame| frame.get("source").is_some()))
                .and_then(|frame| {
                    Some(format!(
                        " in {} at {}:{}",
                        frame["function"].as_str()?,
                        frame["file"].as_str()?,
                        frame["line"].as_u64()?
                    ))
                })
                .unwrap_or_default();
            format!("{headline}{place}")
        })
}

fn boots(shaped: &Shaped) -> Vec<BootReason> {
    shaped
        .events
        .iter()
        .filter(|event| event["event"] == "boot")
        .filter_map(|event| serde_json::from_value(event["reason"].clone()).ok())
        .collect()
}

pub fn boot_summary(reasons: &[BootReason]) -> String {
    let Some(last) = reasons.last() else {
        return String::new();
    };
    let mut text = if reasons.len() == 1 {
        format!(" The board booted once ({}).", last.describe())
    } else {
        let listed: Vec<&str> = reasons.iter().map(|reason| reason.describe()).collect();
        format!(
            " The board booted {} times: {}.",
            reasons.len(),
            listed.join(", ")
        )
    };
    let note = match last {
        BootReason::Watchdog => {
            " It was rebooted by the watchdog: something blocked or looped without feeding it."
        }
        BootReason::Panic => " It rebooted after a panic.",
        BootReason::Brownout => " It browned out: the supply voltage dropped.",
        _ => "",
    };
    text.push_str(note);
    if reasons.len() > 2 && reasons.iter().all(|reason| reason == last) {
        text.push_str(" It is stuck in a reset loop.");
    }
    text
}

const PLOTTED_SERIES: usize = 16;
const DESCRIBED_SERIES: usize = 6;

fn plotted(events: &[Sequenced]) -> (Vec<Summary>, usize) {
    let mut plot = Plot::new(PLOTTED_SERIES, 1);
    for item in events {
        plot.push(item.ts, &item.event);
    }
    (plot.summaries(), plot.left_out().len())
}

pub fn series_summary(series: &[Summary], left_out: usize) -> String {
    if series.is_empty() {
        return String::new();
    }
    let described: Vec<String> = series
        .iter()
        .take(DESCRIBED_SERIES)
        .map(|summary| {
            let unit = summary
                .unit
                .as_deref()
                .map(|unit| format!(" {unit}"))
                .unwrap_or_default();
            if summary.count == 1 {
                format!("{} {}{unit}", summary.name, summary.last)
            } else {
                format!(
                    "{} {} to {}{unit}, last {} ({} samples)",
                    summary.name, summary.min, summary.max, summary.last, summary.count
                )
            }
        })
        .collect();
    let more = series.len().saturating_sub(DESCRIBED_SERIES) + left_out;
    let more = if more > 0 {
        format!(", and {} more", plural(more, "series", "series"))
    } else {
        String::new()
    };
    format!(" Values: {}{more}.", described.join("; "))
}

pub struct LogReply<'a> {
    pub session: SessionId,
    pub port: String,
    pub script: &'a Script,
    pub wait: Duration,
    pub since_boot: bool,
}

fn script_summary(watched: &Watched, request: &LogReply) -> String {
    let script = request.script;
    if let Some((pattern, line)) = &watched.rejected {
        return format!(" Rejected: `{pattern}` matched \"{line}\".");
    }
    match (&watched.matched, script.expect.len()) {
        (Some(pattern), 1) => format!(" Matched `{pattern}`."),
        (Some(pattern), n) => format!(" Matched all {n} expected patterns, the last `{pattern}`."),
        (None, 0) => String::new(),
        (None, n) => {
            let pending = script.expect[watched.expected.len()].as_str();
            let done = if watched.expected.is_empty() {
                String::new()
            } else {
                format!(
                    "{} of {n} expected patterns matched; ",
                    watched.expected.len()
                )
            };
            format!(
                " {done}No line matched `{pending}` within {} s.",
                request.wait.as_secs()
            )
        }
    }
}

fn log_reply(meta: &mut Meta, request: &LogReply, watched: &Watched, limits: Limits) -> Reply {
    let shaped = shape::shape(&watched.events, meta.root.as_deref(), limits);
    let next = watched
        .events
        .get(shaped.consumed)
        .map_or(watched.next, |item| Cursor(item.seq));
    let more = watched.full || shaped.truncated;
    meta.cursor = next;
    let mut summary = format!(
        "{} from {} (session {}{}): {}.",
        plural(watched.events.len(), "event", "events"),
        request.port,
        request.session.0,
        if request.since_boot {
            ", since boot"
        } else {
            ""
        },
        shaped.counts.describe()
    );
    summary.push_str(&script_summary(watched, request));
    let reasons = boots(&shaped);
    summary.push_str(&boot_summary(&reasons));
    let (series, left_out) = plotted(&watched.events[..shaped.consumed.min(watched.events.len())]);
    summary.push_str(&series_summary(&series, left_out));
    if let Some(crash) = first_crash(&shaped) {
        let mut chars = crash.chars();
        let crash = chars
            .next()
            .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
            .unwrap_or_default();
        let _ = write!(summary, " {crash}.");
    }
    if watched.dropped > 0 {
        let _ = write!(
            summary,
            " {} older events left the buffer before this read.",
            watched.dropped
        );
    }
    if more {
        summary.push_str(" More events are waiting; call monitor_read again.");
    }
    let body = if shaped.text.is_empty() {
        "(no events)".to_string()
    } else {
        shaped.text.clone()
    };
    Reply::ok(
        summary,
        json!({
            "session": request.session.0,
            "port": request.port,
            "cursor": next.0,
            "dropped": watched.dropped,
            "expected": watched.expected,
            "matched": watched.matched,
            "rejected": watched.rejected.as_ref().map(|(pattern, line)| json!({"pattern": pattern, "line": line})),
            "boots": reasons,
            "series": series,
            "more": more,
            "events": shaped.events,
        }),
    )
    .with_body(body)
}

fn session_meta(call: &Call, session: Option<u64>) -> Result<(SessionId, Meta), Error> {
    let sessions = call.shared.session_list();
    match session {
        Some(id) => sessions
            .into_iter()
            .find(|(sid, _)| sid.0 == id)
            .ok_or(Error::SessionClosed(id)),
        None => match sessions.as_slice() {
            [only] => Ok(only.clone()),
            [] => Err(Error::CommandFailed(
                "no monitor session is open. Open one with monitor_start or run.".to_string(),
            )),
            many => Err(Error::CommandFailed(format!(
                "several monitor sessions are open ({}); pass session",
                many.iter()
                    .map(|(id, meta)| format!("{} on {}", id.0, meta.port))
                    .collect::<Vec<_>>()
                    .join(", ")
            ))),
        },
    }
}

fn store_cursor(call: &Call, session: SessionId, meta: &Meta) {
    if let Some(stored) = call.shared.sessions().get_mut(&session) {
        stored.cursor = meta.cursor;
    }
}

struct Opened {
    session: SessionId,
    joined: bool,
    own: bool,
    start: Cursor,
    elf: Option<PathBuf>,
    defmt: bool,
}

fn open_session(
    call: &Call,
    board: BoardId,
    port: String,
    root: Option<PathBuf>,
    options: MonitorOptions,
) -> Result<Opened, Error> {
    let existing = call.shared.session_for(board.as_str()).map(|(id, _)| id);
    let attached = call.hub(board.as_str()).attach(&board, options)?;
    let root = attached.decoding.root.clone().or(root);
    let mut sessions = call.shared.sessions();
    let meta = sessions.entry(attached.session).or_insert(Meta {
        board,
        port,
        root: root.clone(),
        cursor: attached.start,
    });
    if root.is_some() {
        meta.root = root;
    }
    Ok(Opened {
        session: attached.session,
        joined: attached.joined,
        own: existing == Some(attached.session),
        start: attached.start,
        elf: attached.decoding.elf,
        defmt: attached.decoding.defmt,
    })
}

fn rewind(call: &Call, session: SessionId, cursor: Cursor) {
    if let Some(meta) = call.shared.sessions().get_mut(&session) {
        meta.cursor = cursor;
    }
}

pub fn run(call: &mut Call, args: &params::Run, job: &Job) -> Result<Reply, Error> {
    let script = script(args.until.as_ref(), &args.expect, &args.reject)?;
    let project = call.project(args.dir.as_deref())?;
    let target = call.target(Some(&project.dir), args.port.as_deref())?;
    Call::allow(Action::Flash, &target, Some(&project.dir))?;
    let baud = project_baud(&project, None)?;
    if args.extra.is_empty() {
        if let Compiled::Failed(reply) =
            compile(&project, &[], call.shared.flash_of(&target.id), job)?
        {
            return Ok(*reply);
        }
    }
    let board = key(&target);
    let session = open_session(
        call,
        board.clone(),
        target.port.clone(),
        Some(project.dir.clone()),
        MonitorOptions {
            reset: false,
            ..MonitorOptions::for_project(Some(&project))
        },
    )?
    .session;
    let from = call.hub(board.as_str()).end(session)?;
    let flashed = flash_with_retry(call, job, &project, &board, baud, &args.extra);
    call.shared
        .remember_flash(&target.id, flashed.board_flash(&project.dir, &args.extra));
    if let Err(error) = &flashed.result {
        return flash_failure(error, &flashed, &target.port);
    }
    job.progress("flashed; watching the boot log", None);
    let wait = Duration::from_secs(args.timeout_s.unwrap_or(if script.expect.is_empty() {
        5
    } else {
        30
    }));
    let filter = Filter {
        since_boot: true,
        ..Filter::default()
    };
    let max = args.max_events.unwrap_or(200).clamp(1, MAX_EVENTS);
    let watched = watch(
        &call.hub(board.as_str()),
        &Watch {
            session,
            cursor: from,
            filter: &filter,
            script: &script,
            wait,
            max,
            cancel: &job.cancel,
        },
    )?;
    let mut meta = session_meta(call, Some(session.0))?.1;
    let request = LogReply {
        session,
        port: target.port.clone(),
        script: &script,
        wait,
        since_boot: true,
    };
    let mut reply = log_reply(
        &mut meta,
        &request,
        &watched,
        Limits {
            max_events: max,
            ..Limits::default()
        },
    );
    store_cursor(call, session, &meta);
    reply.summary = format!(
        "Built and flashed {} to {}. {} Session {} stays open; continue with monitor_read.",
        project.describe(),
        target.port,
        reply.summary,
        session.0
    );
    reply.error =
        watched.rejected.is_some() || (!script.expect.is_empty() && watched.matched.is_none());
    Ok(reply.with("board", value(&target)))
}

pub fn monitor_start(call: &mut Call, args: &params::MonitorStart) -> Result<Reply, Error> {
    let project = call.optional_project(args.dir.as_deref())?;
    let wanted = hub::decoding(project.as_ref());
    let reset = args.reset.unwrap_or(true);
    let options = MonitorOptions {
        baud: args.baud,
        decoding: wanted.clone(),
        record: None,
        reset,
    };
    let dir = call.dir(args.dir.as_deref());
    let (board, port, target) = if let Some(path) = &args.replay {
        let port = call.shared.recordings.add(&call.dir(Some(path)))?;
        (BoardId(port.path.clone()), port.path, None)
    } else {
        let target = call.target(Some(&dir), args.port.as_deref())?;
        (key(&target), target.port.clone(), Some(target))
    };
    let root = project.map(|project| project.dir);
    let opened = open_session(call, board.clone(), port.clone(), root, options)?;
    let session = opened.session;
    let mut reset_done = false;
    let mut reset_skipped = None;
    if opened.joined && reset {
        let allowed = target.as_ref().map_or(Ok(()), |target| {
            Call::allow(Action::Reset, target, Some(&dir))
        });
        match allowed.and_then(|()| call.hub(board.as_str()).reset(&board, Some(&call.holder()))) {
            Ok(()) => {
                rewind(call, session, opened.start);
                reset_done = true;
            }
            Err(Error::Interrupted) => return Err(Error::Interrupted),
            Err(error) => reset_skipped = Some(error),
        }
    }
    let decoding = decoding_note(&opened, wanted.elf.as_deref(), wanted.defmt);
    let read = "Read it with monitor_read (since \"boot\" for the whole boot log, until a pattern to wait for a line).";
    let reset_note = match (&reset_skipped, reset_done) {
        (Some(error), _) => format!(" It was not reset: {error}"),
        (None, true) => " Reset the board, so monitor_read starts at the new boot.".to_string(),
        (None, false) if opened.joined && !opened.own => {
            " Left it running; monitor_read starts at what arrives after this call.".to_string()
        }
        (None, false) => String::new(),
    };
    let summary = if opened.own {
        format!(
            "Monitor session {} was already open on {port}{decoding}.{reset_note} {read}",
            session.0
        )
    } else if opened.joined {
        format!(
            "Joined monitor session {}, which another espx process already had open on {port} (board {board}){decoding}.{reset_note} {read}",
            session.0
        )
    } else {
        format!(
            "Monitor session {} is open on {port} (board {board}){decoding}. {read}",
            session.0
        )
    };
    Ok(Reply::ok(
        summary,
        json!({
            "session": session.0,
            "board": board,
            "port": port,
            "reused": opened.joined,
            "joined": opened.joined,
            "reset": reset_done || (!opened.joined && reset),
            "elf": opened.elf,
            "reset_error": reset_skipped.as_ref().map(Error::report),
        }),
    ))
}

fn decoding_note(opened: &Opened, wanted: Option<&Path>, defmt: bool) -> String {
    let against = if opened.defmt {
        "defmt frames and backtraces decode against"
    } else {
        "backtraces resolve against"
    };
    match (opened.elf.as_deref(), wanted) {
        (Some(elf), Some(wanted)) if elf != wanted => format!(
            "; the session already decodes with {}, so {against} that binary, not this project's {}",
            elf.display(),
            wanted.display()
        ),
        (Some(elf), _) => format!("; {against} {}", elf.display()),
        (None, Some(_)) => {
            "; the session could not take this project's binary, so backtraces stay unresolved"
                .to_string()
        }
        (None, None) if defmt => {
            "; the project has not been built, so defmt frames stay raw until it is".to_string()
        }
        (None, None) => String::new(),
    }
}

pub fn monitor_read(
    call: &Call,
    args: &params::MonitorRead,
    cancel: &AtomicBool,
) -> Result<Reply, Error> {
    let (session, mut meta) = session_meta(call, args.session)?;
    let script = script(args.until.as_ref(), &args.expect, &args.reject)?;
    let since = args.since.unwrap_or(params::Since::New);
    let cursor = args.cursor.map_or(
        match since {
            params::Since::New => meta.cursor,
            params::Since::Boot | params::Since::Start => Cursor::START,
        },
        Cursor,
    );
    let filter = Filter {
        min_level: args.level,
        module: args.module.clone(),
        pattern: compile_pattern(args.pattern.as_deref())?,
        since_boot: since == params::Since::Boot,
    };
    let wait = Duration::from_secs(args.wait_s.unwrap_or(if waits(&script) { 25 } else { 2 }));
    let limits = Limits {
        max_events: args.max_events.unwrap_or(200).clamp(1, MAX_EVENTS),
        max_bytes: args
            .max_bytes
            .unwrap_or(Limits::default().max_bytes)
            .max(256),
    };
    let watched = watch(
        &call.hub(meta.board.as_str()),
        &Watch {
            session,
            cursor,
            filter: &filter,
            script: &script,
            wait,
            max: limits.max_events,
            cancel,
        },
    )?;
    let request = LogReply {
        session,
        port: meta.port.clone(),
        script: &script,
        wait,
        since_boot: filter.since_boot,
    };
    let reply = log_reply(&mut meta, &request, &watched, limits);
    store_cursor(call, session, &meta);
    Ok(reply)
}

pub fn board_log(shared: &Arc<Shared>, board: &str) -> Result<String, Error> {
    let (session, meta) = shared
        .session_for(board)
        .ok_or_else(|| Error::NotAttached(board.to_string()))?;
    let batch = shared.hub_for(meta.board.as_str()).read(
        session,
        Cursor::START,
        MAX_EVENTS,
        Duration::ZERO,
        &Filter {
            since_boot: true,
            ..Filter::default()
        },
    )?;
    let rendered = shape::shape(&batch.events, meta.root.as_deref(), Limits::default());
    Ok(rendered.text)
}

pub fn monitor_write(call: &Call, args: &params::MonitorWrite) -> Result<Reply, Error> {
    let (session, meta) = session_meta(call, args.session)?;
    let mut bytes = args.data.clone().into_bytes();
    if args.newline.unwrap_or(true) {
        bytes.push(b'\n');
    }
    call.hub(meta.board.as_str()).write(&meta.board, &bytes)?;
    Ok(Reply::ok(
        format!(
            "Sent {} to {} (session {}). Read the answer with monitor_read.",
            plural(bytes.len(), "byte", "bytes"),
            meta.port,
            session.0
        ),
        json!({ "session": session.0, "bytes": bytes.len() }),
    ))
}

pub fn monitor_stop(call: &Call, args: &params::MonitorStop) -> Result<Reply, Error> {
    let (session, meta) = session_meta(call, args.session)?;
    call.hub(meta.board.as_str()).detach(session);
    call.shared.sessions().remove(&session);
    Ok(Reply::ok(
        format!("Closed monitor session {} on {}.", session.0, meta.port),
        json!({ "session": session.0, "port": meta.port }),
    ))
}
