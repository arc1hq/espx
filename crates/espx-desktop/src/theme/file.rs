use super::{color, Appearance, Problem, Theme};
use gpui::Hsla;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use toml::{Table, Value};

const COLOUR: &str = "expected a colour such as \"#3b6fd8\" or \"#3b6fd880\"";

pub fn load(folder: &Path) -> (Vec<(PathBuf, Theme)>, Vec<Problem>) {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return (Vec::new(), Vec::new()),
        Err(error) => {
            return (
                Vec::new(),
                vec![Problem::Unreadable {
                    path: folder.to_path_buf(),
                    error: error.to_string(),
                }],
            )
        }
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "toml")
        })
        .collect();
    files.sort();
    let mut themes = Vec::new();
    let mut problems = Vec::new();
    for path in files {
        match fs::read_to_string(&path) {
            Ok(text) => {
                let (found, found_problems) = parse(&path, &text);
                themes.extend(found.into_iter().map(|theme| (path.clone(), theme)));
                problems.extend(found_problems);
            }
            Err(error) => problems.push(Problem::Unreadable {
                path,
                error: error.to_string(),
            }),
        }
    }
    (themes, problems)
}

pub fn parse(path: &Path, text: &str) -> (Vec<Theme>, Vec<Problem>) {
    let file = match text.parse::<Table>() {
        Ok(file) => file,
        Err(error) => {
            return (
                Vec::new(),
                vec![Problem::Syntax {
                    path: path.to_path_buf(),
                    error: first_line(&error.to_string()),
                }],
            )
        }
    };
    let mut problems = Vec::new();
    let mut name = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut variants = Vec::new();
    for (key, value) in &file {
        let appearance = match key.as_str() {
            "name" => {
                match value.as_str().map(str::trim) {
                    Some(given) if !given.is_empty() => name = given.to_string(),
                    Some(_) | None => {
                        problems.push(invalid(path, key, "expected a name in quotes"));
                    }
                }
                continue;
            }
            "light" => Appearance::Light,
            "dark" => Appearance::Dark,
            _ => {
                problems.push(Problem::UnknownKey {
                    path: path.to_path_buf(),
                    key: key.clone(),
                });
                continue;
            }
        };
        match value {
            Value::Table(tokens) => variants.push((appearance, tokens)),
            _ => problems.push(invalid(path, key, "expected a table of colours")),
        }
    }
    variants.sort_by_key(|(appearance, _)| *appearance == Appearance::Dark);
    if variants.is_empty() {
        problems.push(Problem::Empty {
            path: path.to_path_buf(),
        });
    }
    let themes = variants
        .into_iter()
        .map(|(appearance, tokens)| {
            let mut theme = Theme::stone(appearance);
            theme.name = name.clone().into();
            for (key, value) in tokens {
                let section = format!("{}.{key}", appearance.word());
                let Some(slot) = theme.token_mut(key) else {
                    problems.push(Problem::UnknownKey {
                        path: path.to_path_buf(),
                        key: section,
                    });
                    continue;
                };
                match value.as_str().and_then(parse_colour) {
                    Some(parsed) => *slot = parsed,
                    None => problems.push(invalid(path, &section, COLOUR)),
                }
            }
            theme
        })
        .collect();
    (themes, problems)
}

fn invalid(path: &Path, key: &str, message: &str) -> Problem {
    Problem::InvalidValue {
        path: path.to_path_buf(),
        key: key.to_string(),
        message: message.to_string(),
    }
}

pub fn parse_colour(text: &str) -> Option<Hsla> {
    let digits = text.trim().strip_prefix('#')?;
    if !digits.chars().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(color(value << 8 | 0xff)),
        8 => Some(color(value)),
        _ => None,
    }
}

fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or(text)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path() -> PathBuf {
        PathBuf::from("/home/me/.espx/themes/harbour.toml")
    }

    #[test]
    fn a_family_sets_its_tokens_and_falls_back_to_stone() {
        let (themes, problems) = parse(
            &path(),
            "name = \"Harbour\"\n\n[light]\nbackground = \"#f4f2ee\"\ntext_accent = \"#3b6fd8\"\n\n[dark]\nerror = \"#ff6b6b80\"\n",
        );
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(themes.len(), 2);
        let light = &themes[0];
        assert_eq!(
            (light.name.as_ref(), light.appearance),
            ("Harbour", Appearance::Light)
        );
        assert_eq!(light.colors.background, color(0xf4f2_eeff));
        assert_eq!(light.colors.text_accent, color(0x3b6f_d8ff));
        assert_eq!(
            light.colors.text,
            Theme::stone(Appearance::Light).colors.text
        );
        let dark = &themes[1];
        assert_eq!(dark.appearance, Appearance::Dark);
        assert_eq!(dark.status.error, color(0xff6b_6b80));
        assert_eq!(dark.colors, Theme::stone(Appearance::Dark).colors);
    }

    #[test]
    fn the_name_defaults_to_the_file_name() {
        let (themes, problems) = parse(&path(), "[dark]\n");
        assert!(problems.is_empty());
        assert_eq!(themes[0].name.as_ref(), "harbour");
    }

    #[test]
    fn mistakes_are_problems_and_the_rest_still_applies() {
        let (themes, problems) = parse(
            &path(),
            "name = 3\ncolour = \"blue\"\n\n[light]\nbackgroud = \"#ffffff\"\ntext = \"blue\"\nsurface = \"#fafafa\"\n",
        );
        assert_eq!(themes.len(), 1);
        assert_eq!(themes[0].name.as_ref(), "harbour");
        assert_eq!(themes[0].colors.surface, color(0xfafa_faff));
        assert_eq!(
            themes[0].colors.text,
            Theme::stone(Appearance::Light).colors.text
        );
        let keys: Vec<String> = problems
            .iter()
            .map(|problem| match problem {
                Problem::UnknownKey { key, .. } | Problem::InvalidValue { key, .. } => key.clone(),
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert_eq!(keys, ["colour", "name", "light.backgroud", "light.text"]);
        assert!(problems[3]
            .to_string()
            .contains("light.text in the theme file harbour.toml"));
    }

    #[test]
    fn a_file_that_is_not_toml_or_has_no_theme_adds_nothing() {
        let (themes, problems) = parse(&path(), "[light\n");
        assert!(themes.is_empty());
        assert!(matches!(problems.as_slice(), [Problem::Syntax { .. }]));
        let (themes, problems) = parse(&path(), "name = \"Harbour\"\n");
        assert!(themes.is_empty());
        assert!(matches!(problems.as_slice(), [Problem::Empty { .. }]));
    }

    #[test]
    fn colours_are_six_or_eight_hex_digits() {
        assert_eq!(parse_colour("#1f6feb"), Some(color(0x1f6f_ebff)));
        assert_eq!(parse_colour(" #1F6FEB80 "), Some(color(0x1f6f_eb80)));
        assert_eq!(parse_colour("1f6feb"), None);
        assert_eq!(parse_colour("#1f6"), None);
        assert_eq!(parse_colour("#+1f6feb"), None);
        assert_eq!(parse_colour("blue"), None);
    }

    #[test]
    fn a_folder_is_read_in_file_name_order_and_a_missing_one_is_empty() {
        let folder =
            std::env::temp_dir().join(format!("espx-desktop-themes-{}", std::process::id()));
        fs::remove_dir_all(&folder).ok();
        assert_eq!(load(&folder), (Vec::new(), Vec::new()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("b.toml"), "[dark]\n").unwrap();
        fs::write(folder.join("a.toml"), "[light]\n").unwrap();
        fs::write(folder.join("notes.txt"), "not a theme").unwrap();
        let (themes, problems) = load(&folder);
        assert!(problems.is_empty());
        let names: Vec<&str> = themes
            .iter()
            .map(|(_, theme)| theme.name.as_ref())
            .collect();
        assert_eq!(names, ["a", "b"]);
        fs::remove_dir_all(&folder).ok();
    }
}
