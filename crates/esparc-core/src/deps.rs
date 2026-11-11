use crate::cargo::{toml_string, Project};
use crate::Error;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const API_CRATES: &[&str] = &[
    "esp-hal",
    "esp-radio",
    "esp-rtos",
    "esp-println",
    "esp-backtrace",
    "esp-alloc",
    "embassy-executor",
    "defmt",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub struct Dependency {
    pub name: String,
    pub version: String,
    pub source: Option<String>,
}

pub fn parse(lock: &str) -> Vec<Dependency> {
    let mut result = Vec::new();
    let mut package = String::new();
    for line in lock.lines().chain(std::iter::once("[[package]]")) {
        if line.split('#').next().unwrap_or("").trim() == "[[package]]" {
            if let (Some(name), Some(version)) = (
                toml_string(&package, "package", "name"),
                toml_string(&package, "package", "version"),
            ) {
                if API_CRATES.contains(&name.as_str()) {
                    result.push(Dependency {
                        name,
                        version,
                        source: toml_string(&package, "package", "source"),
                    });
                }
            }
            package.clear();
        }
        package.push_str(line);
        package.push('\n');
    }
    result.sort_by(|a, b| (&a.name, &a.version, &a.source).cmp(&(&b.name, &b.version, &b.source)));
    result
}

pub fn read(project: &Project) -> Result<Vec<Dependency>, Error> {
    let path = project
        .dir
        .ancestors()
        .map(|dir| dir.join("Cargo.lock"))
        .find(|path| path.is_file())
        .ok_or_else(|| Error::Dependencies("no Cargo.lock; run `esparc build` first".into()))?;
    Ok(parse(&std::fs::read_to_string(path)?))
}

pub fn hal(project: &Project) -> Result<Dependency, Error> {
    let deps = read(project)?;
    let mut versions = deps.into_iter().filter(|dep| dep.name == "esp-hal");
    let dep = versions.next().ok_or_else(|| {
        Error::Dependencies("Cargo.lock has no esp-hal; build an esp-hal project first".into())
    })?;
    if versions.next().is_some() {
        return Err(Error::Dependencies("Cargo.lock contains multiple esp-hal versions; use a lockfile with one resolved esp-hal version".into()));
    }
    if !dep.source.as_deref().is_some_and(|source| {
        source == "registry+https://github.com/rust-lang/crates.io-index"
            || source == "sparse+https://index.crates.io/"
    }) {
        return Err(Error::Dependencies("esp-hal is a git, path or alternate-registry dependency; a release tag cannot represent its exact source".into()));
    }
    Ok(dep)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn git_source_keeps_its_revision() {
        let deps = parse("[[package]]\nname = 'esp-hal'\nversion = '1.1.0'\nsource = 'git+https://github.com/esp-rs/esp-hal#abcd' # comment\n");
        assert_eq!(
            deps[0].source.as_deref(),
            Some("git+https://github.com/esp-rs/esp-hal#abcd")
        );
    }

    #[test]
    fn grounding_refuses_missing_ambiguous_or_unreleased_dependencies() {
        let root = std::env::temp_dir().join(format!("esparc-deps-test-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = 'test'\n").unwrap();
        let project = Project::open(&root).unwrap();
        assert!(read(&project).is_err());
        let package = "[[package]]\nname = 'esp-hal'\nversion = '1.1.0'\n";
        std::fs::write(root.join("Cargo.lock"), package).unwrap();
        assert!(hal(&project).is_err());
        let released =
            format!("{package}source = 'registry+https://github.com/rust-lang/crates.io-index'\n");
        std::fs::write(root.join("Cargo.lock"), &released).unwrap();
        assert_eq!(hal(&project).unwrap().version, "1.1.0");
        std::fs::write(root.join("Cargo.lock"), format!("{released}{package}")).unwrap();
        assert!(hal(&project).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn repeated_packages_keep_versions_and_ignore_other_tables() {
        let deps = parse("version = 4\n[[package]]\nname = \"esp-hal\"\nversion = \"1.0.0\"\nsource = \"registry+test\"\n[[package]] # next\nname = 'defmt'\nversion = '0.3.10'\n[[package]]\nname = 'defmt'\nversion = '1.0.1'\n[[package]]\nname = 'unrelated'\nversion = '2'\n");
        assert_eq!(
            deps.iter().map(|d| d.version.as_str()).collect::<Vec<_>>(),
            ["0.3.10", "1.0.1", "1.0.0"]
        );
        assert_eq!(deps[2].source.as_deref(), Some("registry+test"));
    }
}
