use super::{dispatch, navigate, ConfirmErase, Page, ResetBoard};
use crate::live::{Board, Opened};
use crate::store::BoardTask;
use crate::store::Store;
use crate::ui::prelude::*;
use crate::ui::{
    Button, CopyField, Details, EmptyState, Headline, IconName, Label, LabelSize, List, ListItem,
    Page as PageLayout, Section,
};
use espx_core::config::Action;
use gpui::Entity;

#[derive(IntoElement)]
pub struct BoardPage {
    store: Entity<Store>,
    id: Option<String>,
}

impl BoardPage {
    pub fn new(store: Entity<Store>, id: Option<String>) -> BoardPage {
        BoardPage { store, id }
    }
}

fn details(board: &Board) -> Details {
    let usb = board.port.usb.as_ref();
    let field = |value: Option<&String>| value.cloned().unwrap_or_else(|| "—".to_string());
    Details::new()
        .row("Board id", board.id.clone())
        .row("Port", board.port.path.clone())
        .row(
            "USB",
            usb.map_or_else(
                || "—".to_string(),
                |usb| format!("{:04X}:{:04X} · {}", usb.vid, usb.pid, board.interface()),
            ),
        )
        .row(
            "Manufacturer",
            field(usb.and_then(|usb| usb.manufacturer.as_ref())),
        )
        .row("Product", field(usb.and_then(|usb| usb.product.as_ref())))
        .row(
            "Model",
            board
                .model
                .map_or_else(|| "not identified from USB".to_string(), str::to_string),
        )
        .row(
            "Name",
            board.name.clone().unwrap_or_else(|| "—".to_string()),
        )
}

fn actions(board: &Board, task: Option<BoardTask>) -> Div {
    h_flex()
        .gap(px(8.))
        .child(
            Button::new(
                "board-reset",
                if task == Some(BoardTask::Reset) {
                    "Resetting…"
                } else {
                    "Reset"
                },
            )
            .icon(IconName::Refresh)
            .disabled(task.is_some())
            .on_click(dispatch(ResetBoard {
                board: board.id.clone(),
            })),
        )
        .child(
            Button::new(
                "board-erase",
                if task == Some(BoardTask::Erase) {
                    "Erasing…"
                } else {
                    "Erase flash…"
                },
            )
            .icon(IconName::Trash)
            .color(Color::Error)
            .disabled(task.is_some())
            .on_click(dispatch(ConfirmErase {
                board: board.id.clone(),
            })),
        )
}

fn binds(opened: &Opened, board: &Board) -> bool {
    opened.bound().is_some_and(|bound| {
        bound.eq_ignore_ascii_case(&board.id)
            || board.name.as_deref() == Some(bound)
            || bound == board.port.path
    })
}

fn allowed(opened: &Opened, action: Action, board: &Board) -> &'static str {
    match &opened.policy {
        Ok(policy) if policy.allows(action, &board.id) => "allowed",
        Ok(_) => "not allowed",
        Err(_) => "unreadable espx.toml",
    }
}

impl RenderOnce for BoardPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let store = self.store.read(cx);
        let shown = self
            .id
            .as_deref()
            .and_then(|id| store.live.board(id))
            .or_else(|| store.live.boards.first());
        let Some(board) = shown else {
            return PageLayout::new().child(EmptyState::new(
                IconName::Usb,
                "No board plugged in",
                "Connect an ESP32 dev board with a USB cable. espx notices it within a second, no setup needed.",
            ));
        };
        let bound: Vec<&Opened> = store
            .projects
            .iter()
            .filter(|opened| binds(opened, board))
            .collect();
        PageLayout::new()
            .child(Headline::new(board.label()))
            .child(
                h_flex()
                    .mt(Spacing::XXSmall.px())
                    .gap(px(6.))
                    .child(
                        Label::new(board.model.map_or_else(|| board.interface(), str::to_string))
                            .color(Color::Muted),
                    )
                    .child(Label::new("·").color(Color::Disabled))
                    .child(Label::new("connected").color(Color::Success)),
            )
            .child(Section::new("Details"))
            .child(details(board))
            .child(Section::new("Actions").description(
                "Reset restarts the firmware. Erase wipes the firmware and anything it stored.",
            ))
            .child(actions(board, store.board_tasks.get(&board.id).copied()))
            .when(board.name.is_none(), |page| {
                page.child(
                    div().mt(Spacing::Large.px()).child(
                        Label::new("Give it a name to tell boards apart. Run this in a terminal:")
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    ),
                )
                .child(div().mt(Spacing::Small.px()).child(CopyField::new(
                    "copy-rename",
                    format!("espx boards name {} my-board", board.id),
                )))
            })
            .child(Section::new("What AI agents may do").when(bound.is_empty(), |section| {
                section.description(
                    "Agents may only touch boards a project allows. Bind a project with `[board] id` in its espx.toml, or list the board under `[agent] boards`.",
                )
            }))
            .when(!bound.is_empty(), |page| {
                page.child(List::new().children(bound.into_iter().map(|opened| {
                    ListItem::new(("bound", opened.id.0), opened.project.name.clone())
                        .description(format!(
                            "Flash and reset {}, erase {}",
                            allowed(opened, Action::Flash, board),
                            allowed(opened, Action::Erase, board)
                        ))
                        .end_slot(
                            Label::new(opened.chip())
                                .mono()
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        )
                        .on_click(navigate(Page::Project(opened.id)))
                })))
            })
    }
}
