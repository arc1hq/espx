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
    value.starts_with('/')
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
}
