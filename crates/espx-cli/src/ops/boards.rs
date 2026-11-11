use crate::output;
use espx_core::config;
use espx_core::error::Error;

pub fn name(board: &str, name: &str) -> Result<(), Error> {
    output::print_named(&config::name_board(board, name)?);
    Ok(())
}
