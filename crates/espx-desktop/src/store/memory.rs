use super::{BoardTask, Report, Store};
use crate::live::ProjectId;
use crate::session::{Mode, Phase, HOLDER};
use crate::watcher::Watcher;
use crate::wording;
use espx_core::board::BoardId;
use espx_core::cargo::Project;
use espx_core::chips::Chip;
use espx_core::deps;
use espx_core::espflash;
use espx_core::event::now_ms;
use espx_core::footprint::{self, Footprint};
use espx_core::image::{self, FlashRead};
use espx_core::size::{self, AppPartition, FlashConfig};
use espx_core::tools::{self, Tool};
use espx_core::Error;
use espx_desktop::ui::bytes_text;
use gpui::{AppContext, Context, Entity};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardRead {
    pub read: FlashRead,
    pub at: u64,
    pub generation: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Built {
    pub footprint: Footprint,
    pub config: FlashConfig,
    pub modified: u64,
    pub hal: Option<String>,
}

impl Built {
    pub fn partition(&self, board_flash: Option<u64>) -> Option<AppPartition> {
        self.config.partition(board_flash)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Firmware {
    NotBuilt,
    Reading(Option<Arc<Built>>),
    Ready(Arc<Built>),
    Failed(String),
}

impl Firmware {
    pub fn built(&self) -> Option<&Arc<Built>> {
        match self {
            Firmware::Reading(built) => built.as_ref(),
            Firmware::Ready(built) => Some(built),
            Firmware::NotBuilt | Firmware::Failed(_) => None,
        }
    }
}

pub(super) struct Inspected {
    stamp: Option<u64>,
    firmware: Firmware,
}

fn stamp_of(project: &Project) -> Option<u64> {
    let modified = std::fs::metadata(project.release_binary()?)
        .ok()?
        .modified()
        .ok()?;
    u64::try_from(modified.duration_since(UNIX_EPOCH).ok()?.as_millis()).ok()
}

fn read(project: &Project, modified: u64) -> Result<Built, Error> {
    let footprint = footprint::of_project(project, None)?;
    let hal = deps::hal(project).ok().map(|dependency| dependency.version);
    Ok(Built {
        footprint,
        config: size::flash_config(&project.dir),
        modified,
        hal,
    })
}

impl Store {
    pub fn watcher(
        &mut self,
        board: &str,
        chip: &'static Chip,
        cx: &mut Context<Store>,
    ) -> Entity<Watcher> {
        let hub = Arc::clone(&self.hub);
        let watcher = self
            .watchers
            .entry(board.to_ascii_lowercase())
            .or_insert_with(|| {
                let id = BoardId(board.to_string());
                cx.new(|_| Watcher::new(id, chip, hub))
            })
            .clone();
        watcher.update(cx, |watcher, cx| watcher.set_chip(chip, cx));
        watcher
    }

    pub fn firmware(&self, id: ProjectId) -> Option<&Firmware> {
        self.inspected.get(&id).map(|inspected| &inspected.firmware)
    }

    pub fn inspect(&mut self, id: ProjectId, cx: &mut Context<Store>) {
        self.watching = Some(id);
        self.inspected.retain(|known, _| *known == id);
        self.firmware_work.retain(|known, _| *known == id);
        let first = !self.inspected.contains_key(&id);
        if first {
            self.inspected.insert(
                id,
                Inspected {
                    stamp: None,
                    firmware: Firmware::Reading(None),
                },
            );
        }
        self.read_firmware(id, first, cx);
    }

    pub fn stop_inspecting(&mut self) {
        self.watching = None;
    }

    pub(super) fn check_firmware(&mut self, cx: &mut Context<Store>) {
        if let Some(id) = self.watching {
            self.read_firmware(id, false, cx);
        }
    }

    pub(super) fn forget_firmware(&mut self, id: ProjectId) {
        if self.watching == Some(id) {
            self.watching = None;
        }
        self.inspected.remove(&id);
        self.firmware_work.remove(&id);
    }

    fn read_firmware(&mut self, id: ProjectId, first: bool, cx: &mut Context<Store>) {
        let Some(project) = self.project(id).map(|opened| opened.project.clone()) else {
            self.inspected.remove(&id);
            return;
        };
        let stamp = stamp_of(&project);
        let Some(inspected) = self.inspected.get_mut(&id) else {
            return;
        };
        if !first && inspected.stamp == stamp {
            return;
        }
        inspected.stamp = stamp;
        let Some(modified) = stamp else {
            inspected.firmware = Firmware::NotBuilt;
            self.firmware_work.remove(&id);
            cx.notify();
            return;
        };
        inspected.firmware = Firmware::Reading(inspected.firmware.built().cloned());
        cx.notify();
        let reading = cx
            .background_executor()
            .spawn(async move { read(&project, modified) });
        let work = cx.spawn(async move |this, cx| {
            let result = reading.await;
            this.update(cx, |store, cx| {
                store.firmware_read(id, modified, result, cx);
            })
        });
        self.firmware_work.insert(id, work);
    }

    fn firmware_read(
        &mut self,
        id: ProjectId,
        modified: u64,
        result: Result<Built, Error>,
        cx: &mut Context<Store>,
    ) {
        let Some(inspected) = self.inspected.get_mut(&id) else {
            return;
        };
        if inspected.stamp != Some(modified) {
            return;
        }
        inspected.firmware = match result {
            Ok(built) => Firmware::Ready(Arc::new(built)),
            Err(Error::NotBuilt(_)) => Firmware::NotBuilt,
            Err(error) => Firmware::Failed(wording::error(&error)),
        };
        cx.notify();
    }

    pub fn flashing(&self, board: &str, cx: &gpui::App) -> Option<String> {
        self.sessions.iter().find_map(|(id, running)| {
            let session = running.session.read(cx);
            let on_board = session
                .board
                .as_deref()
                .is_some_and(|known| known.eq_ignore_ascii_case(board));
            let flashing = match session.phase {
                Phase::Flashing => true,
                Phase::Building { .. } => matches!(session.mode, Mode::Run | Mode::Flash),
                Phase::Idle
                | Phase::Running { .. }
                | Phase::Cleaning
                | Phase::Done { .. }
                | Phase::Stopped
                | Phase::BoardBack
                | Phase::Failed { .. } => false,
            };
            if !(on_board && flashing) {
                return None;
            }
            self.project(*id).map(|opened| opened.project.name.clone())
        })
    }

    pub fn flash_size_of(&self, board: &str, cx: &gpui::App) -> Option<u64> {
        let key = board.to_ascii_lowercase();
        let read = self
            .board_flash
            .get(&key)
            .and_then(|read| read.as_ref().ok())
            .and_then(|read| read.read.flash_size);
        if BoardId(board.to_string()).is_path() {
            return read;
        }
        read.or_else(|| {
            self.board_info
                .get(&key)
                .and_then(|info| info.as_ref().ok())
                .and_then(espflash::BoardInfo::flash_bytes)
        })
        .or_else(|| {
            self.sessions.values().find_map(|running| {
                let session = running.session.read(cx);
                session
                    .board
                    .as_deref()
                    .is_some_and(|known| known.eq_ignore_ascii_case(board))
                    .then_some(session.board_flash)
                    .flatten()
            })
        })
    }

    pub fn flash_sizes(&self, cx: &gpui::App) -> HashMap<String, u64> {
        let sessions = self
            .sessions
            .values()
            .filter_map(|running| running.session.read(cx).board.clone());
        self.board_flash
            .keys()
            .chain(self.board_info.keys())
            .cloned()
            .chain(sessions)
            .filter_map(|board| {
                let size = self.flash_size_of(&board, cx)?;
                Some((board.to_ascii_lowercase(), size))
            })
            .collect()
    }

    pub fn flash_of(&self, board: &str) -> Option<&Result<BoardRead, String>> {
        self.board_flash.get(&board.to_ascii_lowercase())
    }

    pub fn read_board_flash(&mut self, id: String, cx: &mut Context<Store>) {
        let hub = Arc::clone(&self.hub);
        let board = BoardId(id.clone());
        let key = id.to_ascii_lowercase();
        self.board_task(
            id,
            BoardTask::Flash,
            cx,
            move || {
                tools::ensure(&[Tool::Espflash])?;
                hub.borrow(&board, Some(HOLDER), |port| image::read_board(&port.path))
            },
            move |store, label, result| match result {
                Ok(read) => {
                    let generation = store
                        .board_flash
                        .get(&key)
                        .and_then(|known| known.as_ref().ok())
                        .map_or(0, |known| known.generation + 1);
                    store.board_flash.insert(
                        key,
                        Ok(BoardRead {
                            read,
                            at: now_ms(),
                            generation,
                        }),
                    );
                    Report::done(format!("Read the flash of {label}"))
                }
                Err(error) => {
                    let message = wording::error(&error);
                    if !matches!(store.board_flash.get(&key), Some(Ok(_))) {
                        store.board_flash.insert(key, Err(message.clone()));
                    }
                    Report::failed(format!("Could not read the flash of {label}"), message)
                }
            },
        );
    }

    pub fn dump_board_flash(
        &mut self,
        id: String,
        address: u64,
        length: u64,
        cx: &mut Context<Store>,
    ) {
        let hub = Arc::clone(&self.hub);
        let board = BoardId(id.clone());
        let key = id.to_ascii_lowercase();
        self.board_task(
            id,
            BoardTask::Flash,
            cx,
            move || {
                tools::ensure(&[Tool::Espflash])?;
                hub.borrow(&board, Some(HOLDER), |port| {
                    espflash::read_flash_bytes(&port.path, address, length)
                })
            },
            move |store, label, result| match result {
                Ok((bytes, flash_size)) => {
                    let entry = store.board_flash.entry(key).or_insert_with(|| {
                        Ok(BoardRead {
                            read: FlashRead::default(),
                            at: now_ms(),
                            generation: 0,
                        })
                    });
                    if entry.is_err() {
                        *entry = Ok(BoardRead {
                            read: FlashRead::default(),
                            at: now_ms(),
                            generation: 0,
                        });
                    }
                    if let Ok(known) = entry {
                        known.read.add(address, bytes);
                        known.read.flash_size = known.read.flash_size.or(flash_size);
                        known.generation += 1;
                    }
                    Report::done(format!(
                        "Read {} at {address:#x} from {label}",
                        bytes_text(length)
                    ))
                }
                Err(error) => Report::failed(
                    format!("Could not read the flash of {label}"),
                    wording::error(&error),
                ),
            },
        );
    }

    pub fn pick_flash_file(
        &mut self,
        id: String,
        address: u64,
        length: u64,
        cx: &mut Context<Store>,
    ) {
        let home = espx_core::paths::user_home().unwrap_or_default();
        let folder = home.join("Downloads");
        let folder = if folder.is_dir() { folder } else { home };
        let picked = cx.prompt_for_new_path(&folder, Some(&format!("flash-{address:#x}.bin")));
        self.picking = Some(cx.spawn(async move |this, cx| {
            let Some(path) = picked.await?? else {
                return Ok(());
            };
            this.update(cx, |store, cx| {
                store.save_board_flash(id, address, length, path, cx);
            })
        }));
    }

    pub fn save_board_flash(
        &mut self,
        id: String,
        address: u64,
        length: u64,
        path: PathBuf,
        cx: &mut Context<Store>,
    ) {
        let hub = Arc::clone(&self.hub);
        let board = BoardId(id.clone());
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        self.board_task(
            id,
            BoardTask::Flash,
            cx,
            move || {
                tools::ensure(&[Tool::Espflash])?;
                hub.borrow(&board, Some(HOLDER), |port| {
                    espflash::read_flash(&port.path, address, length, &path)
                })
            },
            move |_, label, result| match result {
                Ok(_) => Report::done(format!(
                    "Saved {} of {label}'s flash to {name}",
                    bytes_text(length)
                )),
                Err(error) => Report::failed(
                    format!("Could not save the flash of {label}"),
                    wording::error(&error),
                ),
            },
        );
    }
}
