use crate::live::Now;
use crate::state::{self, DesktopState};
use crate::wording;
use espx_core::event::now_ms;
use espx_core::update::{self, Product, UpdateCheck};
use espx_core::{bundle, Error};
use espx_desktop::settings::{ActiveSettings, SettingsStore};
use gpui::{App, AppContext, Context, Entity, EventEmitter, Global, Subscription, Task};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const INTERVAL_MS: u64 = update::CHECK_INTERVAL_SECS * 1000;
pub const FIRST_CHECK: Duration = Duration::from_secs(10);
pub const RECHECK: Duration = Duration::from_hours(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    NotBundled,
    Idle,
    Checking,
    Downloading { version: String },
    Installing { version: String },
    Ready { version: String },
    UpToDate,
    Failed(String),
}

impl Status {
    pub fn busy(&self) -> bool {
        match self {
            Status::Checking | Status::Downloading { .. } | Status::Installing { .. } => true,
            Status::NotBundled
            | Status::Idle
            | Status::Ready { .. }
            | Status::UpToDate
            | Status::Failed(_) => false,
        }
    }

    pub fn can_check(&self) -> bool {
        match self {
            Status::Idle | Status::UpToDate | Status::Failed(_) => true,
            Status::NotBundled
            | Status::Checking
            | Status::Downloading { .. }
            | Status::Installing { .. }
            | Status::Ready { .. } => false,
        }
    }

    pub fn ready(&self) -> Option<&str> {
        match self {
            Status::Ready { version } => Some(version),
            Status::NotBundled
            | Status::Idle
            | Status::Checking
            | Status::Downloading { .. }
            | Status::Installing { .. }
            | Status::UpToDate
            | Status::Failed(_) => None,
        }
    }

    pub fn checked(result: &Result<UpdateCheck, String>) -> Status {
        match result {
            Ok(check) if check.available => Status::Downloading {
                version: check.latest.clone(),
            },
            Ok(_) => Status::UpToDate,
            Err(message) => Status::Failed(message.clone()),
        }
    }

    pub fn summary(&self, checked: Option<u64>, now: &Now) -> String {
        match self {
            Status::NotBundled => "Runs from a build folder, so it does not update".to_string(),
            Status::Idle => match checked {
                Some(at) => format!("Checked {}", now.day_and_time(at)),
                None => "Not checked yet".to_string(),
            },
            Status::Checking => "Checking for updates…".to_string(),
            Status::Downloading { version } => format!("Downloading espx {version}…"),
            Status::Installing { version } => format!("Installing espx {version}…"),
            Status::Ready { version } => format!("espx {version} is ready"),
            Status::UpToDate => "espx is up to date".to_string(),
            Status::Failed(_) => "The last update failed".to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    Automatic,
    Manual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Check,
    Update,
}

pub fn tells(trigger: Trigger, stage: Stage) -> bool {
    match (trigger, stage) {
        (Trigger::Manual, Stage::Check | Stage::Update) | (Trigger::Automatic, Stage::Update) => {
            true
        }
        (Trigger::Automatic, Stage::Check) => false,
    }
}

pub fn due(checked: Option<u64>, now: u64) -> bool {
    checked.is_none_or(|at| now < at || now - at >= INTERVAL_MS)
}

pub fn next_check(checked: Option<u64>, now: u64) -> Duration {
    match checked {
        _ if due(checked, now) => FIRST_CHECK,
        Some(at) => Duration::from_millis(at + INTERVAL_MS - now).min(RECHECK),
        None => FIRST_CHECK,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliLink {
    Unavailable,
    Missing,
    Other,
    Linking,
    Linked,
}

impl CliLink {
    pub fn read(app: Option<&Path>) -> CliLink {
        let Some(app) = app else {
            return CliLink::Unavailable;
        };
        if cfg!(windows) || !bundle::bundled_cli(app).is_file() {
            return CliLink::Unavailable;
        }
        if bundle::linked_cli(app) {
            return CliLink::Linked;
        }
        if bundle::cli_link().symlink_metadata().is_ok() {
            CliLink::Other
        } else {
            CliLink::Missing
        }
    }

    pub fn offered(self) -> bool {
        match self {
            CliLink::Missing | CliLink::Other => true,
            CliLink::Unavailable | CliLink::Linking | CliLink::Linked => false,
        }
    }
}

pub enum UpdaterEvent {
    Checking,
    UpToDate { version: String },
    Ready { version: String },
    Failed { message: String, retry: bool },
    CliLinked(Result<PathBuf, String>),
}

fn not_bundled() -> String {
    let exe = std::env::current_exe()
        .map(|exe| exe.display().to_string())
        .unwrap_or_default();
    wording::error(&Error::NotBundled(exe))
}

struct GlobalUpdater(Entity<Updater>);

impl Global for GlobalUpdater {}

pub fn init(cx: &mut App) {
    let updater = cx.new(Updater::new);
    cx.set_global(GlobalUpdater(updater));
}

pub struct Updater {
    pub status: Status,
    pub cli: CliLink,
    pub checked: Option<u64>,
    app: Option<PathBuf>,
    automatic: bool,
    work: Option<Task<gpui::Result<()>>>,
    schedule: Option<Task<gpui::Result<()>>>,
    linking: Option<Task<gpui::Result<()>>>,
    _settings: Subscription,
}

impl EventEmitter<UpdaterEvent> for Updater {}

impl Updater {
    pub fn global(cx: &App) -> Option<Entity<Updater>> {
        cx.try_global::<GlobalUpdater>()
            .map(|global| global.0.clone())
    }

    fn new(cx: &mut Context<Updater>) -> Updater {
        let app = bundle::running_app();
        let settings = cx.observe_global::<SettingsStore>(|updater, cx| {
            let wanted = cx.settings().updates.check_automatically;
            if wanted != updater.automatic {
                updater.automatic = wanted;
                updater.schedule(cx);
            }
        });
        let mut updater = Updater {
            status: if app.is_some() {
                Status::Idle
            } else {
                Status::NotBundled
            },
            cli: CliLink::read(app.as_deref()),
            checked: DesktopState::load(&state::file()).update_checked,
            app,
            automatic: cx.settings().updates.check_automatically,
            work: None,
            schedule: None,
            linking: None,
            _settings: settings,
        };
        updater.schedule(cx);
        updater
    }

    fn schedule(&mut self, cx: &mut Context<Updater>) {
        self.schedule = None;
        if self.app.is_none() || !self.automatic {
            return;
        }
        self.schedule = Some(cx.spawn(async move |this, cx| loop {
            let wait = this.read_with(cx, |updater, _| {
                if updater.status.can_check() {
                    next_check(updater.checked, now_ms())
                } else {
                    RECHECK
                }
            })?;
            cx.background_executor().timer(wait).await;
            this.update(cx, |updater, cx| {
                updater.refresh_cli(cx);
                if updater.status.can_check() && due(updater.checked, now_ms()) {
                    updater.check(Trigger::Automatic, cx);
                }
            })?;
        }));
    }

    fn refresh_cli(&mut self, cx: &mut Context<Updater>) {
        if self.cli == CliLink::Linking {
            return;
        }
        let cli = CliLink::read(self.app.as_deref());
        if cli != self.cli {
            self.cli = cli;
            cx.notify();
        }
    }

    pub fn check(&mut self, trigger: Trigger, cx: &mut Context<Updater>) {
        let Some(app) = self.app.clone() else {
            if trigger == Trigger::Manual {
                cx.emit(UpdaterEvent::Failed {
                    message: not_bundled(),
                    retry: false,
                });
            }
            return;
        };
        if let Some(version) = self.status.ready() {
            if trigger == Trigger::Manual {
                cx.emit(UpdaterEvent::Ready {
                    version: version.to_string(),
                });
            }
            return;
        }
        if !self.status.can_check() {
            return;
        }
        self.status = Status::Checking;
        if trigger == Trigger::Manual {
            cx.emit(UpdaterEvent::Checking);
        }
        cx.notify();
        self.work = Some(cx.spawn(async move |this, cx| {
            let checked = cx
                .background_executor()
                .spawn(async move { update::check(Product::Desktop) })
                .await
                .map_err(|error| wording::error(&error));
            let found = this.update(cx, |updater, cx| updater.checked(&checked, trigger, cx))?;
            let Some(check) = found else {
                return Ok(());
            };
            let version = check.latest.clone();
            let workdir = update::workdir(Product::Desktop);
            let downloaded = cx
                .background_executor()
                .spawn({
                    let workdir = workdir.clone();
                    async move {
                        let downloaded = update::download(&check, &workdir);
                        if downloaded.is_err() {
                            fs::remove_dir_all(&workdir).ok();
                        }
                        downloaded
                    }
                })
                .await;
            let zip = match downloaded {
                Ok(zip) => zip,
                Err(error) => {
                    return this.update(cx, |updater, cx| updater.failed(&error, trigger, cx));
                }
            };
            this.update(cx, |updater, cx| {
                updater.status = Status::Installing {
                    version: version.clone(),
                };
                cx.notify();
            })?;
            let installed = cx
                .background_executor()
                .spawn(async move {
                    let installed = bundle::install(&zip, &app);
                    fs::remove_dir_all(&workdir).ok();
                    installed
                })
                .await;
            this.update(cx, |updater, cx| match installed {
                Ok(()) => {
                    updater.status = Status::Ready {
                        version: version.clone(),
                    };
                    cx.emit(UpdaterEvent::Ready { version });
                    cx.notify();
                }
                Err(error) => updater.failed(&error, trigger, cx),
            })
        }));
    }

    fn checked(
        &mut self,
        result: &Result<UpdateCheck, String>,
        trigger: Trigger,
        cx: &mut Context<Updater>,
    ) -> Option<UpdateCheck> {
        let at = now_ms();
        self.checked = Some(at);
        DesktopState::change(&state::file(), |state| state.update_checked = Some(at)).ok();
        self.status = Status::checked(result);
        cx.notify();
        match result {
            Ok(check) if check.available => Some(check.clone()),
            Ok(check) => {
                if trigger == Trigger::Manual {
                    cx.emit(UpdaterEvent::UpToDate {
                        version: check.current.clone(),
                    });
                }
                None
            }
            Err(message) => {
                if tells(trigger, Stage::Check) {
                    cx.emit(UpdaterEvent::Failed {
                        message: message.clone(),
                        retry: true,
                    });
                }
                None
            }
        }
    }

    fn failed(&mut self, error: &Error, trigger: Trigger, cx: &mut Context<Updater>) {
        let message = wording::error(error);
        self.status = Status::Failed(message.clone());
        if tells(trigger, Stage::Update) {
            cx.emit(UpdaterEvent::Failed {
                message,
                retry: true,
            });
        }
        cx.notify();
    }

    pub fn restart(&mut self, cx: &mut Context<Updater>) {
        if self.status.ready().is_none() {
            return;
        }
        if let Some(app) = &self.app {
            bundle::relaunch(app);
            cx.quit();
        }
    }

    pub fn link_cli(&mut self, cx: &mut Context<Updater>) {
        let Some(app) = self.app.clone() else {
            cx.emit(UpdaterEvent::CliLinked(Err(not_bundled())));
            return;
        };
        if self.cli == CliLink::Linking {
            return;
        }
        self.cli = CliLink::Linking;
        cx.notify();
        self.linking = Some(cx.spawn(async move |this, cx| {
            let linked = cx
                .background_executor()
                .spawn(async move { bundle::link_cli(&app) })
                .await
                .map_err(|error| wording::error(&error));
            this.update(cx, |updater, cx| {
                updater.cli = CliLink::read(updater.app.as_deref());
                cx.emit(UpdaterEvent::CliLinked(linked));
                cx.notify();
            })
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: u64 = 60 * 60 * 1000;

    fn check(current: &str, latest: &str, available: bool) -> UpdateCheck {
        UpdateCheck {
            product: Product::Desktop,
            current: current.to_string(),
            latest: latest.to_string(),
            available,
            notes_url: None,
            artifact: None,
        }
    }

    #[test]
    fn a_check_is_due_once_a_day_and_at_the_first_launch() {
        let now = 1_000 * HOUR;
        assert!(due(None, now));
        assert!(!due(Some(now - HOUR), now));
        assert!(!due(Some(now - 23 * HOUR), now));
        assert!(due(Some(now - 24 * HOUR), now));
        assert!(due(Some(now - 300 * HOUR), now));
        assert!(due(Some(now + HOUR), now));
    }

    #[test]
    fn the_next_check_waits_out_the_day_an_hour_at_a_time() {
        let now = 1_000 * HOUR;
        assert_eq!(next_check(None, now), FIRST_CHECK);
        assert_eq!(next_check(Some(now - 25 * HOUR), now), FIRST_CHECK);
        assert_eq!(next_check(Some(now - HOUR), now), RECHECK);
        assert_eq!(
            next_check(Some(now - 24 * HOUR + 60_000), now),
            Duration::from_secs(60)
        );
    }

    #[test]
    fn a_check_moves_to_downloading_only_for_a_newer_release() {
        assert_eq!(
            Status::checked(&Ok(check("0.1.0", "0.2.0", true))),
            Status::Downloading {
                version: "0.2.0".to_string()
            }
        );
        assert_eq!(
            Status::checked(&Ok(check("0.2.0", "0.1.0", false))),
            Status::UpToDate
        );
        assert_eq!(
            Status::checked(&Err("offline".to_string())),
            Status::Failed("offline".to_string())
        );
    }

    #[test]
    fn a_ready_update_or_one_in_flight_is_not_checked_again() {
        let ready = Status::Ready {
            version: "0.2.0".to_string(),
        };
        assert!(!ready.can_check() && !ready.busy());
        assert_eq!(ready.ready(), Some("0.2.0"));
        for busy in [
            Status::Checking,
            Status::Downloading {
                version: "0.2.0".to_string(),
            },
            Status::Installing {
                version: "0.2.0".to_string(),
            },
        ] {
            assert!(busy.busy() && !busy.can_check(), "{busy:?}");
        }
        for idle in [
            Status::Idle,
            Status::UpToDate,
            Status::Failed(String::new()),
        ] {
            assert!(idle.can_check() && !idle.busy(), "{idle:?}");
        }
        assert!(!Status::NotBundled.can_check());
    }

    #[test]
    fn an_automatic_check_speaks_only_when_an_update_was_found() {
        assert!(tells(Trigger::Manual, Stage::Check));
        assert!(tells(Trigger::Manual, Stage::Update));
        assert!(tells(Trigger::Automatic, Stage::Update));
        assert!(!tells(Trigger::Automatic, Stage::Check));
    }

    #[test]
    fn the_summary_says_where_the_updater_is() {
        let now = Now::at(1_000 * HOUR, jiff::tz::TimeZone::UTC);
        assert_eq!(Status::Idle.summary(None, &now), "Not checked yet");
        assert_eq!(
            Status::Idle.summary(Some(1_000 * HOUR - HOUR), &now),
            "Checked today at 15:00"
        );
        assert_eq!(
            Status::Ready {
                version: "0.2.0".to_string()
            }
            .summary(None, &now),
            "espx 0.2.0 is ready"
        );
    }

    #[test]
    fn the_command_line_tool_needs_an_app_to_link() {
        assert_eq!(CliLink::read(None), CliLink::Unavailable);
        assert_eq!(
            CliLink::read(Some(Path::new("/nowhere/espx.app"))),
            CliLink::Unavailable
        );
        assert!(CliLink::Missing.offered() && CliLink::Other.offered());
        assert!(!CliLink::Linked.offered() && !CliLink::Linking.offered());
        assert!(!CliLink::Unavailable.offered());
    }
}
