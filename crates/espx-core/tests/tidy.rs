#![expect(clippy::panic)]

use std::fs;
use std::path::{Path, PathBuf};

const DEPENDENCIES: &[&str] = &[
    "addr2line",
    "clap",
    "colored",
    "defmt-decoder",
    "dirs",
    "espx-core",
    "espx-mcp",
    "gpui",
    "gpui_platform",
    "jiff",
    "minisign-verify",
    "object",
    "regex-lite",
    "rmcp",
    "schemars",
    "serde",
    "serde_json",
    "serialport",
    "sha2",
    "thiserror",
    "tokio",
    "toml",
];

const ASYNC: &[&str] = &["tokio", "rmcp"];

const ASYNC_CRATE: &str = "espx-mcp";

const UI: &[&str] = &["gpui", "gpui_platform"];

const UI_CRATE: &str = "espx-desktop";

const FLAG_OWNERS: &[(&str, &str)] = &[
    ("crates/espx-core/src/cargo.rs", "cargo and cargo espflash"),
    ("crates/espx-core/src/espflash.rs", "espflash"),
    ("crates/espx-core/src/rustup.rs", "rustup"),
    ("crates/espx-core/src/tools.rs", "esp-generate and espup"),
    ("crates/espx-core/src/fetch.rs", "curl and tar"),
    ("crates/espx-core/src/update.rs", "espx's own update child"),
    ("crates/espx-core/src/clients.rs", "claude and codex"),
    ("crates/espx-core/src/bundle.rs", "ditto, codesign and open"),
];

const CLAP_FILE: &str = "crates/espx-cli/src/cli.rs";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn relative(path: &Path) -> String {
    path.strip_prefix(root())
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
}

fn crates() -> Vec<PathBuf> {
    let mut dirs: Vec<_> = fs::read_dir(root().join("crates"))
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.join("Cargo.toml").is_file())
        .collect();
    dirs.sort();
    dirs
}

fn workspace_sources() -> Vec<PathBuf> {
    let mut files = Vec::new();
    for dir in crates() {
        rust_files(&dir.join("src"), &mut files);
        rust_files(&dir.join("tests"), &mut files);
        rust_files(&dir.join("examples"), &mut files);
    }
    files
}

#[derive(Debug, PartialEq)]
enum Token {
    Comment(String),
    Str(String),
}

struct Lexer {
    chars: Vec<char>,
    i: usize,
    line: usize,
    tokens: Vec<(usize, Token)>,
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Lexer {
    fn at(&self, offset: usize) -> char {
        self.chars.get(self.i + offset).copied().unwrap_or('\0')
    }

    fn done(&self) -> bool {
        self.i >= self.chars.len()
    }

    fn advance(&mut self) {
        if self.at(0) == '\n' {
            self.line += 1;
        }
        self.i += 1;
    }

    fn text(&self, begin: usize) -> String {
        self.chars[begin..self.i.min(self.chars.len())]
            .iter()
            .collect()
    }

    fn line_comment(&mut self) {
        let (start, begin) = (self.line, self.i);
        while !self.done() && self.at(0) != '\n' {
            self.advance();
        }
        self.tokens.push((start, Token::Comment(self.text(begin))));
    }

    fn block_comment(&mut self) {
        let (start, begin) = (self.line, self.i);
        let mut depth = 0;
        while !self.done() {
            if self.at(0) == '/' && self.at(1) == '*' {
                depth += 1;
                self.i += 2;
            } else if self.at(0) == '*' && self.at(1) == '/' {
                depth -= 1;
                self.i += 2;
                if depth == 0 {
                    break;
                }
            } else {
                self.advance();
            }
        }
        self.tokens.push((start, Token::Comment(self.text(begin))));
    }

    fn word(&mut self) {
        let begin = self.i;
        while !self.done() && is_ident(self.at(0)) {
            self.i += 1;
        }
        let raw = matches!(self.text(begin).as_str(), "r" | "br" | "cr");
        if raw && matches!(self.at(0), '#' | '"') {
            self.raw_string();
        }
    }

    fn raw_string(&mut self) {
        let start = self.line;
        let mut hashes = 0;
        while self.at(0) == '#' {
            hashes += 1;
            self.i += 1;
        }
        if self.at(0) != '"' {
            return;
        }
        self.i += 1;
        let begin = self.i;
        while !self.done() && !self.closes(hashes) {
            self.advance();
        }
        self.tokens.push((start, Token::Str(self.text(begin))));
        self.i += 1 + hashes;
    }

    fn closes(&self, hashes: usize) -> bool {
        self.at(0) == '"' && (1..=hashes).all(|k| self.at(k) == '#')
    }

    fn string(&mut self) {
        let start = self.line;
        self.i += 1;
        let begin = self.i;
        while !self.done() && self.at(0) != '"' {
            if self.at(0) == '\\' {
                self.advance();
            }
            self.advance();
        }
        self.tokens.push((start, Token::Str(self.text(begin))));
        self.i += 1;
    }

    fn quote(&mut self) {
        if self.at(1) == '\\' {
            self.i += 2;
            while !self.done() && self.at(0) != '\'' {
                self.i += 1;
            }
            self.i += 1;
        } else if self.at(2) == '\'' {
            self.i += 3;
        } else {
            self.i += 1;
        }
    }
}

fn lex(source: &str) -> Vec<(usize, Token)> {
    let mut lexer = Lexer {
        chars: source.chars().collect(),
        i: 0,
        line: 1,
        tokens: Vec::new(),
    };
    while !lexer.done() {
        match (lexer.at(0), lexer.at(1)) {
            ('/', '/') => lexer.line_comment(),
            ('/', '*') => lexer.block_comment(),
            ('"', _) => lexer.string(),
            ('\'', _) => lexer.quote(),
            (c, _) if is_ident(c) => lexer.word(),
            _ => lexer.advance(),
        }
    }
    lexer.tokens
}

fn production(source: &str) -> String {
    let mut kept = Vec::new();
    let mut closing: Option<String> = None;
    for line in source.lines() {
        if let Some(end) = &closing {
            if line == end {
                closing = None;
            }
            kept.push("");
        } else if line.trim() == "#[cfg(test)]" {
            let indent = &line[..line.len() - line.trim_start().len()];
            closing = Some(format!("{indent}}}"));
            kept.push("");
        } else {
            kept.push(line);
        }
    }
    kept.join("\n")
}

#[test]
fn production_drops_test_items_and_keeps_line_numbers() {
    let source = "fn a() {}\n#[cfg(test)]\nmod tests {\n    fn t() {}\n}\nfn b() {}";
    assert_eq!(production(source), "fn a() {}\n\n\n\n\nfn b() {}");
}

#[test]
fn the_lexer_tells_comments_from_strings() {
    let source = "let a = \"// not\"; // yes\nlet b = r#\"/* \" no */\"#; /* block\n */ let c = '\"'; let d: &'a str = \"\\\"//\";";
    let tokens = lex(source);
    assert_eq!(
        tokens,
        vec![
            (1, Token::Str("// not".into())),
            (1, Token::Comment("// yes".into())),
            (2, Token::Str("/* \" no */".into())),
            (2, Token::Comment("/* block\n */".into())),
            (3, Token::Str("\\\"//".into())),
        ]
    );
}

#[test]
fn code_carries_no_comments() {
    let mut found = Vec::new();
    for path in workspace_sources() {
        let name = relative(&path);
        for (line, token) in lex(&read(&path)) {
            let Token::Comment(text) = token else {
                continue;
            };
            let clap_help =
                name == CLAP_FILE && text.starts_with("///") && !text.starts_with("////");
            if !clap_help {
                found.push(format!(
                    "{name}:{line}: {}",
                    text.lines().next().unwrap_or("")
                ));
            }
        }
    }
    assert!(
        found.is_empty(),
        "Code carries no comments (CLAUDE.md, Conventions). Rename or restructure instead, and put rationale a reader needs in CLAUDE.md. Only `///` clap help in {CLAP_FILE} is allowed:\n{}",
        found.join("\n")
    );
}

#[test]
fn tool_flags_live_in_the_module_that_owns_the_tool() {
    let mut found = Vec::new();
    for path in workspace_sources() {
        let name = relative(&path);
        let test_code = name.contains("/tests/") || name.ends_with("/tests.rs");
        let owned = FLAG_OWNERS.iter().any(|(owner, _)| *owner == name);
        if test_code || owned || name == CLAP_FILE {
            continue;
        }
        let source = read(&path);
        for (line, token) in lex(&production(&source)) {
            let Token::Str(text) = token else {
                continue;
            };
            let flag =
                text.starts_with("--") && text[2..].starts_with(|c: char| c.is_ascii_alphabetic());
            if flag {
                found.push(format!("{name}:{line}: \"{text}\""));
            }
        }
    }
    let owners: Vec<String> = FLAG_OWNERS
        .iter()
        .map(|(owner, tool)| format!("  {owner} ({tool})"))
        .collect();
    assert!(
        found.is_empty(),
        "Every external tool has exactly one module that knows its flags (CLAUDE.md, Layering). Move these into the owning module and call it:\n{}\nOwners:\n{}",
        found.join("\n"),
        owners.join("\n")
    );
}

fn manifest(path: &Path) -> toml::Table {
    read(path)
        .parse()
        .unwrap_or_else(|e| panic!("parsing {}: {e}", path.display()))
}

fn dependency_tables(manifest: &toml::Table) -> Vec<(String, &toml::Table)> {
    let mut tables = Vec::new();
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(table) = manifest.get(section).and_then(toml::Value::as_table) {
            tables.push((section.to_string(), table));
        }
    }
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        for (target, value) in targets {
            for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
                if let Some(table) = value.get(section).and_then(toml::Value::as_table) {
                    tables.push((format!("target.{target}.{section}"), table));
                }
            }
        }
    }
    tables
}

fn inherits(value: Option<&toml::Value>) -> bool {
    value
        .and_then(|v| v.get("workspace"))
        .and_then(toml::Value::as_bool)
        .unwrap_or(false)
}

#[test]
fn crates_inherit_versions_dependencies_and_lints_from_the_workspace() {
    let mut found = Vec::new();
    for dir in crates() {
        let path = dir.join("Cargo.toml");
        let name = relative(&path);
        let manifest = manifest(&path);
        let package = manifest.get("package");
        for key in ["version", "edition", "license"] {
            if !inherits(package.and_then(|p| p.get(key))) {
                found.push(format!(
                    "{name}: [package] {key} must be `{key}.workspace = true`"
                ));
            }
        }
        if !inherits(manifest.get("lints")) {
            found.push(format!("{name}: needs `[lints] workspace = true`"));
        }
        for (section, table) in dependency_tables(&manifest) {
            for (dep, value) in table {
                if !inherits(Some(value)) {
                    found.push(format!(
                        "{name}: [{section}] {dep} must be `{{ workspace = true }}`, with the version in the root [workspace.dependencies]"
                    ));
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn the_dependency_set_is_a_deliberate_list() {
    let workspace = manifest(&root().join("Cargo.toml"));
    let mut declared: Vec<String> = workspace
        .get("workspace")
        .and_then(|w| w.get("dependencies"))
        .and_then(toml::Value::as_table)
        .map(|t| t.keys().cloned().collect())
        .unwrap_or_default();
    declared.sort();
    let mut allowed: Vec<String> = DEPENDENCIES.iter().map(ToString::to_string).collect();
    allowed.sort();
    let added: Vec<_> = declared.iter().filter(|d| !allowed.contains(d)).collect();
    let removed: Vec<_> = allowed.iter().filter(|d| !declared.contains(d)).collect();
    assert!(
        added.is_empty() && removed.is_empty(),
        "Dependencies stay minimal (CLAUDE.md, Gotchas): prefer std or a hand-rolled parser over a new crate. A new crate is a decision to make with the maintainer; once made, update DEPENDENCIES in crates/espx-core/tests/tidy.rs and the list in CLAUDE.md.\nadded: {added:?}\nremoved: {removed:?}"
    );
}

fn outside(owner: &str, deps: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for dir in crates() {
        let path = dir.join("Cargo.toml");
        let manifest = manifest(&path);
        let crate_name = manifest
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(toml::Value::as_str)
            .unwrap_or_default();
        if crate_name == owner {
            continue;
        }
        for (section, table) in dependency_tables(&manifest) {
            for dep in deps {
                if table.contains_key(*dep) {
                    found.push(format!("{}: [{section}] {dep}", relative(&path)));
                }
            }
        }
    }
    found
}

#[test]
fn async_stays_in_the_mcp_crate() {
    let found = outside(ASYNC_CRATE, ASYNC);
    assert!(
        found.is_empty(),
        "No async, no tokio outside crates/{ASYNC_CRATE} (CLAUDE.md, Gotchas; ROADMAP decision 4). The core stays synchronous and threaded:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_ui_toolkit_stays_in_the_desktop_crate() {
    let found = outside(UI_CRATE, UI);
    assert!(
        found.is_empty(),
        "gpui and gpui_platform belong to crates/{UI_CRATE} only (CLAUDE.md, Layout). The core returns data and a UI renders it; move the behavior into espx-core instead:\n{}",
        found.join("\n")
    );
}

fn listed(doc: &str, file: &str) -> bool {
    doc.match_indices(file).any(|(at, _)| {
        let before = doc[..at].chars().next_back().unwrap_or(' ');
        let after = doc[at + file.len()..].chars().next().unwrap_or(' ');
        matches!(before, ' ' | '\n' | '(' | '`' | '/')
            && matches!(after, ' ' | '\n' | ',' | ')' | '`')
    })
}

#[test]
fn claude_md_lists_every_source_file() {
    let doc = read(&root().join("CLAUDE.md"));
    let missing: Vec<String> = workspace_sources()
        .iter()
        .filter(|path| {
            let file = path
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default();
            !listed(&doc, &file)
        })
        .map(PathBuf::as_path)
        .map(relative)
        .collect();
    assert!(
        missing.is_empty(),
        "CLAUDE.md's Layout section names every source file with a line on what it holds. Add these:\n{}",
        missing.join("\n")
    );
}

fn kebab(variant: &str) -> String {
    let mut out = String::new();
    for (i, c) in variant.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn commands() -> Vec<String> {
    let cli = read(&root().join(CLAP_FILE));
    let Some(start) = cli.find("pub enum Command {") else {
        panic!("{CLAP_FILE} has no `pub enum Command`");
    };
    let body = &cli[start..];
    let end = body.find("\n}").unwrap_or(body.len());
    body[..end]
        .lines()
        .filter_map(|line| {
            let name = line.strip_prefix("    ")?;
            let first = name.chars().next()?;
            if !first.is_ascii_uppercase() {
                return None;
            }
            Some(kebab(
                &name
                    .chars()
                    .take_while(char::is_ascii_alphanumeric)
                    .collect::<String>(),
            ))
        })
        .collect()
}

#[test]
fn readme_documents_every_command() {
    let readme = read(&root().join("README.md"));
    let commands = commands();
    assert!(
        commands.len() > 10,
        "found only {commands:?} in {CLAP_FILE}"
    );
    let missing: Vec<_> = commands
        .iter()
        .filter(|command| {
            let row = format!("| `espx {command}");
            !readme
                .match_indices(&row)
                .any(|(at, _)| matches!(readme[at + row.len()..].chars().next(), Some(' ' | '`')))
        })
        .collect();
    assert!(
        missing.is_empty(),
        "README.md's Commands table has a row for every command in {CLAP_FILE}. Add rows for: {missing:?}"
    );
}
