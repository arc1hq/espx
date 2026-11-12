use crate::live;
use crate::store::Store;
use crate::ui::prelude::*;
use crate::ui::{CopyField, Headline, Label, LabelSize, List, ListItem, Page, Section};
use espx_core::audit::{Entry, Outcome};
use gpui::Entity;

const CLIENTS: &[(&str, &str)] = &[
    ("Claude Code", "claude-code"),
    ("Codex", "codex"),
    ("Cursor", "cursor"),
    ("VS Code", "vscode"),
    ("Claude Desktop", "claude-desktop"),
];

#[derive(IntoElement)]
pub struct AgentsPage {
    store: Entity<Store>,
}

impl AgentsPage {
    pub fn new(store: Entity<Store>) -> AgentsPage {
        AgentsPage { store }
    }
}

fn client_item(index: usize, name: &'static str, client: &'static str, store: &Store) -> ListItem {
    let used = store
        .live
        .activity
        .iter()
        .any(|entry| entry.client.to_ascii_lowercase().replace(' ', "-") == client);
    ListItem::new(("client", index), name)
        .when(used, |item| {
            item.title_suffix(
                Label::new("connected")
                    .size(LabelSize::Small)
                    .color(Color::Success),
            )
        })
        .below(CopyField::new(
            ("copy-client", index),
            format!("espx mcp install --client {client}"),
        ))
}

fn outcome_tag(outcome: &Outcome, cx: &App) -> Div {
    let (label, severity) = match outcome {
        Outcome::Ok => ("ok", Severity::Success),
        Outcome::Denied(_) => ("denied", Severity::Error),
        Outcome::Failed(_) => ("failed", Severity::Warning),
    };
    div()
        .px(px(6.))
        .rounded(px(4.))
        .bg(severity.background(cx))
        .child(
            Label::new(label)
                .mono()
                .size(LabelSize::XSmall)
                .color(severity.color()),
        )
}

fn activity_item(index: usize, entry: &Entry, now: u64, cx: &App) -> ListItem {
    let detail = match &entry.outcome {
        Outcome::Ok => entry.board.clone().map(|board| format!("on {board}")),
        Outcome::Denied(report) | Outcome::Failed(report) => Some(report.message.clone()),
    };
    ListItem::new(
        ("activity", index),
        format!("{} · {}", entry.client, entry.tool),
    )
    .when_some(detail, ListItem::description)
    .end_slot(
        h_flex()
            .gap(px(10.))
            .child(
                Label::new(live::ago(entry.ts, now))
                    .mono()
                    .size(LabelSize::XSmall)
                    .color(Color::Placeholder),
            )
            .child(outcome_tag(&entry.outcome, cx)),
    )
}

impl RenderOnce for AgentsPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let store = self.store.read(cx);
        let activity: Vec<ListItem> = store
            .live
            .activity
            .iter()
            .rev()
            .enumerate()
            .map(|(index, entry)| activity_item(index, entry, store.now, cx))
            .collect();
        Page::new()
            .child(Headline::new("AI agents"))
            .child(div().mt(Spacing::XXSmall.px()).child(
                Label::new("Connected agents can build, flash and read logs through espx. They only touch boards you allow, and everything they do is logged below.")
                    .color(Color::Muted),
            ))
            .child(Section::new("Connect a client").description(
                "Run the line for your agent in a terminal. It adds espx's MCP server to that client.",
            ))
            .child(List::new().children(
                CLIENTS
                    .iter()
                    .enumerate()
                    .map(|(index, (name, client))| client_item(index, name, client, store)),
            ))
            .child(
                Section::new("Activity").end_slot(
                    Label::new("~/.espx/agent.log")
                        .mono()
                        .size(LabelSize::XSmall)
                        .color(Color::Placeholder),
                ),
            )
            .map(|page| {
                if activity.is_empty() {
                    page.child(
                        Label::new("Nothing yet. When an agent flashes or reads a board, it shows up here.")
                            .color(Color::Placeholder),
                    )
                } else {
                    page.child(List::new().children(activity))
                }
            })
    }
}
