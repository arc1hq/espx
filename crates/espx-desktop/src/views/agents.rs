use super::{dispatch, ConnectClient, DisconnectClient};
use crate::connections::{Applied, Connection, Connections, EspxProblem, Work};
use crate::live::{self, Activity, Opened};
use crate::store::Store;
use espx_core::audit::Outcome;
use espx_core::clients::{Change, Server};
use espx_core::config::AgentPolicy;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Banner, Button, ButtonSize, ButtonStyle, CopyField, Disclosure, Headline, Label, LabelSize,
    List, ListItem, Page, Section, Tag,
};
use gpui::{ClipboardItem, Entity, Pixels};
use std::path::Path;

const ACTIVITY_SHOWN: usize = 10;

fn end_column() -> Pixels {
    px(ListItem::ACTION_COLUMN)
}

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

fn plan_line(plan: &Change, connections: &Connections) -> Option<String> {
    match plan {
        Change::Command { .. } => Some(format!("Runs {}", connections.describe(plan))),
        Change::File { .. } => Some(format!(
            "Adds espx to {}, keeping everything else in the file",
            connections.describe(plan)
        )),
        Change::Unchanged => None,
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

fn detail_text(text: impl Into<SharedString>) -> Label {
    Label::new(text)
        .mono()
        .size(LabelSize::XSmall)
        .color(Color::Muted)
}

fn client_detail(
    index: usize,
    connection: &Connection,
    connections: &Connections,
) -> Option<Disclosure> {
    let state = &connection.state;
    let id = ("client-detail", index);
    if let Some(server) = &state.server {
        return Some(
            Disclosure::new(id, "What it starts")
                .child(detail_text(server_line(server, connections))),
        );
    }
    if !state.installed {
        return Some(Disclosure::new(id, "Add it yourself").child(CopyField::new(
            ("copy-client", index),
            connection.fallback(),
        )));
    }
    let plan = plan_line(connection.plan.as_ref()?, connections)?;
    Some(Disclosure::new(id, "What Connect changes").child(detail_text(plan)))
}

fn client_status(connection: &Connection, connections: &Connections) -> (String, Color) {
    let state = &connection.state;
    match &state.problem {
        Some(problem) => (problem.clone(), Color::Error),
        None if state.connected() => (
            "Starts espx's MCP server in every project.".to_string(),
            Color::Placeholder,
        ),
        None if !state.installed => (
            "Not found on this computer.".to_string(),
            Color::Placeholder,
        ),
        None if connections.can_connect(connection) => (
            "Installed. Connect adds espx to its settings.".to_string(),
            Color::Placeholder,
        ),
        None => (
            "Connecting needs the espx command-line tool, see above.".to_string(),
            Color::Placeholder,
        ),
    }
}

fn client_action(index: usize, connection: &Connection, connections: &Connections) -> AnyElement {
    let id = ("client-action", index);
    if let Some(button) = connection_action(id, connection, connections, ButtonSize::Default) {
        return button.into_any_element();
    }
    if connection.state.installed {
        return Button::new(id, "Connect").disabled(true).into_any_element();
    }
    let line = connection.fallback();
    Button::new(id, "Copy command")
        .style(ButtonStyle::Subtle)
        .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(line.clone())))
        .into_any_element()
}

fn client_item(index: usize, connection: &Connection, connections: &Connections) -> ListItem {
    let (status, color) = client_status(connection, connections);
    let applied = connections
        .applied
        .get(&connection.client())
        .map(|applied| detail_text(applied_line(applied, connections)));
    let detail = client_detail(index, connection, connections);
    ListItem::new(("client", index), connection.state.client.label())
        .title_suffix(connection_tag(connection, connections))
        .description(status)
        .description_color(color)
        .when(applied.is_some() || detail.is_some(), |item| {
            item.below(
                v_flex()
                    .gap(Spacing::XSmall.px())
                    .children(applied)
                    .children(detail),
            )
        })
        .end_slot(client_action(index, connection, connections))
        .end_width(end_column())
}

fn permission(action: &'static str, allowed: bool) -> Tag {
    if allowed {
        Tag::new(action, Severity::Success)
    } else {
        Tag::neutral(format!("no {action}"))
    }
}

fn policy_item(index: usize, opened: &Opened, store: &Store) -> ListItem {
    let item =
        ListItem::new(("policy", index), opened.project.name.clone()).end_width(end_column());
    match &opened.policy {
        Err(error) => item.description(error.clone()).description_color(Color::Error),
        Ok(AgentPolicy { boards, .. }) if boards.is_empty() => item
            .description("Agents can build and read logs, but cannot flash, erase or reset a board. Bind one with `[board] id` or list it under `[agent] boards` in espx.toml.")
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

fn activity_item(index: usize, activity: &Activity) -> ListItem {
    let item = ListItem::new(("activity", index), activity.title.clone());
    let item = match (&activity.outcome, &activity.detail) {
        (Outcome::Ok, Some(detail)) => item.title_suffix(
            Label::new(detail.clone())
                .size(LabelSize::Small)
                .color(Color::Placeholder)
                .grow()
                .truncate(),
        ),
        (Outcome::Denied(_) | Outcome::Failed(_), Some(detail)) => item.description(detail.clone()),
        (_, None) => item,
    };
    item.end_slot(
        h_flex()
            .w_full()
            .justify_between()
            .gap(Spacing::Medium.px())
            .child(
                Label::new(activity.ago.clone())
                    .size(LabelSize::XSmall)
                    .color(Color::Placeholder),
            )
            .child(outcome_tag(&activity.outcome)),
    )
    .end_width(end_column())
}

fn activity(recent: &[Activity], all: Entity<bool>, cx: &App) -> AnyElement {
    if recent.is_empty() {
        return Label::new(
            "Nothing yet. When an agent flashes or reads a board, it shows up here.",
        )
        .color(Color::Placeholder)
        .into_any_element();
    }
    let shown = if *all.read(cx) {
        recent.len()
    } else {
        ACTIVITY_SHOWN.min(recent.len())
    };
    let hidden = recent.len() - shown;
    v_flex()
        .gap(Spacing::Medium.px())
        .child(
            List::new().children(
                recent[..shown]
                    .iter()
                    .enumerate()
                    .map(|(index, activity)| activity_item(index, activity)),
            ),
        )
        .when(recent.len() > ACTIVITY_SHOWN, |column| {
            let label = if hidden > 0 {
                format!("Show {hidden} more")
            } else {
                "Show fewer".to_string()
            };
            column.child(
                h_flex().child(
                    Button::new("activity-toggle", label)
                        .style(ButtonStyle::Subtle)
                        .size(ButtonSize::Compact)
                        .on_click(move |_, _, cx| {
                            all.update(cx, |all, cx| {
                                *all = !*all;
                                cx.notify();
                            });
                        }),
                ),
            )
        })
        .into_any_element()
}

const INSTALL_ESPX: &str = "cargo install --path crates/espx-cli";

fn espx_banner(problem: &EspxProblem, connections: &Entity<Connections>) -> Banner {
    let connections = connections.clone();
    let check = Button::new("check-espx", "Check again")
        .size(ButtonSize::Compact)
        .on_click(move |_, _, cx| connections.update(cx, Connections::refresh));
    match problem {
        EspxProblem::Missing => Banner::new(
            Severity::Warning,
            "Agents start espx through its command-line tool. Install it from a checkout of espx, then check again.",
        )
        .title("The espx command-line tool is not installed")
        .below(CopyField::new("install-espx", INSTALL_ESPX))
        .end_slot(check),
        EspxProblem::Failed(error) => Banner::new(Severity::Warning, error.clone())
            .title("Could not look for the espx command-line tool")
            .end_slot(check),
    }
}

impl RenderOnce for AgentsPage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let all = window.use_keyed_state("agents-activity-all", cx, |_, _| false);
        let store = self.store.read(cx);
        let connections = store.connections.read(cx);
        let missing_espx = match &connections.espx {
            Some(Err(error)) => Some(error.clone()),
            Some(Ok(_)) | None => None,
        };
        let clients = if connections.clients.is_empty() {
            Label::new("Looking for agents on this computer…")
                .color(Color::Placeholder)
                .into_any_element()
        } else {
            List::new()
                .children(
                    connections
                        .clients
                        .iter()
                        .enumerate()
                        .map(|(index, connection)| client_item(index, connection, connections)),
                )
                .into_any_element()
        };
        let policies = if store.projects.is_empty() {
            Label::new("Open a project to see what its agents may do.")
                .color(Color::Placeholder)
                .into_any_element()
        } else {
            List::new()
                .children(
                    store
                        .projects
                        .iter()
                        .enumerate()
                        .map(|(index, opened)| policy_item(index, opened, store)),
                )
                .into_any_element()
        };
        Page::new()
            .child(Headline::new("AI agents"))
            .child(div().mt(Spacing::XXSmall.px()).child(
                Label::new("Connected agents can build, flash and read logs through espx. They only touch boards a project allows, and everything they do is logged below.")
                    .color(Color::Muted),
            ))
            .when_some(missing_espx, |page, problem| {
                page.child(espx_banner(&problem, &store.connections))
            })
            .child(Section::new("Clients").description(
                "Connect adds espx's MCP server to the client's own settings, for every project. Restart an app after connecting it.",
            ))
            .child(clients)
            .child(Section::new("Project permissions").description(
                "What agents may do to boards, from `[agent]` in each open project's espx.toml.",
            ))
            .child(policies)
            .child(
                Section::new("Activity").end_slot(
                    Label::new("~/.espx/agent.log")
                        .mono()
                        .size(LabelSize::XSmall)
                        .color(Color::Placeholder),
                ),
            )
            .child(activity(&store.live.recent, all, cx))
    }
}
