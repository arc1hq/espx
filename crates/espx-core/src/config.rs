use crate::board::{self, BoardId};
use crate::error::Error;
use crate::espflash::{self, Port};
use crate::paths;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

pub const PROJECT_FILE: &str = "espx.toml";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct ProjectConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<BoardBinding>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<AgentConfig>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct BoardBinding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baud: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub struct AgentConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boards: Option<Vec<String>>,
    #[serde(default)]
    pub erase: bool,
    #[serde(default = "allowed")]
    pub flash: bool,
}

fn allowed() -> bool {
    true
}

impl Default for AgentConfig {
    fn default() -> AgentConfig {
        AgentConfig {
            boards: None,
            erase: false,
            flash: true,
        }
    }
}

impl AgentConfig {
    #[must_use]
    pub fn allowing(
        &self,
        project: &ProjectConfig,
        names: &Names,
        action: Action,
        board: &str,
    ) -> AgentConfig {
        let mut agent = self.clone();
        let current = ProjectConfig {
            agent: Some(self.clone()),
            ..project.clone()
        };
        let policy = AgentPolicy::new(&current, names);
        if !policy.boards.iter().any(|known| same(known, board)) {
            let mut boards = agent
                .boards
                .clone()
                .unwrap_or_else(|| project.board_id().map(str::to_string).into_iter().collect());
            boards.push(board.to_string());
            agent.boards = Some(boards);
        }
        match action {
            Action::Flash => agent.flash = true,
            Action::Erase => agent.erase = true,
            Action::Reset => {}
        }
        agent
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoardsChange {
    Keep,
    Bound,
    Listed(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentChange {
    pub boards: BoardsChange,
    pub flash: Option<bool>,
    pub erase: Option<bool>,
}

impl AgentConfig {
    #[must_use]
    pub fn changed(&self, change: &AgentChange) -> AgentConfig {
        AgentConfig {
            boards: match &change.boards {
                BoardsChange::Keep => self.boards.clone(),
                BoardsChange::Bound => None,
                BoardsChange::Listed(boards) => Some(boards.clone()),
            },
            flash: change.flash.unwrap_or(self.flash),
            erase: change.erase.unwrap_or(self.erase),
        }
    }
}

impl ProjectConfig {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join(PROJECT_FILE)
    }

    pub fn load(dir: &Path) -> Result<ProjectConfig, Error> {
        read(&Self::path(dir))
    }

    pub fn parse(text: &str, path: &Path) -> Result<ProjectConfig, Error> {
        parse(text, path)
    }

    pub fn bound_to(id: &str) -> ProjectConfig {
        ProjectConfig {
            board: Some(BoardBinding {
                id: Some(id.to_string()),
                baud: None,
            }),
            agent: None,
        }
    }

    pub fn board_id(&self) -> Option<&str> {
        self.board
            .as_ref()
            .and_then(|board| board.id.as_deref())
            .filter(|id| !id.is_empty())
    }

    pub fn baud(&self) -> Option<u32> {
        self.board.as_ref().and_then(|board| board.baud)
    }

    pub fn agent_config(&self) -> AgentConfig {
        self.agent.clone().unwrap_or_default()
    }

    pub fn text(&self) -> String {
        toml::to_string(self).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Names {
    #[serde(default)]
    names: BTreeMap<String, String>,
}

impl Names {
    pub fn load() -> Result<Names, Error> {
        read(&paths::boards_file())
    }

    pub fn parse(text: &str, path: &Path) -> Result<Names, Error> {
        parse(text, path)
    }

    pub fn name_of(&self, id: &str) -> Option<&str> {
        self.names
            .iter()
            .find(|(known, _)| same(known, id))
            .map(|(_, name)| name.as_str())
    }

    pub fn id_of(&self, name: &str) -> Option<&str> {
        self.names
            .iter()
            .find(|(_, known)| *known == name)
            .map(|(id, _)| id.as_str())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.names
            .iter()
            .map(|(id, name)| (id.as_str(), name.as_str()))
    }

    pub fn set(&mut self, id: &str, name: &str) -> Result<(), Error> {
        if !valid_name(name) {
            return Err(Error::BadBoardName(name.to_string()));
        }
        if let Some(owner) = self.id_of(name).filter(|owner| !same(owner, id)) {
            return Err(Error::NameTaken {
                name: name.to_string(),
                id: owner.to_string(),
            });
        }
        self.names.retain(|known, _| !same(known, id));
        self.names.insert(id.to_string(), name.to_string());
        Ok(())
    }

    pub fn text(&self) -> String {
        toml::to_string(self).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), Error> {
        let path = paths::boards_file();
        let failed = |source| Error::WriteFailed {
            path: path.display().to_string(),
            source,
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(failed)?;
        }
        let staged = path.with_extension("toml.new");
        std::fs::write(&staged, self.text()).map_err(failed)?;
        std::fs::rename(&staged, &path).map_err(failed)
    }
}

fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && name.len() <= 64
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Named {
    pub id: String,
    pub name: String,
}

pub fn name_board(board: &str, name: &str) -> Result<Named, Error> {
    let mut names = Names::load()?;
    let id = match names.id_of(board) {
        Some(id) => id.to_string(),
        None if is_path(board) => attached()?
            .into_iter()
            .find(|candidate| candidate.port == board)
            .map_or_else(|| board.to_string(), |candidate| candidate.id),
        None => board.to_string(),
    };
    names.set(&id, name)?;
    names.save()?;
    Ok(Named {
        id,
        name: name.to_string(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attached {
    pub id: String,
    pub port: String,
}

impl Attached {
    pub fn of(port: &Port) -> Attached {
        Attached {
            id: board_id(port),
            port: port.path.clone(),
        }
    }
}

pub fn board_id(port: &Port) -> String {
    BoardId::of(port).0
}

pub fn attached() -> Result<Vec<Attached>, Error> {
    Ok(board::ports(false)?.iter().map(Attached::of).collect())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct BoardTarget {
    pub id: String,
    pub port: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub selected_by: Selection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Selection {
    Flag,
    Name,
    Project,
    Single,
}

pub struct Sources<'a> {
    pub explicit: Option<&'a str>,
    pub project: &'a ProjectConfig,
    pub pinned: Option<&'a str>,
    pub names: &'a Names,
    pub attached: &'a [Attached],
}

pub fn resolve_board(
    project_dir: Option<&Path>,
    explicit: Option<&str>,
) -> Result<BoardTarget, Error> {
    let project = project_dir
        .map(ProjectConfig::load)
        .transpose()?
        .unwrap_or_default();
    let pinned = project_dir.and_then(espflash::pinned_port);
    let names = Names::load()?;
    let attached = attached()?;
    resolve(&Sources {
        explicit,
        project: &project,
        pinned: pinned.as_deref(),
        names: &names,
        attached: &attached,
    })
}

pub fn resolve(sources: &Sources) -> Result<BoardTarget, Error> {
    if let Some(value) = sources.explicit {
        let by = if sources.names.id_of(value).is_some() {
            Selection::Name
        } else {
            Selection::Flag
        };
        return find(value, by, sources);
    }
    if let Some(value) = sources.project.board_id() {
        return find(value, Selection::Project, sources);
    }
    if let Some(port) = sources.pinned {
        return find(port, Selection::Project, sources);
    }
    match sources.attached {
        [one] => Ok(target(&one.id, &one.port, Selection::Single, sources.names)),
        many => Err(Error::PortRequired {
            ports: many
                .iter()
                .map(|candidate| match sources.names.name_of(&candidate.id) {
                    Some(name) => format!("{} ({name})", candidate.port),
                    None => candidate.port.clone(),
                })
                .collect(),
        }),
    }
}

fn find(value: &str, by: Selection, sources: &Sources) -> Result<BoardTarget, Error> {
    let id = sources.names.id_of(value).unwrap_or(value);
    if let Some(candidate) = sources
        .attached
        .iter()
        .find(|candidate| same(&candidate.id, id) || candidate.port == id)
    {
        return Ok(target(&candidate.id, &candidate.port, by, sources.names));
    }
    if is_path(id) {
        return Ok(target(id, id, by, sources.names));
    }
    Err(Error::BoardNotAttached(value.to_string()))
}

fn target(id: &str, port: &str, by: Selection, names: &Names) -> BoardTarget {
    BoardTarget {
        id: id.to_string(),
        port: port.to_string(),
        name: names.name_of(id).map(str::to_string),
        selected_by: by,
    }
}

fn is_path(value: &str) -> bool {
    BoardId::from(value).is_path()
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "AgentAction")]
pub enum Action {
    Flash,
    Erase,
    Reset,
}

impl Action {
    pub fn named(name: &str) -> Option<Action> {
        [Action::Flash, Action::Erase, Action::Reset]
            .into_iter()
            .find(|action| action.as_str() == name)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Action::Flash => "flash",
            Action::Erase => "erase",
            Action::Reset => "reset",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct AgentPolicy {
    pub boards: Vec<String>,
    pub flash: bool,
    pub erase: bool,
}

impl AgentPolicy {
    pub fn load(project_dir: Option<&Path>) -> Result<AgentPolicy, Error> {
        let project = project_dir
            .map(ProjectConfig::load)
            .transpose()?
            .unwrap_or_default();
        Ok(AgentPolicy::new(&project, &Names::load()?))
    }

    pub fn new(project: &ProjectConfig, names: &Names) -> AgentPolicy {
        let agent = project.agent.as_ref();
        let listed = agent
            .and_then(|agent| agent.boards.clone())
            .unwrap_or_else(|| project.board_id().map(str::to_string).into_iter().collect());
        AgentPolicy {
            boards: listed
                .iter()
                .map(|board| names.id_of(board).unwrap_or(board).to_string())
                .collect(),
            flash: agent.is_none_or(|agent| agent.flash),
            erase: agent.is_some_and(|agent| agent.erase),
        }
    }

    pub fn allows(&self, action: Action, board: &str) -> bool {
        let listed = self.boards.iter().any(|known| same(known, board));
        listed
            && match action {
                Action::Flash => self.flash,
                Action::Erase => self.erase,
                Action::Reset => true,
            }
    }

    pub fn check(&self, action: Action, board: &str) -> Result<(), Error> {
        if self.allows(action, board) {
            return Ok(());
        }
        Err(Error::PolicyDenied {
            action: action.as_str(),
            board: board.to_string(),
        })
    }
}

const AGENT_KEYS: [&str; 3] = ["boards", "flash", "erase"];

pub fn set_agent(project_dir: &Path, agent: &AgentConfig) -> Result<ProjectConfig, Error> {
    let path = ProjectConfig::path(project_dir);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            return Err(Error::Config {
                path: path.display().to_string(),
                message: e.to_string(),
            })
        }
    };
    let (edited, config) = edit_agent(&text, &path, agent)?;
    let failed = |source| Error::WriteFailed {
        path: path.display().to_string(),
        source,
    };
    let staged = path.with_extension("toml.new");
    std::fs::write(&staged, edited).map_err(failed)?;
    std::fs::rename(&staged, &path).map_err(failed)?;
    Ok(config)
}

pub fn allow_agent(
    project_dir: &Path,
    action: Action,
    board: &str,
) -> Result<ProjectConfig, Error> {
    let project = ProjectConfig::load(project_dir)?;
    let agent = project
        .agent_config()
        .allowing(&project, &Names::load()?, action, board);
    set_agent(project_dir, &agent)
}

pub fn change_agent(project_dir: &Path, change: &AgentChange) -> Result<ProjectConfig, Error> {
    let project = ProjectConfig::load(project_dir)?;
    set_agent(project_dir, &project.agent_config().changed(change))
}

pub fn agent_board(project_dir: &Path, explicit: Option<&str>) -> Result<String, Error> {
    let project = ProjectConfig::load(project_dir)?;
    let pinned = espflash::pinned_port(project_dir);
    let names = Names::load()?;
    let attached = attached()?;
    policy_board(&Sources {
        explicit,
        project: &project,
        pinned: pinned.as_deref(),
        names: &names,
        attached: &attached,
    })
}

pub fn policy_board(sources: &Sources) -> Result<String, Error> {
    match resolve(sources) {
        Ok(target) => Ok(target.id),
        Err(Error::BoardNotAttached(value)) => {
            Ok(sources.names.id_of(&value).unwrap_or(&value).to_string())
        }
        Err(error) => Err(error),
    }
}

pub fn edit_agent(
    text: &str,
    path: &Path,
    agent: &AgentConfig,
) -> Result<(String, ProjectConfig), Error> {
    let before = ProjectConfig::parse(text, path)?;
    let edited = with_agent(text, agent);
    let not_editable = || Error::PolicyNotEditable {
        path: path.display().to_string(),
    };
    let after = ProjectConfig::parse(&edited, path).map_err(|_| not_editable())?;
    let wanted = ProjectConfig {
        agent: Some(agent.clone()),
        ..before
    };
    if after == wanted {
        Ok((edited, after))
    } else {
        Err(not_editable())
    }
}

fn agent_value(agent: &AgentConfig, key: &str) -> Option<String> {
    match key {
        "boards" => agent.boards.as_ref().map(|boards| {
            toml::Value::Array(boards.iter().cloned().map(toml::Value::String).collect())
                .to_string()
        }),
        "flash" => Some(agent.flash.to_string()),
        "erase" => Some(agent.erase.to_string()),
        _ => None,
    }
}

fn with_agent(text: &str, agent: &AgentConfig) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let Some(header) = lines.iter().position(|line| is_table_header(line, "agent")) else {
        let mut out = text.trim_end().to_string();
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str("[agent]\n");
        for key in AGENT_KEYS {
            if let Some(value) = agent_value(agent, key) {
                out.push_str(key);
                out.push_str(" = ");
                out.push_str(&value);
                out.push('\n');
            }
        }
        return out;
    };
    let end = lines[header + 1..]
        .iter()
        .position(|line| line.trim_start().starts_with('['))
        .map_or(lines.len(), |offset| header + 1 + offset);
    let mut out: Vec<String> = lines[..=header].iter().map(ToString::to_string).collect();
    let mut written = Vec::new();
    let mut insert_at = out.len();
    let mut index = header + 1;
    while index < end {
        let line = lines[index];
        if let Some(key) = key_of(line).filter(|key| AGENT_KEYS.contains(key)) {
            let span = value_lines(&lines[index..end]);
            if let Some(value) = agent_value(agent, key) {
                let indent = &line[..line.len() - line.trim_start().len()];
                let comment = if span == 1 {
                    trailing_comment(line).map_or(String::new(), |comment| format!(" {comment}"))
                } else {
                    String::new()
                };
                out.push(format!("{indent}{key} = {value}{comment}"));
                insert_at = out.len();
            }
            written.push(key);
            index += span;
        } else {
            out.push(line.to_string());
            if !line.trim().is_empty() {
                insert_at = out.len();
            }
            index += 1;
        }
    }
    let missing: Vec<String> = AGENT_KEYS
        .into_iter()
        .filter(|key| !written.contains(key))
        .filter_map(|key| agent_value(agent, key).map(|value| format!("{key} = {value}")))
        .collect();
    out.splice(insert_at..insert_at, missing);
    out.extend(lines[end..].iter().map(ToString::to_string));
    let mut joined = out.join("\n");
    joined.push('\n');
    joined
}

fn is_table_header(line: &str, name: &str) -> bool {
    let line = line.trim();
    let Some(inner) = line
        .strip_prefix('[')
        .filter(|inner| !inner.starts_with('['))
    else {
        return false;
    };
    let Some(close) = inner.find(']') else {
        return false;
    };
    let rest = inner[close + 1..].trim_start();
    inner[..close].trim() == name && (rest.is_empty() || rest.starts_with('#'))
}

fn key_of(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let length = line
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .unwrap_or(line.len());
    let (key, rest) = line.split_at(length);
    (!key.is_empty() && rest.trim_start().starts_with('=')).then_some(key)
}

fn value_lines(lines: &[&str]) -> usize {
    let mut depth = 0usize;
    for (index, line) in lines.iter().enumerate() {
        let value = if index == 0 {
            line.split_once('=').map_or("", |(_, value)| value)
        } else {
            line
        };
        for (_, c) in code_chars(value) {
            match c {
                '[' => depth += 1,
                ']' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        if depth == 0 {
            return index + 1;
        }
    }
    lines.len().max(1)
}

fn trailing_comment(line: &str) -> Option<&str> {
    let (_, value) = line.split_once('=')?;
    let start = line.len() - value.len();
    let mut chars = code_chars(value);
    chars
        .find(|(_, c)| *c == '#')
        .map(|(offset, _)| &line[start + offset..])
}

fn code_chars(text: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut comment = false;
    text.char_indices().filter(move |(_, c)| {
        if comment {
            return false;
        }
        match quote {
            Some(open) => {
                if escaped {
                    escaped = false;
                } else if *c == '\\' && open == '"' {
                    escaped = true;
                } else if *c == open {
                    quote = None;
                }
                false
            }
            None => match c {
                '"' | '\'' => {
                    quote = Some(*c);
                    false
                }
                '#' => {
                    comment = true;
                    true
                }
                _ => true,
            },
        }
    })
}

fn read<T: DeserializeOwned + Default>(path: &Path) -> Result<T, Error> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text, path),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(Error::Config {
            path: path.display().to_string(),
            message: e.to_string(),
        }),
    }
}

fn parse<T: DeserializeOwned>(text: &str, path: &Path) -> Result<T, Error> {
    toml::from_str(text).map_err(|e| {
        let message = e.message().trim_end().to_string();
        Error::Config {
            path: path.display().to_string(),
            message: match e.span() {
                Some(span) => {
                    let line = text[..span.start.min(text.len())].matches('\n').count() + 1;
                    format!("line {line}: {message}")
                }
                None => message,
            },
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const C6: &str = "58:8C:81:53:AD:2C";

    fn project(text: &str) -> ProjectConfig {
        ProjectConfig::parse(text, Path::new("espx.toml")).unwrap()
    }

    fn names(text: &str) -> Names {
        Names::parse(text, Path::new("boards.toml")).unwrap()
    }

    fn board(id: &str, port: &str) -> Attached {
        Attached {
            id: id.to_string(),
            port: port.to_string(),
        }
    }

    #[test]
    fn the_roadmap_example_parses() {
        let config = project(
            "[board]\n\
             id = \"58:8C:81:53:AD:2C\"\n\
             baud = 460800\n\
             \n\
             [agent]\n\
             boards = [\"58:8C:81:53:AD:2C\"]\n\
             erase = false\n\
             flash = true\n",
        );
        assert_eq!(config.board_id(), Some(C6));
        assert_eq!(config.baud(), Some(460_800));
        let agent = config.agent.unwrap();
        assert_eq!(agent.boards, Some(vec![C6.to_string()]));
        assert!(agent.flash && !agent.erase);
        assert_eq!(project(""), ProjectConfig::default());
    }

    #[test]
    fn unknown_keys_are_errors_naming_the_key() {
        for (text, key, line) in [
            ("[board]\nid = \"x\"\nport = \"/dev/x\"\n", "port", 3),
            ("[boards]\nid = \"x\"\n", "boards", 1),
            ("[agent]\nreset = true\n", "reset", 2),
        ] {
            let error = ProjectConfig::parse(text, Path::new("/p/espx.toml")).unwrap_err();
            let message = error.to_string();
            assert!(matches!(error, Error::Config { .. }), "{message}");
            assert!(message.contains(&format!("`{key}`")), "{message}");
            assert!(
                message.starts_with(&format!("/p/espx.toml: line {line}: ")),
                "{message}"
            );
        }
        let error = Names::parse("[name]\n", Path::new("boards.toml")).unwrap_err();
        assert!(error.to_string().contains("`name`"));
        assert!(
            ProjectConfig::parse("[board]\nbaud = \"fast\"\n", Path::new("espx.toml")).is_err()
        );
    }

    #[test]
    fn a_missing_file_is_the_defaults() {
        let dir = std::env::temp_dir().join(format!("espx-config-{}", std::process::id()));
        assert_eq!(ProjectConfig::load(&dir).unwrap(), ProjectConfig::default());
    }

    fn policy(boards: Option<&[&str]>, flash: bool, erase: bool) -> AgentConfig {
        AgentConfig {
            boards: boards.map(|boards| boards.iter().map(ToString::to_string).collect()),
            erase,
            flash,
        }
    }

    #[test]
    fn allowing_a_denied_call_adds_the_board_and_turns_the_action_on() {
        let bound = ProjectConfig::bound_to(C6);
        let none = Names::default();
        let other = "AA:BB";
        let agent = AgentConfig::default().allowing(&bound, &none, Action::Flash, other);
        assert_eq!(agent, policy(Some(&[C6, other]), true, false));
        let agent = AgentConfig::default().allowing(&bound, &none, Action::Erase, C6);
        assert_eq!(agent, policy(None, true, true));
        let closed = policy(Some(&[]), false, false);
        let agent = closed.allowing(&ProjectConfig::default(), &none, Action::Flash, other);
        assert_eq!(agent, policy(Some(&[other]), true, false));
        let named = names("[names]\n\"58:8c:81:53:ad:2c\" = \"bench\"\n");
        let listed = policy(Some(&["bench"]), true, false);
        let agent = listed.allowing(&ProjectConfig::default(), &named, Action::Reset, C6);
        assert_eq!(agent, listed);
        assert_eq!(Action::named("erase"), Some(Action::Erase));
        assert_eq!(Action::named("monitor"), None);
    }

    fn edited(text: &str, agent: &AgentConfig) -> String {
        edit_agent(text, Path::new("espx.toml"), agent).unwrap().0
    }

    #[test]
    fn an_agent_section_is_added_after_the_rest() {
        let text = "# bound by espx new\n[board]\nid = \"58:8C:81:53:AD:2C\" # the C6\n";
        assert_eq!(
            edited(text, &policy(Some(&["bench"]), true, false)),
            "# bound by espx new\n[board]\nid = \"58:8C:81:53:AD:2C\" # the C6\n\n[agent]\nboards = [\"bench\"]\nflash = true\nerase = false\n"
        );
        assert_eq!(
            edited("", &policy(None, false, true)),
            "[agent]\nflash = false\nerase = true\n"
        );
    }

    #[test]
    fn agent_keys_are_replaced_in_place_and_comments_kept() {
        let text = "[agent] # who may touch the board\n# the bench board only\nboards = [\n  \"bench\", # left\n  \"desk\",\n]\n  flash = true   # builds are fine\n\n[board]\nid = \"bench\"\n";
        assert_eq!(
            edited(text, &policy(Some(&["desk"]), false, true)),
            "[agent] # who may touch the board\n# the bench board only\nboards = [\"desk\"]\n  flash = false # builds are fine\nerase = true\n\n[board]\nid = \"bench\"\n"
        );
    }

    #[test]
    fn no_board_list_removes_the_line_so_the_binding_applies() {
        let text = "[agent]\nboards = [\"bench\"]\nerase = true\n";
        assert_eq!(
            edited(text, &policy(None, true, false)),
            "[agent]\nerase = false\nflash = true\n"
        );
    }

    #[test]
    fn an_inline_agent_table_is_not_edited() {
        let text = "agent = { flash = false }\n";
        let error = edit_agent(text, Path::new("espx.toml"), &policy(None, true, false));
        assert!(matches!(error, Err(Error::PolicyNotEditable { .. })));
    }

    #[test]
    fn a_hash_inside_a_string_is_not_a_comment() {
        assert_eq!(
            trailing_comment("boards = [\"a#b\"] # note"),
            Some("# note")
        );
        assert_eq!(trailing_comment("boards = [\"a#b\"]"), None);
        assert_eq!(
            value_lines(&["boards = [\"]\", # [", "\"x\"]", "flash = true"]),
            2
        );
    }

    #[test]
    fn a_bound_project_writes_only_the_board_section() {
        let text = ProjectConfig::bound_to(C6).text();
        assert_eq!(text, "[board]\nid = \"58:8C:81:53:AD:2C\"\n");
        assert_eq!(project(&text).board_id(), Some(C6));
    }

    #[test]
    fn names_round_trip_and_stay_unique() {
        let mut names = Names::default();
        names.set(C6, "bench").unwrap();
        names.set("/dev/cu.usbserial-1", "uart").unwrap();
        let text = names.text();
        assert!(text.starts_with("[names]\n"), "{text}");
        let names = Names::parse(&text, Path::new("boards.toml")).unwrap();
        assert_eq!(names.name_of(C6), Some("bench"));
        assert_eq!(names.name_of(&C6.to_lowercase()), Some("bench"));
        assert_eq!(names.id_of("uart"), Some("/dev/cu.usbserial-1"));

        let mut names = names;
        assert!(matches!(
            names.set("/dev/cu.other", "bench"),
            Err(Error::NameTaken { id, .. }) if id == C6
        ));
        names.set(&C6.to_lowercase(), "lab").unwrap();
        assert_eq!(names.iter().count(), 2);
        assert_eq!(names.id_of("bench"), None);
        assert_eq!(names.name_of(C6), Some("lab"));
        for bad in ["", "-x", "a b", "a/b", "ä"] {
            assert!(
                matches!(names.set(C6, bad), Err(Error::BadBoardName(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_ports_board_id_is_its_serial_number_else_its_path() {
        let mut usb = crate::espflash::Usb::ids(0x303A, 0x1001);
        usb.serial_number = Some(C6.to_string());
        let native = Port {
            path: "/dev/cu.usbmodem2101".to_string(),
            usb: Some(usb),
            description: String::new(),
            board_id: None,
            warning: None,
        };
        assert_eq!(board_id(&native), C6);
        assert_eq!(Attached::of(&native).port, "/dev/cu.usbmodem2101");
        let bare = Port {
            usb: None,
            ..native
        };
        assert_eq!(board_id(&bare), "/dev/cu.usbmodem2101");
    }

    #[test]
    fn a_flag_wins_over_everything() {
        let config = project("[board]\nid = \"58:8C:81:53:AD:2C\"\n");
        let names = names("[names]\n\"58:8C:81:53:AD:2C\" = \"bench\"\n");
        let attached = [
            board(C6, "/dev/cu.usbmodem2101"),
            board("AA:BB", "/dev/cu.usbmodem1"),
        ];
        let sources = |explicit| Sources {
            explicit,
            project: &config,
            pinned: Some("/dev/cu.usbmodem1"),
            names: &names,
            attached: &attached,
        };
        let by_port = resolve(&sources(Some("/dev/cu.usbmodem1"))).unwrap();
        assert_eq!(by_port.id, "AA:BB");
        assert_eq!(by_port.selected_by, Selection::Flag);
        let by_id = resolve(&sources(Some("aa:bb"))).unwrap();
        assert_eq!(by_id.port, "/dev/cu.usbmodem1");
        let by_name = resolve(&sources(Some("bench"))).unwrap();
        assert_eq!(
            by_name,
            BoardTarget {
                id: C6.to_string(),
                port: "/dev/cu.usbmodem2101".to_string(),
                name: Some("bench".to_string()),
                selected_by: Selection::Name,
            }
        );
        let unlisted = resolve(&sources(Some("/dev/ttyS0"))).unwrap();
        assert_eq!(
            (unlisted.id.as_str(), unlisted.port.as_str()),
            ("/dev/ttyS0", "/dev/ttyS0")
        );
        assert!(matches!(
            resolve(&sources(Some("gone"))),
            Err(Error::BoardNotAttached(board)) if board == "gone"
        ));
    }

    #[test]
    fn the_project_binding_comes_before_the_single_board() {
        let names = names("[names]\n\"58:8C:81:53:AD:2C\" = \"bench\"\n");
        let attached = [board(C6, "/dev/cu.usbmodem2101")];
        let resolve_with = |config: &ProjectConfig, pinned, attached: &[Attached]| {
            resolve(&Sources {
                explicit: None,
                project: config,
                pinned,
                names: &names,
                attached,
            })
        };
        let bound = project("[board]\nid = \"bench\"\n");
        let target = resolve_with(&bound, Some("/dev/cu.other"), &attached).unwrap();
        assert_eq!(target.id, C6);
        assert_eq!(target.selected_by, Selection::Project);
        assert!(matches!(
            resolve_with(&bound, None, &[]),
            Err(Error::BoardNotAttached(board)) if board == "bench"
        ));

        let unbound = ProjectConfig::default();
        let pinned = resolve_with(&unbound, Some("/dev/cu.usbmodem2101"), &attached).unwrap();
        assert_eq!(
            (pinned.id.as_str(), pinned.selected_by),
            (C6, Selection::Project)
        );

        let single = resolve_with(&unbound, None, &attached).unwrap();
        assert_eq!(single.selected_by, Selection::Single);
        assert_eq!(single.name.as_deref(), Some("bench"));

        let two = [board(C6, "/dev/cu.a"), board("B", "/dev/cu.b")];
        assert!(matches!(
            resolve_with(&unbound, None, &two),
            Err(Error::PortRequired { ports }) if ports == ["/dev/cu.a (bench)", "/dev/cu.b"]
        ));
        assert!(matches!(
            resolve_with(&unbound, None, &[]),
            Err(Error::PortRequired { ports }) if ports.is_empty()
        ));
    }

    #[test]
    fn the_policy_allows_only_listed_boards_and_actions() {
        let names = names("[names]\n\"58:8C:81:53:AD:2C\" = \"bench\"\n");
        let policy = |text: &str| AgentPolicy::new(&project(text), &names);

        let nothing = policy("");
        assert!(!nothing.allows(Action::Flash, C6));
        let denied = nothing.check(Action::Erase, C6).unwrap_err();
        assert!(matches!(
            denied,
            Error::PolicyDenied {
                action: "erase",
                ..
            }
        ));
        assert_eq!(denied.code(), crate::error::ErrorCode::PolicyDenied);
        assert!(denied.to_string().contains("erase = true"), "{denied}");
        assert!(!Error::PolicyDenied {
            action: "reset",
            board: C6.to_string()
        }
        .to_string()
        .contains("reset ="));

        let bound = policy("[board]\nid = \"58:8C:81:53:AD:2C\"\n");
        assert!(bound.allows(Action::Flash, C6));
        assert!(bound.allows(Action::Reset, &C6.to_lowercase()));
        assert!(!bound.allows(Action::Erase, C6));
        assert!(!bound.allows(Action::Flash, "/dev/cu.other"));

        let none = policy("[board]\nid = \"58:8C:81:53:AD:2C\"\n[agent]\nboards = []\n");
        assert!(!none.allows(Action::Flash, C6));
        assert!(!none.allows(Action::Reset, C6));

        let by_name = policy("[agent]\nboards = [\"bench\"]\nerase = true\nflash = false\n");
        assert_eq!(by_name.boards, [C6]);
        assert!(by_name.check(Action::Erase, C6).is_ok());
        assert!(by_name.check(Action::Flash, C6).is_err());
        assert!(by_name.check(Action::Reset, C6).is_ok());
    }

    #[test]
    fn a_change_keeps_what_it_does_not_name() {
        let agent = AgentConfig {
            boards: Some(vec!["bench".into()]),
            erase: true,
            flash: true,
        };
        let keep = AgentChange {
            boards: BoardsChange::Keep,
            flash: None,
            erase: None,
        };
        assert_eq!(agent.changed(&keep), agent);
        let off = AgentChange {
            flash: Some(false),
            ..keep.clone()
        };
        assert_eq!(
            agent.changed(&off),
            AgentConfig {
                flash: false,
                ..agent.clone()
            }
        );
        let bound = AgentChange {
            boards: BoardsChange::Bound,
            ..keep.clone()
        };
        assert_eq!(agent.changed(&bound).boards, None);
        let none = AgentChange {
            boards: BoardsChange::Listed(Vec::new()),
            ..keep
        };
        assert_eq!(agent.changed(&none).boards, Some(Vec::new()));
        assert!(AgentConfig::default().changed(&none).flash);
    }

    #[test]
    fn the_board_a_policy_names_need_not_be_plugged_in() {
        let names = names("[names]\n\"58:8C:81:53:AD:2C\" = \"bench\"\n");
        let bound = project("[board]\nid = \"58:8C:81:53:AD:2C\"\n");
        let empty = ProjectConfig::default();
        let attached = [board("AA:BB", "/dev/cu.usbmodem1")];
        let sources = |explicit, project, attached| Sources {
            explicit,
            project,
            pinned: None,
            names: &names,
            attached,
        };
        assert_eq!(
            policy_board(&sources(Some("bench"), &empty, &[])).unwrap(),
            C6
        );
        assert_eq!(policy_board(&sources(None, &bound, &[])).unwrap(), C6);
        assert_eq!(
            policy_board(&sources(Some("/dev/cu.usbmodem1"), &empty, &attached)).unwrap(),
            "AA:BB"
        );
        assert_eq!(
            policy_board(&sources(None, &empty, &attached)).unwrap(),
            "AA:BB"
        );
        assert!(matches!(
            policy_board(&sources(None, &empty, &[])),
            Err(Error::PortRequired { .. })
        ));
    }
}
