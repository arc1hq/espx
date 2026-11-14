use crate::env;
use crate::error::Error;
use crate::exec::{self, Sink};
use crate::tools;

pub const XTENSA_TOOLCHAIN: &str = "esp";
pub const RISCV_TOOLCHAIN: &str = "stable";

pub fn ensure() -> Result<(), Error> {
    let env = env::get()?;
    if env::find_on_path(env, "rustup").is_none() || env::find_on_path(env, "cargo").is_none() {
        return Err(Error::RustNotFound);
    }
    Ok(())
}

fn capture(args: &[&str]) -> Result<String, Error> {
    let env = env::get()?;
    let output = exec::capture("rustup", args, Some(env), None)?;
    exec::check_status(output.status, &format!("rustup {}", args.join(" ")))?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn parse_first_words(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_string)
        .collect()
}

pub fn toolchain_list_has(stdout: &str, name: &str) -> bool {
    parse_first_words(stdout)
        .iter()
        .any(|first| first == name || first.starts_with(&format!("{name}-")))
}

pub fn has_toolchain(name: &str) -> bool {
    capture(&["toolchain", "list"]).is_ok_and(|stdout| toolchain_list_has(&stdout, name))
}

pub fn version() -> Option<String> {
    program_version("rustup")
}

pub fn cargo_version() -> Option<String> {
    program_version("cargo")
}

fn program_version(program: &str) -> Option<String> {
    let env = env::get().ok()?;
    let output = exec::capture(program, &["--version"], Some(env), None).ok()?;
    output
        .status
        .success()
        .then(|| tools::parse_version_line(&String::from_utf8_lossy(&output.stdout)))
        .flatten()
}

pub fn installed_targets() -> Result<Vec<String>, Error> {
    installed("target")
}

pub fn installed_components() -> Result<Vec<String>, Error> {
    installed("component")
}

fn installed(kind: &str) -> Result<Vec<String>, Error> {
    if !has_toolchain(RISCV_TOOLCHAIN) {
        return Ok(Vec::new());
    }
    Ok(parse_first_words(&capture(&list_args(kind))?))
}

fn list_args(kind: &str) -> [&str; 5] {
    [kind, "list", "--installed", "--toolchain", RISCV_TOOLCHAIN]
}

fn change_args<'a>(kind: &'a str, verb: &'a str, names: &[&'a str]) -> Vec<&'a str> {
    let mut args = vec![kind, verb, "--toolchain", RISCV_TOOLCHAIN];
    args.extend_from_slice(names);
    args
}

pub fn missing<'a>(wanted: &[&'a str], installed: &[String]) -> Vec<&'a str> {
    wanted
        .iter()
        .copied()
        .filter(|name| !installed.iter().any(|have| have == name))
        .collect()
}

fn run(args: &[&str]) -> Result<(), Error> {
    let env = env::get()?;
    let status = exec::run("rustup", args, Some(env), None, Sink::Stderr)?;
    exec::check_status(status, &format!("rustup {}", args.join(" ")))
}

pub fn add_targets(targets: &[&str]) -> Result<(), Error> {
    run(&change_args("target", "add", targets))
}

pub fn add_component(component: &str) -> Result<(), Error> {
    run(&change_args("component", "add", &[component]))
}

pub fn remove_targets(targets: &[&str]) -> Result<(), Error> {
    run(&change_args("target", "remove", targets))
}

pub fn uninstall_toolchain(name: &str) -> Result<(), Error> {
    run(&["toolchain", "uninstall", name])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toolchain_list_recognises_esp_with_or_without_host() {
        let list = include_str!("../../../tests/fixtures/rustup-toolchain-list.txt");
        assert!(toolchain_list_has(list, "esp"));
        assert!(toolchain_list_has(list, "stable"));
        assert!(toolchain_list_has("esp-aarch64-apple-darwin\n", "esp"));
        assert!(!toolchain_list_has(
            "stable-aarch64-apple-darwin\nespresso\n",
            "esp"
        ));
        assert!(!toolchain_list_has("", "esp"));
    }

    #[test]
    fn missing_targets_and_components_are_computed_from_the_lists() {
        let targets = parse_first_words(include_str!(
            "../../../tests/fixtures/rustup-target-list.txt"
        ));
        assert_eq!(
            missing(
                &[
                    "riscv32imac-unknown-none-elf",
                    "riscv32imc-unknown-none-elf"
                ],
                &targets
            ),
            vec!["riscv32imc-unknown-none-elf"]
        );
        let components = parse_first_words(include_str!(
            "../../../tests/fixtures/rustup-component-list.txt"
        ));
        assert!(missing(&["rust-src"], &components).is_empty());
        assert_eq!(missing(&["llvm-tools"], &components), vec!["llvm-tools"]);
    }

    #[test]
    fn target_and_component_calls_name_the_riscv_toolchain() {
        assert_eq!(
            list_args("target"),
            ["target", "list", "--installed", "--toolchain", "stable"]
        );
        assert_eq!(
            change_args("target", "add", &["riscv32imc-unknown-none-elf"]),
            [
                "target",
                "add",
                "--toolchain",
                "stable",
                "riscv32imc-unknown-none-elf"
            ]
        );
    }

    #[test]
    fn first_words_drop_annotations() {
        let list = include_str!("../../../tests/fixtures/rustup-toolchain-list.txt");
        assert_eq!(parse_first_words(list)[0], "stable-aarch64-apple-darwin");
        assert_eq!(parse_first_words(list).len(), 5);
    }
}
