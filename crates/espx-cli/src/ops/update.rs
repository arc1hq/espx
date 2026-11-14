use crate::output;
use espx_core::error::Error;
use espx_core::update;

pub fn run(check_only: bool, force: bool, quiet: bool) -> Result<(), Error> {
    if !check_only {
        update::updatable(&update::running_cli()?)?;
    }
    if !quiet {
        output::step("checking for updates");
    }

    let check = update::check(update::Product::Cli)?;

    if !check.available && !force {
        if !quiet {
            output::print_up_to_date(&check.current);
        }
        return Ok(());
    }

    if check_only {
        if !quiet {
            output::print_update_available(&check);
        }
        return Ok(());
    }

    if !quiet {
        let size = check.artifact.as_ref().and_then(|a| a.size);
        output::print_downloading("espx", &check.latest, size);
    }
    let installed = update::install(&check)?;
    if !quiet {
        output::print_update_installed(&check, &installed);
    }
    Ok(())
}

pub fn announce() {
    if let Some(check) = update::cached_notice() {
        output::update_notice(&check);
    }
    update::spawn_background_check();
}
