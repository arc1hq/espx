use super::Store;
use crate::live::ProjectId;
use crate::wording;
use espx_core::cargo::Project;
use espx_core::deps;
use espx_core::footprint::{self, Footprint};
use espx_core::Error;
use gpui::Context;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

#[derive(Debug, PartialEq, Eq)]
pub struct Built {
    pub footprint: Footprint,
    pub modified: u64,
    pub hal: Option<String>,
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
    let footprint = footprint::of_project(project)?;
    let hal = deps::hal(project).ok().map(|dependency| dependency.version);
    Ok(Built {
        footprint,
        modified,
        hal,
    })
}

impl Store {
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
}
