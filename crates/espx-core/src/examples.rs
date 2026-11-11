use crate::cargo::{toml_string, Project};
use crate::{chips, deps, fetch, paths, Error};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

pub struct Cache {
    pub tag: String,
    pub url: String,
    pub dir: PathBuf,
}

impl Cache {
    pub fn is_complete(&self) -> bool {
        self.dir.join(".complete").is_file()
    }
}

pub fn cache(project: &Project) -> Result<Cache, Error> {
    let hal = deps::hal(project)?;
    if !hal
        .version
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
    {
        return Err(Error::Examples(
            "invalid esp-hal version in Cargo.lock".into(),
        ));
    }
    let tag = format!("esp-hal-v{}", hal.version);
    Ok(Cache {
        url: format!("https://github.com/esp-rs/esp-hal/archive/refs/tags/{tag}.tar.gz"),
        dir: paths::home().join("cache").join(&tag),
        tag,
    })
}

pub fn read(project: &Project, name: Option<&str>) -> Result<String, Error> {
    let cache = cache(project)?;
    let root = fetch::source_archive(&cache.url, &cache.dir)?;
    render(&root, project.chip.map(|chip| chip.id), name)
}

pub fn cached(project: &Project) -> Option<Vec<String>> {
    let cache = cache(project).ok().filter(Cache::is_complete)?;
    let list = render(&cache.dir, project.chip.map(|chip| chip.id), None).ok()?;
    Some(list.lines().map(str::to_string).collect())
}

fn collect(
    root: &Path,
    dir: &Path,
    chip: Option<&str>,
    files: &mut Vec<PathBuf>,
) -> Result<(), Error> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() {
            collect(root, &path, chip, files)?;
        } else if kind.is_file()
            && path.extension().is_some_and(|ext| ext == "rs")
            && path.file_name().is_some_and(|name| name != "build.rs")
        {
            let source = std::fs::read_to_string(&path)?;
            let manifest = path
                .ancestors()
                .skip(1)
                .take_while(|dir| dir.starts_with(root))
                .map(|dir| dir.join("Cargo.toml"))
                .find(|file| file.is_file())
                .map(std::fs::read_to_string)
                .transpose()?
                .unwrap_or_default();
            if chip.is_none_or(|chip| supports(&source, &manifest, chip)) {
                files.push(path);
            }
        }
    }
    Ok(())
}

fn supports(source: &str, manifest: &str, chip: &str) -> bool {
    for line in source.lines() {
        if let Some(chips) = line.trim().strip_prefix("//% CHIPS:") {
            if !chips
                .split(|c: char| c.is_whitespace() || c == ',')
                .any(|id| id == chip)
            {
                return false;
            }
        }
    }
    let marked = chips::CHIPS
        .iter()
        .any(|chip| toml_string(manifest, "features", chip.id).is_some());
    !marked || toml_string(manifest, "features", chip).is_some()
}

fn render(root: &Path, chip: Option<&str>, name: Option<&str>) -> Result<String, Error> {
    let mut files = Vec::new();
    collect(root, &root.join("examples"), chip, &mut files)?;
    files.sort();
    if let Some(name) = name {
        let matches: Vec<_> = files
            .iter()
            .filter(|path| {
                let relative = path.strip_prefix(root).unwrap_or(path).to_string_lossy();
                relative == name
                    || relative.strip_prefix("examples/") == Some(name)
                    || path.file_stem().is_some_and(|stem| stem == name)
                    || (path.ends_with("src/main.rs")
                        && path
                            .parent()
                            .and_then(Path::parent)
                            .and_then(Path::file_name)
                            .is_some_and(|dir| dir == name))
            })
            .collect();
        return match matches.as_slice() {
            [path] => Ok(std::fs::read_to_string(path)?),
            [] => Err(Error::Examples(format!(
                "no example '{name}' for this chip; run `espx examples` to list paths"
            ))),
            _ => Err(Error::Examples(format!(
                "example '{name}' is ambiguous; use a full path from `espx examples`"
            ))),
        };
    }
    if files.is_empty() {
        return Err(Error::Examples(
            "the resolved tag has no matching examples".into(),
        ));
    }
    Ok(files.iter().fold(String::new(), |mut text, path| {
        let _ = writeln!(
            text,
            "{}",
            path.strip_prefix(root).unwrap_or(path).display()
        );
        text
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chip_markers_and_new_manifest_features_filter_examples() {
        assert!(supports("//% CHIPS: esp32c6 esp32s3", "", "esp32c6"));
        assert!(!supports("//% CHIPS: esp32s3", "", "esp32c6"));
        assert!(!supports("", "[features]\nesp32s3 = [\n]\n", "esp32c6"));
        assert!(supports("", "[features]\nesp32c6 = []\n", "esp32c6"));
    }
    #[test]
    fn listing_and_selection_use_only_filtered_source_paths() {
        let root = std::env::temp_dir().join(format!("espx-examples-test-{}", std::process::id()));
        let dir = root.join("examples/peripheral/hello/src");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(
            dir.parent().unwrap().join("Cargo.toml"),
            "[features]\nesp32c6 = []\n",
        )
        .unwrap();
        assert_eq!(
            render(&root, Some("esp32c6"), None).unwrap(),
            "examples/peripheral/hello/src/main.rs\n"
        );
        assert_eq!(
            render(&root, Some("esp32c6"), Some("hello")).unwrap(),
            "fn main() {}\n"
        );
        assert!(render(&root, Some("esp32s3"), Some("hello")).is_err());
        assert!(render(&root, None, Some("../../Cargo.toml")).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
