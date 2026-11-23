use crate::creation::{self, Creation, CreationEvent, Phase, ProjectRequest, Step, TEMPLATE};
use crate::live;
use crate::store::Store;
use espx_core::boards::{Board, BOARDS};
use espx_core::chips::{self, Arch, Chip, CHIPS};
use espx_core::paths;
use espx_core::scaffold;
use espx_core::Error;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Button, ButtonSize, ButtonStyle, Callout, FormField, Icon, IconName, IconSize, InputEvent,
    InputField, KeyHint, Label, LabelSize, Modal, ModalSize, Select, SwitchField, TextInput,
};
use gpui::{
    actions, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, KeyBinding,
    PathPromptOptions, Subscription, Task, WeakEntity,
};
use std::path::{is_separator, Path, PathBuf, MAIN_SEPARATOR};

actions!(new_project, [FocusNext, FocusPrevious]);

const CONTEXT: &str = "NewProjectDialog";
const TAB_STOPS: usize = 32;

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, Some(CONTEXT)),
        KeyBinding::new("shift-tab", FocusPrevious, Some(CONTEXT)),
    ]);
}

fn expand(text: &str, home: Option<&Path>) -> Result<PathBuf, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Choose a folder to create the project in.".to_string());
    }
    let path = match (text.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home.to_path_buf(),
        (Some(rest), Some(home)) if rest.starts_with(is_separator) => home.join(&rest[1..]),
        _ => PathBuf::from(text),
    };
    if path.is_absolute() {
        Ok(path)
    } else {
        Err("Use a full path, like ~/code.".to_string())
    }
}

fn chip_label(chip: &Chip) -> String {
    if chip.stable {
        chip.name.to_string()
    } else {
        format!("{} (preview)", chip.name)
    }
}

pub struct NewProjectDialog {
    focus: FocusHandle,
    store: Entity<Store>,
    name: Entity<TextInput>,
    location: Entity<TextInput>,
    chip: &'static Chip,
    board: Option<&'static Board>,
    bind: Option<String>,
    template: Vec<bool>,
    name_error: Option<String>,
    location_error: Option<String>,
    creation: Entity<Creation>,
    choosing: Option<Task<gpui::Result<()>>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DismissEvent> for NewProjectDialog {}

impl Focusable for NewProjectDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

impl NewProjectDialog {
    pub fn new(store: Entity<Store>, cx: &mut Context<NewProjectDialog>) -> NewProjectDialog {
        let (board, location) = {
            let store = store.read(cx);
            (
                store
                    .live
                    .boards
                    .iter()
                    .find_map(crate::live::Board::catalog),
                live::abbreviate(&store.default_location()),
            )
        };
        let chip = board
            .and_then(|board| chips::find(board.chip))
            .or_else(|| chips::find(chips::DEFAULT))
            .unwrap_or(&CHIPS[0]);
        let name = cx.new(|cx| TextInput::new("blinky", cx));
        let location = cx.new(|cx| {
            let mut input = TextInput::new("~/code", cx);
            input.set_text(location, cx);
            input
        });
        let creation = cx.new(|_| Creation::new());
        let subscriptions = vec![
            cx.subscribe(&name, |dialog, _, event: &InputEvent, cx| match event {
                InputEvent::Changed(_) => dialog.edited(cx),
                InputEvent::Submitted(_) => dialog.create(cx),
            }),
            cx.subscribe(&location, |dialog, _, event: &InputEvent, cx| match event {
                InputEvent::Changed(_) => dialog.edited(cx),
                InputEvent::Submitted(_) => dialog.create(cx),
            }),
            cx.subscribe(
                &creation,
                |dialog, _, event: &CreationEvent, cx| match event {
                    CreationEvent::Created(path) => {
                        let path = path.clone();
                        dialog
                            .store
                            .update(cx, |store, cx| store.open_dir(path, cx));
                        cx.emit(DismissEvent);
                    }
                },
            ),
            cx.observe(&creation, |dialog, creation, cx| {
                let busy = creation.read(cx).phase.busy();
                for input in [&dialog.name, &dialog.location] {
                    input.update(cx, |input, cx| input.set_disabled(busy, cx));
                }
                cx.notify();
            }),
        ];
        let mut dialog = NewProjectDialog {
            focus: cx.focus_handle(),
            store,
            name,
            location,
            chip,
            board,
            bind: None,
            template: TEMPLATE.iter().map(|template| template.default).collect(),
            name_error: None,
            location_error: None,
            creation,
            choosing: None,
            _subscriptions: subscriptions,
        };
        dialog.validate(cx);
        dialog
    }

    fn busy(&self, cx: &App) -> bool {
        self.creation.read(cx).phase.busy()
    }

    fn project_name(&self, cx: &App) -> String {
        self.name.read(cx).text().to_string()
    }

    fn location_path(&self, cx: &App) -> Result<PathBuf, String> {
        expand(self.location.read(cx).text(), paths::user_home().as_deref())
    }

    fn edited(&mut self, cx: &mut Context<NewProjectDialog>) {
        self.validate(cx);
        self.creation.update(cx, Creation::clear_failure);
        cx.notify();
    }

    fn validate(&mut self, cx: &App) {
        let name = self.project_name(cx);
        let mut name_error = None;
        let mut location_error = None;
        if !name.is_empty() {
            name_error = scaffold::check_name(&name)
                .err()
                .map(|error| crate::wording::error(&error));
        }
        match self.location_path(cx) {
            Err(message) => location_error = Some(message),
            Ok(dir) if !name.is_empty() && name_error.is_none() => {
                match scaffold::check_location(&dir, &name) {
                    Ok(()) => {}
                    Err(error @ Error::ProjectExists(_)) => {
                        name_error = Some(crate::wording::error(&error));
                    }
                    Err(error) => location_error = Some(crate::wording::error(&error)),
                }
            }
            Ok(_) => {}
        }
        self.name_error = name_error;
        self.location_error = location_error;
    }

    fn can_create(&self, cx: &App) -> bool {
        !self.busy(cx)
            && !self.project_name(cx).is_empty()
            && self.name_error.is_none()
            && self.location_error.is_none()
    }

    fn create(&mut self, cx: &mut Context<NewProjectDialog>) {
        self.validate(cx);
        if self.project_name(cx).is_empty() {
            self.name_error = Some("Give the project a name.".to_string());
        }
        cx.notify();
        if !self.can_create(cx) {
            return;
        }
        let Ok(location) = self.location_path(cx) else {
            return;
        };
        let request = ProjectRequest {
            name: self.project_name(cx),
            location,
            chip: self.chip,
            board: self.board,
            bind: self.bind.clone(),
            options: creation::options(&self.template),
        };
        self.creation
            .update(cx, |creation, cx| creation.start(request, cx));
    }

    fn cancel(&mut self, cx: &mut Context<NewProjectDialog>) {
        if self.busy(cx) {
            self.creation.update(cx, Creation::cancel);
        } else {
            cx.emit(DismissEvent);
        }
    }

    fn choose_location(&mut self, cx: &mut Context<NewProjectDialog>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        self.choosing = Some(cx.spawn(async move |this, cx| {
            let Some(dir) = picked.await??.and_then(|paths| paths.into_iter().next()) else {
                return Ok(());
            };
            this.update(cx, |dialog, cx| {
                dialog
                    .location
                    .update(cx, |input, cx| input.set_text(live::abbreviate(&dir), cx));
            })
        }));
    }

    fn set_chip(&mut self, chip: &'static Chip, cx: &mut Context<NewProjectDialog>) {
        self.chip = chip;
        if self.board.is_some_and(|board| board.chip != chip.id) {
            self.board = None;
        }
        cx.notify();
    }

    fn set_board(&mut self, board: Option<&'static Board>, cx: &mut Context<NewProjectDialog>) {
        self.board = board;
        if let Some(chip) = board.and_then(|board| chips::find(board.chip)) {
            self.chip = chip;
        }
        cx.notify();
    }

    fn cycle_focus(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        for _ in 0..TAB_STOPS {
            if forward {
                window.focus_next(cx);
            } else {
                window.focus_prev(cx);
            }
            if self.focus.contains_focused(window, cx) {
                return;
            }
        }
        self.name.focus_handle(cx).focus(window, cx);
    }

    fn chip_select(&self, view: &WeakEntity<NewProjectDialog>, busy: bool) -> Select {
        CHIPS
            .iter()
            .fold(
                Select::new("new-project-chip", chip_label(self.chip)).full_width(),
                |select, chip| {
                    let view = view.clone();
                    select.option(chip_label(chip), chip.id == self.chip.id, move |_, cx| {
                        view.update(cx, |dialog, cx| dialog.set_chip(chip, cx)).ok();
                    })
                },
            )
            .disabled(busy)
    }

    fn board_select(&self, view: &WeakEntity<NewProjectDialog>, busy: bool) -> Select {
        let none = {
            let view = view.clone();
            Select::new(
                "new-project-board",
                self.board.map_or("None", |board| board.name),
            )
            .full_width()
            .option("None", self.board.is_none(), move |_, cx| {
                view.update(cx, |dialog, cx| dialog.set_board(None, cx))
                    .ok();
            })
        };
        BOARDS
            .iter()
            .fold(none, |select, board| {
                let view = view.clone();
                let selected = self.board.is_some_and(|current| current.id == board.id);
                select.option(board.name, selected, move |_, cx| {
                    view.update(cx, |dialog, cx| dialog.set_board(Some(board), cx))
                        .ok();
                })
            })
            .disabled(busy)
    }

    fn set_bind(&mut self, bind: Option<String>, cx: &mut Context<NewProjectDialog>) {
        self.bind = bind;
        cx.notify();
    }

    fn bind_select(&self, view: &WeakEntity<NewProjectDialog>, busy: bool, cx: &App) -> Select {
        let boards = &self.store.read(cx).live.boards;
        let label = |board: &crate::live::Board| {
            if board.name.is_some() || board.model.is_some() {
                format!("{} · {}", board.label(), board.short_path())
            } else {
                board.label()
            }
        };
        let current = self.bind.as_deref().map_or_else(
            || "Don't bind".to_string(),
            |id| {
                boards
                    .iter()
                    .find(|board| board.id.eq_ignore_ascii_case(id))
                    .map_or_else(|| id.to_string(), label)
            },
        );
        let none = {
            let view = view.clone();
            Select::new("new-project-bind", current)
                .full_width()
                .option("Don't bind", self.bind.is_none(), move |_, cx| {
                    view.update(cx, |dialog, cx| dialog.set_bind(None, cx)).ok();
                })
        };
        boards
            .iter()
            .fold(none, |select, board| {
                let view = view.clone();
                let id = board.id.clone();
                let selected = self
                    .bind
                    .as_deref()
                    .is_some_and(|bound| bound.eq_ignore_ascii_case(&id));
                select.option(label(board), selected, move |_, cx| {
                    let id = id.clone();
                    view.update(cx, |dialog, cx| dialog.set_bind(Some(id), cx))
                        .ok();
                })
            })
            .disabled(busy)
    }

    fn xtensa_note(&self, cx: &App) -> Option<Callout> {
        if self.chip.arch != Arch::Xtensa {
            return None;
        }
        let installed = self
            .store
            .read(cx)
            .toolchain
            .as_ref()
            .is_some_and(crate::live::Toolchain::has_xtensa);
        Some(if installed {
            Callout::new(
                Severity::Info,
                format!(
                    "The {} is an Xtensa chip. It builds with Espressif's Rust fork, which is installed.",
                    self.chip.name
                ),
            )
        } else {
            Callout::new(
                Severity::Warning,
                format!(
                    "The {} is an Xtensa chip and needs Espressif's Rust fork. Install it first with Install Xtensa toolchain on the Toolchain page.",
                    self.chip.name
                ),
            )
        })
    }

    fn template(&self, view: &WeakEntity<NewProjectDialog>, busy: bool) -> Div {
        v_flex()
            .gap(Spacing::Medium.px())
            .children(TEMPLATE.iter().enumerate().map(|(index, template)| {
                let view = view.clone();
                SwitchField::new(
                    ("new-project-template", index),
                    template.title,
                    self.template.get(index).copied().unwrap_or(false),
                )
                .description(template.description)
                .disabled(busy)
                .on_toggle(move |on, _, cx| {
                    view.update(cx, |dialog, cx| {
                        if let Some(chosen) = dialog.template.get_mut(index) {
                            *chosen = on;
                        }
                        cx.notify();
                    })
                    .ok();
                })
            }))
    }

    fn status(&self, cx: &App) -> Option<Callout> {
        let creation = self.creation.read(cx);
        match &creation.phase {
            Phase::Idle => None,
            Phase::Creating { name, step, line } => {
                let title = if creation.cancelling() {
                    "Stopping esp-generate".to_string()
                } else {
                    match step {
                        Step::Checking => "Checking esp-generate and the toolchain".to_string(),
                        Step::Generating => format!("Creating {name} with esp-generate"),
                    }
                };
                Some(
                    Callout::new(Severity::Info, title)
                        .leading(
                            Icon::new(IconName::Loader)
                                .spinning()
                                .size(IconSize::Small)
                                .color(Color::Accent),
                        )
                        .when_some(line.clone(), Callout::detail),
                )
            }
            Phase::Failed { message } => Some(Callout::new(Severity::Error, message.clone())),
        }
    }

    fn destination(&self, cx: &App) -> Option<Label> {
        let name = self.project_name(cx);
        if name.is_empty() || self.name_error.is_some() || self.location_error.is_some() {
            return None;
        }
        let location = self
            .location
            .read(cx)
            .text()
            .trim()
            .trim_end_matches(is_separator);
        Some(
            Label::new(format!("{location}{MAIN_SEPARATOR}{name}"))
                .mono()
                .size(LabelSize::XSmall)
                .color(Color::Placeholder)
                .truncate(),
        )
    }
}

impl Render for NewProjectDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        let busy = self.busy(cx);
        let can_create = self.can_create(cx);
        let dismiss = view.clone();
        let modal = Modal::new("New project")
            .description("esp-generate creates a bare-metal Rust project for the chip, and espx adds a README and an AGENTS.md.")
            .size(ModalSize::Large)
            .on_dismiss(move |_, cx| {
                dismiss
                    .update(cx, |dialog, cx| {
                        if !dialog.busy(cx) {
                            cx.emit(DismissEvent);
                        }
                    })
                    .ok();
            })
            .child(
                FormField::new("Name")
                    .description("Letters, digits, - and _, starting with a letter.")
                    .error(self.name_error.clone())
                    .child(InputField::new(&self.name).invalid(self.name_error.is_some())),
            )
            .child(
                FormField::new("Location").error(self.location_error.clone()).child(
                    h_flex()
                        .gap(Spacing::Medium.px())
                        .child(
                            div().w_full().min_w_0().child(
                                InputField::new(&self.location)
                                    .icon(IconName::Folder)
                                    .invalid(self.location_error.is_some()),
                            ),
                        )
                        .child(
                            Button::new("new-project-choose", "Choose…")
                                .size(ButtonSize::Large)
                                .disabled(busy)
                                .on_click(cx.listener(|dialog, _: &ClickEvent, _, cx| {
                                    dialog.choose_location(cx);
                                })),
                        ),
                ),
            )
            .child(
                h_flex()
                    .items_start()
                    .gap(Spacing::Large.px())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(FormField::new("Chip").child(self.chip_select(&view, busy))),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            FormField::new("Board")
                                .optional()
                                .child(self.board_select(&view, busy)),
                        ),
                    ),
            )
            .child(
                FormField::new("Bind to")
                    .optional()
                    .description("Writes the board to espx.toml: Run and Flash pick this board, and the project's agents may flash it.")
                    .child(self.bind_select(&view, busy, cx)),
            )
            .children(self.xtensa_note(cx))
            .child(FormField::new("Template").child(self.template(&view, busy)))
            .children(self.status(cx))
            .when_some(self.destination(cx), Modal::footer_start)
            .action(
                Button::new("new-project-cancel", if busy { "Stop" } else { "Cancel" })
                    .on_click(cx.listener(|dialog, _: &ClickEvent, _, cx| dialog.cancel(cx))),
            )
            .action(
                Button::new("new-project-create", "Create project")
                    .style(ButtonStyle::Filled)
                    .key_hint(KeyHint::new("enter"))
                    .disabled(!can_create)
                    .on_click(cx.listener(|dialog, _: &ClickEvent, _, cx| dialog.create(cx))),
            );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|dialog, _: &FocusNext, window, cx| {
                dialog.cycle_focus(true, window, cx);
            }))
            .on_action(cx.listener(|dialog, _: &FocusPrevious, window, cx| {
                dialog.cycle_focus(false, window, cx);
            }))
            .child(modal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn locations_expand_the_home_folder_and_must_be_full_paths() {
        let (root, work) = if cfg!(windows) {
            ("C:/Users/me", "D:/work")
        } else {
            ("/Users/me", "/tmp/work")
        };
        let home = Path::new(root);
        assert_eq!(expand("~/code", Some(home)), Ok(home.join("code")));
        assert_eq!(expand(" ~ ", Some(home)), Ok(home.to_path_buf()));
        assert_eq!(expand(work, Some(home)), Ok(PathBuf::from(work)));
        assert!(expand("code", Some(home)).is_err());
        assert!(expand("~other/code", Some(home)).is_err());
        assert!(expand("~/code", None).is_err());
        assert!(expand("  ", Some(home)).is_err());
    }

    #[test]
    fn preview_chips_say_so() {
        let preview = CHIPS.iter().find(|chip| !chip.stable);
        assert!(preview.is_some_and(|chip| chip_label(chip).ends_with("(preview)")));
        assert_eq!(chip_label(chips::find("esp32c6").unwrap()), "ESP32-C6");
    }
}
