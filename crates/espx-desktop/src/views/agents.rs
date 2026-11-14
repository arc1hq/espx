use super::{dispatch, AllowAgent, ConnectClient, DisconnectClient, InstallCommandLineTool};
use crate::connections::{Applied, Connection, Connections, EspxProblem, Work};
use crate::live::{self, Activity, Allow, ClientActivity, Opened, ProjectId};
use crate::store::{PolicyEdit, Store};
use crate::updater::{CliLink, Updater};
use espx_core::audit::Outcome;
use espx_core::clients::{Change, Server};
use espx_core::config::{AgentConfig, AgentPolicy, ProjectConfig};
use espx_core::paths;
use espx_desktop::ui::prelude::*;
use espx_desktop::ui::{
    Banner, Button, ButtonSize, ButtonStyle, CopyField, Disclosure, Headline, Label, LabelSize,
    List, ListItem, Page, Section, Select, Switch, Tag,
};
use gpui::{ClipboardItem, Entity, Pixels};
use std::path::Path;

const CALLS_SHOWN: usize = 5;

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
        Some(Work::Connecting) => Button::new(id, "Connecting…").busy(true),
        Some(Work::Disconnecting) => Button::new(id, "Disconnecting…")
            .style(ButtonStyle::Subtle)
            .busy(true),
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
    let failure = connections
        .failures
        .get(&connection.client())
        .map(|failure| {
            Label::new(format!("Last attempt failed: {failure}"))
                .size(LabelSize::XSmall)
                .color(Color::Error)
        });
    let detail = client_detail(index, connection, connections);
    ListItem::new(("client", index), connection.state.client.label())
        .title_suffix(connection_tag(connection, connections))
        .description(status)
        .description_color(color)
        .when(
            applied.is_some() || failure.is_some() || detail.is_some(),
            |item| {
                item.below(
                    v_flex()
                        .gap(Spacing::XSmall.px())
                        .children(failure)
                        .children(applied)
                        .children(detail),
                )
            },
        )
        .end_slot(client_action(index, connection, connections))
        .end_width(end_column())
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

struct Candidate {
    id: String,
    label: String,
}

fn candidates(policy: &AgentPolicy, store: &Store) -> Vec<Candidate> {
    let mut candidates: Vec<Candidate> = store
        .live
        .boards
        .iter()
        .map(|board| Candidate {
            id: board.id.clone(),
            label: board.label(),
        })
        .collect();
    for id in &policy.boards {
        if !candidates.iter().any(|known| same(&known.id, id)) {
            candidates.push(Candidate {
                id: id.clone(),
                label: format!("{id} (not plugged in)"),
            });
        }
    }
    candidates
}

fn board_label(id: &str, store: &Store) -> String {
    store
        .live
        .board(id)
        .map_or_else(|| id.to_string(), live::Board::label)
}

fn listed_as(entry: &str, id: &str, store: &Store) -> bool {
    same(entry, id)
        || store
            .live
            .board(id)
            .and_then(|board| board.name.as_deref())
            .is_some_and(|name| name == entry)
}

fn toggled(agent: &AgentConfig, policy: &AgentPolicy, id: &str, store: &Store) -> AgentConfig {
    let mut boards = agent
        .boards
        .clone()
        .unwrap_or_else(|| policy.boards.clone());
    if policy.boards.iter().any(|known| same(known, id)) {
        boards.retain(|entry| !listed_as(entry, id, store));
    } else {
        boards.push(id.to_string());
    }
    AgentConfig {
        boards: Some(boards),
        ..agent.clone()
    }
}

fn boards_summary(
    opened: &Opened,
    agent: &AgentConfig,
    policy: &AgentPolicy,
    store: &Store,
) -> String {
    let labels: Vec<String> = policy
        .boards
        .iter()
        .map(|id| board_label(id, store))
        .collect();
    match (&agent.boards, opened.bound()) {
        (None, Some(bound)) => format!("Bound board: {}", board_label(bound, store)),
        (None, None) => "None: no board is bound".to_string(),
        (Some(_), _) if labels.is_empty() => "No boards".to_string(),
        (Some(_), _) => labels.join(", "),
    }
}

fn boards_select(
    index: usize,
    opened: &Opened,
    agent: &AgentConfig,
    policy: &AgentPolicy,
    entity: &Entity<Store>,
    store: &Store,
) -> Select {
    let id = opened.id;
    let write = |agent: AgentConfig| {
        let entity = entity.clone();
        move |_: &mut Window, cx: &mut App| {
            let agent = agent.clone();
            entity.update(cx, |store, cx| store.set_agent(id, agent, cx));
        }
    };
    let bound = opened.bound().map_or_else(
        || "The project's bound board (none yet)".to_string(),
        |bound| format!("The project's bound board ({})", board_label(bound, store)),
    );
    let mut select = Select::new(
        ("agent-boards", index),
        boards_summary(opened, agent, policy, store),
    )
    .full_width()
    .option(
        bound,
        agent.boards.is_none(),
        write(AgentConfig {
            boards: None,
            ..agent.clone()
        }),
    )
    .option(
        "No boards",
        agent.boards.as_ref().is_some_and(Vec::is_empty),
        write(AgentConfig {
            boards: Some(Vec::new()),
            ..agent.clone()
        }),
    );
    for candidate in candidates(policy, store) {
        let listed = agent
            .boards
            .as_ref()
            .is_some_and(|_| policy.boards.iter().any(|known| same(known, &candidate.id)));
        select = select.option(
            candidate.label,
            listed,
            write(toggled(agent, policy, &candidate.id, store)),
        );
    }
    select
}

fn policy_switch(
    id: (&'static str, usize),
    on: bool,
    saving: bool,
    change: impl Fn(bool) -> AgentConfig + 'static,
    project: ProjectId,
    entity: &Entity<Store>,
) -> Switch {
    let entity = entity.clone();
    Switch::new(id, on)
        .disabled(saving)
        .on_toggle(move |on, _, cx| {
            let agent = change(on);
            entity.update(cx, |store, cx| store.set_agent(project, agent, cx));
        })
}

fn permission_row(
    id: (&'static str, usize),
    title: &'static str,
    description: impl Into<SharedString>,
    control: impl IntoElement,
) -> ListItem {
    ListItem::new(id, title)
        .description(description)
        .end_slot(h_flex().w_full().justify_end().child(control))
        .end_width(end_column())
}

fn policy_header(opened: &Opened, saving: bool) -> Div {
    h_flex()
        .gap(Spacing::Small.px())
        .child(Label::new(opened.project.name.clone()).weight(FontWeight::MEDIUM))
        .child(Tag::neutral(opened.chip()))
        .child(
            div().flex_1().min_w_0().child(
                Label::new(live::abbreviate(&ProjectConfig::path(&opened.project.dir)))
                    .mono()
                    .size(LabelSize::XSmall)
                    .color(Color::Placeholder)
                    .truncate(),
            ),
        )
        .when(saving, |header| {
            header.child(Tag::new("saving…", Severity::Info))
        })
}

fn policy_rows(
    index: usize,
    opened: &Opened,
    saving: bool,
    entity: &Entity<Store>,
    store: &Store,
) -> List {
    let (Ok(policy), Some(agent)) = (&opened.policy, opened.agent()) else {
        let error = match &opened.policy {
            Err(error) => error.clone(),
            Ok(_) => "espx.toml cannot be read.".to_string(),
        };
        return List::new().child(
            ListItem::new(("policy-error", index), "espx.toml cannot be read")
                .description(format!(
                    "{error} Agents may touch no board until it parses."
                ))
                .description_color(Color::Error),
        );
    };
    let reach = if policy.boards.is_empty() {
        "None chosen: agents can build and read logs, but not flash, erase or reset."
    } else {
        "The boards agents may touch. Reset is always allowed on them."
    };
    let project = opened.id;
    let flash_agent = agent.clone();
    let erase_agent = agent.clone();
    List::new()
        .child(permission_row(
            ("agent-boards-row", index),
            "Boards",
            reach,
            boards_select(index, opened, &agent, policy, entity, store).disabled(saving),
        ))
        .child(permission_row(
            ("agent-flash-row", index),
            "Flash",
            "Build and write firmware to those boards.",
            policy_switch(
                ("agent-flash", index),
                agent.flash,
                saving,
                move |flash| AgentConfig {
                    flash,
                    ..flash_agent.clone()
                },
                project,
                entity,
            ),
        ))
        .child(permission_row(
            ("agent-erase-row", index),
            "Erase",
            "Wipe all flash on those boards, firmware and stored data.",
            policy_switch(
                ("agent-erase", index),
                agent.erase,
                saving,
                move |erase| AgentConfig {
                    erase,
                    ..erase_agent.clone()
                },
                project,
                entity,
            ),
        ))
}

fn policy_group(index: usize, opened: &Opened, entity: &Entity<Store>, store: &Store) -> Div {
    let edit = store.policy_edits.get(&opened.project.dir);
    let saving = edit == Some(&PolicyEdit::Saving);
    let failure = match edit {
        Some(PolicyEdit::Failed(message)) => {
            let dir = opened.project.dir.clone();
            let entity = entity.clone();
            Some(
                Banner::new(Severity::Error, message.clone())
                    .title("Could not change the agent policy")
                    .end_slot(
                        Button::new(("policy-dismiss", index), "Dismiss")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .on_click(move |_, _, cx| {
                                let dir = dir.clone();
                                entity.update(cx, |store, cx| store.dismiss_policy_error(&dir, cx));
                            }),
                    ),
            )
        }
        Some(PolicyEdit::Saving) | None => None,
    };
    v_flex()
        .gap(Spacing::Small.px())
        .child(policy_header(opened, saving))
        .child(policy_rows(index, opened, saving, entity, store))
        .children(failure)
}

fn outcome_tag(outcome: &Outcome) -> Tag {
    match outcome {
        Outcome::Ok => Tag::new("ok", Severity::Success),
        Outcome::Denied(_) => Tag::new("denied", Severity::Error),
        Outcome::Failed(_) => Tag::new("failed", Severity::Warning),
    }
}

fn allowed_now(allow: &Allow, store: &Store) -> bool {
    store
        .policy_of(&allow.project)
        .is_some_and(|policy| policy.allows(allow.action, &allow.board))
}

fn allow_row(id: (SharedString, usize), call: &Activity, store: &Store) -> Option<AnyElement> {
    let allow = call.allow.as_ref()?;
    if allowed_now(allow, store) {
        return Some(Tag::new("allowed now", Severity::Success).into_any_element());
    }
    let board = call
        .board
        .clone()
        .unwrap_or_else(|| allow.board.clone().into());
    let saving = store.policy_edits.get(&allow.project) == Some(&PolicyEdit::Saving);
    Some(
        Button::new(id, format!("Allow {} on {board}…", allow.action.as_str()))
            .size(ButtonSize::Compact)
            .disabled(saving)
            .on_click(dispatch(AllowAgent {
                allow: allow.clone(),
                board: board.to_string(),
            }))
            .into_any_element(),
    )
}

fn call_item(client: &SharedString, index: usize, call: &Activity, store: &Store) -> ListItem {
    let id = || (client.clone(), index);
    let mut below = Vec::new();
    if call.detail.is_some() {
        below.extend(call.args.clone().map(|args| {
            Label::new(args)
                .size(LabelSize::Small)
                .color(Color::Muted)
                .truncate()
                .into_any_element()
        }));
    }
    below.extend(allow_row(
        (format!("allow-{client}").into(), index),
        call,
        store,
    ));
    let item =
        ListItem::new(id(), call.tool.clone()).when_some(call.board.clone(), |item, board| {
            item.title_suffix(
                Label::new(format!("on {board}"))
                    .size(LabelSize::Small)
                    .color(Color::Placeholder)
                    .grow()
                    .truncate(),
            )
        });
    let item = match (&call.detail, &call.args) {
        (Some(detail), _) => {
            item.description(detail.clone())
                .description_color(match call.outcome {
                    Outcome::Denied(_) => Color::Error,
                    Outcome::Ok | Outcome::Failed(_) => Color::Muted,
                })
        }
        (None, Some(args)) => item.description(args.clone()),
        (None, None) => item,
    };
    item.when(!below.is_empty(), |item| {
        item.below(
            v_flex()
                .items_start()
                .gap(Spacing::Small.px())
                .children(below),
        )
    })
    .end_slot(
        v_flex()
            .w_full()
            .items_end()
            .gap(px(2.))
            .child(outcome_tag(&call.outcome))
            .child(
                Label::new(call.when.clone())
                    .size(LabelSize::XSmall)
                    .color(Color::Placeholder),
            ),
    )
    .end_width(end_column())
}

fn client_calls(group: &ClientActivity, all: Entity<bool>, store: &Store, cx: &App) -> Div {
    let total = group.calls.len();
    let shown = if *all.read(cx) {
        total
    } else {
        CALLS_SHOWN.min(total)
    };
    let hidden = total - shown;
    let count = match total {
        1 => "1 call".to_string(),
        count => format!("{count} calls"),
    };
    v_flex()
        .gap(Spacing::Small.px())
        .child(
            h_flex()
                .gap(Spacing::Small.px())
                .child(Label::new(group.client.clone()).weight(FontWeight::MEDIUM))
                .child(
                    Label::new(format!("{count} · last {}", group.last))
                        .size(LabelSize::Small)
                        .color(Color::Placeholder),
                ),
        )
        .child(
            List::new().children(
                group.calls[..shown]
                    .iter()
                    .enumerate()
                    .map(|(index, call)| call_item(&group.client, index, call, store)),
            ),
        )
        .when(total > CALLS_SHOWN, |column| {
            let label = if hidden > 0 {
                format!("Show {hidden} more")
            } else {
                "Show fewer".to_string()
            };
            column.child(
                h_flex().child(
                    Button::new(
                        ElementId::Name(format!("activity-toggle-{}", group.client).into()),
                        label,
                    )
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
}

fn activity(store: &Store, expanded: Vec<Entity<bool>>, cx: &App) -> AnyElement {
    if store.live.clients.is_empty() {
        return Label::new(
            "Nothing yet. Calls show up here as agents make them: builds, flashes, logs read.",
        )
        .color(Color::Placeholder)
        .into_any_element();
    }
    v_flex()
        .gap(Spacing::XLarge.px())
        .children(
            store
                .live
                .clients
                .iter()
                .zip(expanded)
                .map(|(group, all)| client_calls(group, all, store, cx)),
        )
        .into_any_element()
}

const INSTALL_ESPX: &str = "cargo install --path crates/espx-cli";

fn espx_banner(problem: &EspxProblem, connections: &Entity<Connections>, cli: CliLink) -> Banner {
    let connections = connections.clone();
    let check = Button::new("check-espx", "Check again")
        .size(ButtonSize::Compact)
        .on_click(move |_, _, cx| connections.update(cx, Connections::refresh));
    match problem {
        EspxProblem::Missing if cli.offered() || cli == CliLink::Linking => Banner::new(
            Severity::Warning,
            "Agents start espx through its command-line tool. This app carries one; install it and agents can use it.",
        )
        .title("The espx command-line tool is not installed")
        .end_slot(
            Button::new("install-espx", "Install command line tool")
                .size(ButtonSize::Compact)
                .busy(cli == CliLink::Linking)
                .on_click(dispatch(InstallCommandLineTool)),
        ),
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
        let clients: Vec<SharedString> = self
            .store
            .read(cx)
            .live
            .clients
            .iter()
            .map(|group| group.client.clone())
            .collect();
        let expanded: Vec<Entity<bool>> = clients
            .into_iter()
            .map(|client| {
                let key = ElementId::Name(format!("activity-all-{client}").into());
                window.use_keyed_state(key, cx, |_, _| false)
            })
            .collect();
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
            Label::new("Open a project to choose what its agents may do.")
                .color(Color::Placeholder)
                .into_any_element()
        } else {
            v_flex()
                .gap(Spacing::XLarge.px())
                .children(
                    store
                        .projects
                        .iter()
                        .enumerate()
                        .map(|(index, opened)| policy_group(index, opened, &self.store, store)),
                )
                .into_any_element()
        };
        Page::new()
            .child(Headline::new("AI agents"))
            .child(div().mt(Spacing::XXSmall.px()).child(
                Label::new("Connected agents can build, flash and read logs through espx. They only touch boards a project allows, and everything they do is logged below.")
                    .color(Color::Muted)
.description(),
            ))
            .when_some(missing_espx, |page, problem| {
                let cli = Updater::global(cx)
                    .map_or(CliLink::Unavailable, |updater| updater.read(cx).cli);
                page.child(espx_banner(&problem, &store.connections, cli))
            })
            .child(Section::new("Clients").description(
                "Connect adds espx's MCP server to the client's own settings, for every project. Restart an app after connecting it.",
            ))
            .child(clients)
            .child(Section::new("Project permissions").description(
                "What agents may do to boards, kept in the [agent] section of each open project's espx.toml. Changes are written there at once; other lines and comments stay as they were.",
            ))
            .child(policies)
            .child(
                Section::new("Activity").end_slot(
                    Label::new(live::abbreviate(&paths::agent_log()))
                        .mono()
                        .size(LabelSize::XSmall)
                        .color(Color::Placeholder),
                ),
            )
            .child(activity(store, expanded, cx))
    }
}
