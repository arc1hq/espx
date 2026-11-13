use crate::cli::{AgentPermission, Switch};
use crate::output;
use espx_core::cargo::Project;
use espx_core::config::{
    self, Action, AgentChange, AgentPolicy, BoardsChange, Names, ProjectConfig,
};
use espx_core::error::Error;
use espx_core::paths::resolve_dir;
use std::path::Path;

pub fn change(
    boards: Option<Vec<String>>,
    no_boards: bool,
    bound_board: bool,
    flash: Option<Switch>,
    erase: Option<Switch>,
) -> AgentChange {
    let on = |switch: Switch| match switch {
        Switch::On => true,
        Switch::Off => false,
    };
    AgentChange {
        boards: match (boards, no_boards, bound_board) {
            (Some(boards), _, _) => BoardsChange::Listed(boards),
            (None, true, _) => BoardsChange::Listed(Vec::new()),
            (None, false, true) => BoardsChange::Bound,
            (None, false, false) => BoardsChange::Keep,
        },
        flash: flash.map(on),
        erase: erase.map(on),
    }
}

fn project_dir(dir: &str) -> Result<std::path::PathBuf, Error> {
    Ok(Project::open(&resolve_dir(dir))?.dir)
}

pub fn show(dir: &str, json: bool) -> Result<(), Error> {
    let dir = project_dir(dir)?;
    print(&dir, &ProjectConfig::load(&dir)?, json)
}

pub fn set(dir: &str, json: bool, change: &AgentChange) -> Result<(), Error> {
    let dir = project_dir(dir)?;
    let change = AgentChange {
        boards: match &change.boards {
            BoardsChange::Listed(boards) => BoardsChange::Listed(
                boards
                    .iter()
                    .map(|board| config::agent_board(&dir, Some(board)))
                    .collect::<Result<_, _>>()?,
            ),
            BoardsChange::Keep => BoardsChange::Keep,
            BoardsChange::Bound => BoardsChange::Bound,
        },
        ..change.clone()
    };
    let written = config::change_agent(&dir, &change)?;
    if !json {
        output::ok(&format!("updated {}", ProjectConfig::path(&dir).display()));
    }
    print(&dir, &written, json)
}

pub fn allow(
    dir: &str,
    json: bool,
    permission: AgentPermission,
    board: Option<&str>,
) -> Result<(), Error> {
    let dir = project_dir(dir)?;
    let action = match permission {
        AgentPermission::Flash => Action::Flash,
        AgentPermission::Erase => Action::Erase,
        AgentPermission::Reset => Action::Reset,
    };
    let board = config::agent_board(&dir, board)?;
    let written = config::allow_agent(&dir, action, &board)?;
    if !json {
        output::ok(&format!(
            "agents may now {} {board} ({})",
            action.as_str(),
            ProjectConfig::path(&dir).display()
        ));
    }
    print(&dir, &written, json)
}

fn print(dir: &Path, project: &ProjectConfig, json: bool) -> Result<(), Error> {
    let names = Names::load()?;
    let policy = AgentPolicy::new(project, &names);
    if json {
        output::print_json(&policy);
    } else {
        output::print_agent_policy(
            &ProjectConfig::path(dir),
            &policy,
            project
                .agent
                .as_ref()
                .is_none_or(|agent| agent.boards.is_none()),
            &names,
        );
    }
    Ok(())
}
