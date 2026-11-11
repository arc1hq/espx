use crate::output;
use esparc_core::error::Error;
use esparc_core::update;

pub fn run(check_only: bool, force: bool, quiet: bool) -> Result<(), Error> {
    if !quiet {
        output::step("checking for updates");
    }

    let check = update::check()?;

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
        output::print_downloading("esparc", &check.latest, size);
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
