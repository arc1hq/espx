use super::{dispatch, ConnectClient, DisconnectClient};
use crate::connections::{Applied, Connection, Connections, Work};
use crate::live::{self, Opened};
use crate::store::Store;
use espx_core::audit::{Entry, Outcome};
use espx_core::clients::{Change, Server};
use espx_core::config::AgentPolicy;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Banner, Button, ButtonSize, ButtonStyle, CopyField, Headline, Label, LabelSize, List, ListItem,
    Page, Section, Tag,
};
use gpui::Entity;
use std::path::Path;

#[derive(IntoElement)]
pub struct AgentsPage {
    store: Entity<Store>,
}

impl AgentsPage {
    pub fn new(store: Entity<Store>) -> AgentsPage {
        AgentsPage { store }
    }
}

pub fn connection_tag(connection: &Connection, connections: &Connections) -> Tag {
    match connections.work(connection.client()) {
        Some(Work::Connecting) => Tag::new("connecting…", Severity::Info),
        Some(Work::Disconnecting) => Tag::new("disconnecting…", Severity::Info),
        None if connection.state.connected() => Tag::new("connected", Severity::Success),
        None if connection.state.installed => Tag::neutral("not connected"),
        None => Tag::neutral("not installed"),
    }
}

pub fn connection_action(
    id: impl Into<ElementId>,
    connection: &Connection,
    connections: &Connections,
    size: ButtonSize,
) -> Option<Button> {
    let client = connection.client();
    let button = match connections.work(client) {
        Some(Work::Connecting) => Button::new(id, "Connecting…").disabled(true),
        Some(Work::Disconnecting) => Button::new(id, "Disconnecting…").disabled(true),
        None if connection.state.connected() => Button::new(id, "Disconnect")
            .style(ButtonStyle::Subtle)
            .on_click(dispatch(DisconnectClient { client })),
        None if connections.can_connect(connection) => {
            Button::new(id, "Connect").on_click(dispatch(ConnectClient { client }))
        }
        None => return None,
    };
    Some(button.size(size))
}

fn server_line(server: &Server, connections: &Connections) -> String {
    std::iter::once(connections.tilde(Path::new(&server.command)))
        .chain(server.args.iter().cloned())
        .collect::<Vec<_>>()
        .join(" ")
}

fn plan_line(plan: Option<&Change>, connections: &Connections) -> String {
    match plan {
        Some(change @ Change::Command { .. }) => {
            format!("Connect runs `{}`", connections.describe(change))
        }
        Some(change @ Change::File { .. }) => {
            format!("Connect adds espx to {}", connections.describe(change))
        }
        Some(Change::Unchanged) | None => {
            "Connecting needs the espx command-line tool, see above".to_string()
        }
    }
}

fn applied_line(applied: &Applied, connections: &Connections) -> String {
    let what = connections.describe(&applied.change);
    match (&applied.change, applied.work) {
        (Change::Command { .. }, Work::Connecting | Work::Disconnecting) => format!("Ran {what}"),
        (Change::File { .. }, Work::Connecting) => format!("Wrote espx into {what}"),
        (Change::File { .. }, Work::Disconnecting) => format!("Removed espx from {what}"),
        (Change::Unchanged, Work::Connecting | Work::Disconnecting) => {
            "Nothing needed to change".to_string()
        }
    }
}

fn client_item(index: usize, connection: &Connection, connections: &Connections) -> ListItem {
    let state = &connection.state;
    let item = ListItem::new(("client", index), state.client.label())
        .title_suffix(connection_tag(connection, connections));
    let item = match (&state.problem, &state.server) {
        (Some(problem), _) => item
            .description(problem.clone())
            .description_color(Color::Error),
        (None, Some(server)) => {
            item.description(format!("Starts {}", server_line(server, connections)))
        }
        (None, None) if state.installed => {
            item.description(plan_line(connection.plan.as_ref(), connections))
        }
        (None, None) => {
            item.description("Not found on this computer. To add espx to it yourself, run:")
        }
    };
    let fallback = (!state.installed && !state.connected())
        .then(|| CopyField::new(("copy-client", index), connection.fallback()));
    let applied = connections.applied.get(&state.client).map(|applied| {
        Label::new(applied_line(applied, connections))
            .mono()
            .size(LabelSize::XSmall)
            .color(Color::Muted)
    });
    item.when(fallback.is_some() || applied.is_some(), |item| {
        item.below(
            v_flex()
                .gap(Spacing::XSmall.px())
                .children(fallback)
                .children(applied),
        )
    })
    .when_some(
        connection_action(
            ("client-action", index),
            connection,
            connections,
            ButtonSize::Default,
        ),
        ListItem::end_slot,
    )
}

fn permission(action: &'static str, allowed: bool) -> Tag {
    if allowed {
        Tag::new(action, Severity::Success)
    } else {
        Tag::neutral(format!("no {action}"))
    }
}

fn policy_item(index: usize, opened: &Opened, store: &Store) -> ListItem {
    let item = ListItem::new(("policy", index), opened.project.name.clone());
    match &opened.policy {
        Err(error) => item.description(error.clone()).description_color(Color::Error),
        Ok(AgentPolicy { boards, .. }) if boards.is_empty() => item
            .description("No boards. Agents can build and read logs, but cannot flash, erase or reset a board. Bind one with `[board] id` or list it under `[agent] boards` in espx.toml.")
            .end_slot(Tag::neutral("no boards")),
        Ok(policy) => {
            let boards: Vec<String> = policy
                .boards
                .iter()
                .map(|id| store.live.board(id).map_or_else(|| id.clone(), live::Board::label))
                .collect();
            item.description(format!("On {}", boards.join(", "))).end_slot(
                h_flex()
                    .gap(Spacing::XSmall.px())
                    .child(permission("flash", policy.flash))
                    .child(permission("erase", policy.erase))
                    .child(permission("reset", true)),
            )
        }
    }
}

fn outcome_tag(outcome: &Outcome) -> Tag {
    match outcome {
        Outcome::Ok => Tag::new("ok", Severity::Success),
        Outcome::Denied(_) => Tag::new("denied", Severity::Error),
        Outcome::Failed(_) => Tag::new("failed", Severity::Warning),
    }
}

fn activity_item(index: usize, entry: &Entry, now: u64) -> ListItem {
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
            .child(outcome_tag(&entry.outcome)),
    )
}

impl RenderOnce for AgentsPage {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let store = self.store.read(cx);
        let connections = store.connections.read(cx);
        let activity: Vec<ListItem> = store
            .live
            .activity
            .iter()
            .rev()
            .enumerate()
            .map(|(index, entry)| activity_item(index, entry, store.now))
            .collect();
        let missing_espx = match &connections.espx {
            Some(Err(error)) => Some(error.clone()),
            Some(Ok(_)) | None => None,
        };
        Page::new()
            .child(Headline::new("AI agents"))
            .child(div().mt(Spacing::XXSmall.px()).child(
                Label::new("Connected agents can build, flash and read logs through espx. They only touch boards a project allows, and everything they do is logged below.")
                    .color(Color::Muted),
            ))
            .when_some(missing_espx, |page, error| {
                page.child(Banner::new(Severity::Warning, error))
            })
            .child(Section::new("Clients").description(
                "Connect adds espx's MCP server to the client's own settings, for every project. Restart an app after connecting it.",
            ))
            .map(|page| {
                if connections.clients.is_empty() {
                    page.child(Label::new("Looking for agents on this computer…").color(Color::Placeholder))
                } else {
                    page.child(List::new().children(
                        connections
                            .clients
                            .iter()
                            .enumerate()
                            .map(|(index, connection)| client_item(index, connection, connections)),
                    ))
                }
            })
            .child(Section::new("Project permissions").description(
                "What agents may do to boards, from `[agent]` in each open project's espx.toml.",
            ))
            .map(|page| {
                if store.projects.is_empty() {
                    page.child(
                        Label::new("Open a project to see what its agents may do.")
                            .color(Color::Placeholder),
                    )
                } else {
                    page.child(List::new().children(
                        store
                            .projects
                            .iter()
                            .enumerate()
                            .map(|(index, opened)| policy_item(index, opened, store)),
                    ))
                }
            })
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
