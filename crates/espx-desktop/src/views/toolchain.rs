use super::on_store;
use crate::live::{self, Setup};
use crate::store::{SetupFor, Store};
use espx_core::doctor::{Check, Status};
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Banner, Button, ButtonSize, ButtonStyle, Headline, Icon, IconName, IconSize, Label, LabelSize,
    List, ListItem, Page, Section,
};
use gpui::Entity;

type Indexed<'a> = Vec<(usize, &'a Check)>;

#[derive(IntoElement)]
pub struct ToolchainPage {
    store: Entity<Store>,
}

impl ToolchainPage {
    pub fn new(store: Entity<Store>) -> ToolchainPage {
        ToolchainPage { store }
    }
}

fn value(text: impl Into<SharedString>, color: Color) -> Label {
    Label::new(text).mono().size(LabelSize::Small).color(color)
}

fn check_item(index: usize, check: &Check) -> ListItem {
    let item = ListItem::new(("check", index), check.name.clone());
    match &check.status {
        Status::Ok(version) => item.end_slot(
            h_flex()
                .gap(px(8.))
                .child(value(
                    version.split(" (").next().unwrap_or(version).to_string(),
                    Color::Muted,
                ))
                .child(
                    Icon::new(IconName::CircleCheck)
                        .size(IconSize::Small)
                        .color(Color::Success),
                ),
        ),
        Status::Outdated { installed, latest } => item
            .description(format!("{latest} is available."))
            .end_slot(value(installed.clone(), Color::Warning)),
        Status::Missing if check.optional => {
            item.end_slot(value("not installed", Color::Placeholder))
        }
        Status::Missing => item
            .description(remedy(check))
            .end_slot(value("missing", Color::Error)),
    }
}

fn remedy(check: &Check) -> String {
    if check.fix.starts_with("espx") {
        return "Install missing tools adds it.".to_string();
    }
    let mut chars = check.fix.chars();
    let fix: String = chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default();
    format!("{}.", fix.replace("https://", ""))
}

fn progress(label: &'static str, step: &str) -> Div {
    h_flex()
        .gap(Spacing::Medium.px())
        .child(value(format!("{step}…"), Color::Muted))
        .child(
            Button::new("install-busy", label)
                .size(ButtonSize::Compact)
                .busy(true),
        )
}

impl RenderOnce for ToolchainPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = self.store.clone();
        let store = self.store.read(cx);
        let page = Page::new().child(Headline::new("Toolchain")).child(
            div().mt(Spacing::XXSmall.px()).child(
                Label::new("espx installs pinned versions into ~/.espx and leaves the rest of your system alone.")
                    .color(Color::Muted)
.description(),
            ),
        );
        let Some(toolchain) = &store.toolchain else {
            let checking = store.checking_toolchain();
            return page.child(
                h_flex()
                    .mt(Spacing::XLarge.px())
                    .gap(Spacing::Large.px())
                    .child(
                        Label::new(if checking {
                            "Checking what is installed…"
                        } else {
                            "The toolchain has not been checked yet."
                        })
                        .color(Color::Muted),
                    )
                    .when(!checking, |row| {
                        row.child(
                            Button::new("check-now", "Check now")
                                .on_click(on_store(&handle, Store::check_toolchain)),
                        )
                    }),
            );
        };
        let running = match &store.setup {
            Setup::Running(step) => Some(step.as_str()),
            Setup::Idle | Setup::Failed(_) => None,
        };
        let action = match &store.setup {
            Setup::Running(_) if store.setup_for != SetupFor::Tools => div().into_any_element(),
            Setup::Running(step) => progress("Installing", step).into_any_element(),
            Setup::Failed(_) | Setup::Idle if !toolchain.ready() && toolchain.has_rustup() => {
                Button::new("install-missing", "Install missing tools")
                    .style(ButtonStyle::Filled)
                    .on_click(on_store(&handle, Store::install))
                    .into_any_element()
            }
            Setup::Failed(_) | Setup::Idle => Button::new("check-again", "Check again")
                .style(ButtonStyle::Subtle)
                .size(ButtonSize::Compact)
                .on_click(on_store(&handle, Store::check_toolchain))
                .into_any_element(),
        };
        let (optional, required): (Indexed, Indexed) = toolchain
            .checks
            .iter()
            .enumerate()
            .partition(|(_, check)| check.optional);
        let (probe, xtensa): (Indexed, Indexed) = optional
            .into_iter()
            .partition(|(_, check)| live::is_probe(check));
        page.when_some(
            match &store.setup {
                Setup::Failed(error) => Some(error.clone()),
                Setup::Idle | Setup::Running(_) => None,
            },
            |page, error| page.child(Banner::new(Severity::Error, error)),
        )
        .child(Section::new("Installed").end_slot(action))
        .child(
            List::new().children(
                required
                    .into_iter()
                    .map(|(index, check)| check_item(index, check)),
            ),
        )
        .child(
            Section::new("On demand")
                .description(
                    "Only for ESP32, ESP32-S2 and ESP32-S3: espup installs Espressif's Rust fork, a large download.",
                )
                .map(|section| match running {
                    Some(step) if store.setup_for == SetupFor::Xtensa => {
                        section.end_slot(progress("Installing Xtensa toolchain", step))
                    }
                    None if toolchain.xtensa_missing() && toolchain.has_rustup() => section
                        .end_slot(
                            Button::new("install-xtensa", "Install Xtensa toolchain")
                                .size(ButtonSize::Compact)
                                .on_click(on_store(&handle, Store::install_xtensa)),
                        ),
                    Some(_) | None => section,
                }),
        )
        .child(
            List::new().children(
                xtensa
                    .into_iter()
                    .map(|(index, check)| check_item(index, check)),
            ),
        )
        .children(probe_section(&handle, store, toolchain, running, probe))
    }
}

fn probe_section(
    handle: &Entity<Store>,
    store: &Store,
    toolchain: &live::Toolchain,
    running: Option<&str>,
    probe: Indexed,
) -> [AnyElement; 2] {
    let section = Section::new("Memory and pins")
        .description(
            "probe-rs reads a running board's memory and pins over the chip's own USB port.",
        )
        .map(|section| match running {
            Some(step) if store.setup_for == SetupFor::Probe => {
                section.end_slot(progress("Installing probe-rs", step))
            }
            None if toolchain.probe_missing() && toolchain.has_rustup() => section.end_slot(
                Button::new("install-probe", "Install probe-rs")
                    .size(ButtonSize::Compact)
                    .on_click(on_store(handle, Store::install_probe)),
            ),
            Some(_) | None => section,
        });
    let rows = List::new().children(
        probe
            .into_iter()
            .map(|(index, check)| check_item(index, check)),
    );
    [section.into_any_element(), rows.into_any_element()]
}
