use crate::env;
use crate::error::Error;
use crate::exec::{self, Sink};
use crate::tools;

pub const XTENSA_TOOLCHAIN: &str = "esp";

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
    Ok(parse_first_words(&capture(&[
        "target",
        "list",
        "--installed",
    ])?))
}

pub fn installed_components() -> Result<Vec<String>, Error> {
    Ok(parse_first_words(&capture(&[
        "component",
        "list",
        "--installed",
    ])?))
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
    let status = exec::run("rustup", args, Some(env), None, Sink::Inherit)?;
    exec::check_status(status, &format!("rustup {}", args.join(" ")))
}

pub fn add_targets(targets: &[&str]) -> Result<(), Error> {
    let mut args = vec!["target", "add"];
    args.extend_from_slice(targets);
    run(&args)
}

pub fn add_component(component: &str) -> Result<(), Error> {
    run(&["component", "add", component])
}

pub fn remove_targets(targets: &[&str]) -> Result<(), Error> {
    let mut args = vec!["target", "remove"];
    args.extend_from_slice(targets);
    run(&args)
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
    fn first_words_drop_annotations() {
        let list = include_str!("../../../tests/fixtures/rustup-toolchain-list.txt");
        assert_eq!(parse_first_words(list)[0], "stable-aarch64-apple-darwin");
        assert_eq!(parse_first_words(list).len(), 5);
    }
}
