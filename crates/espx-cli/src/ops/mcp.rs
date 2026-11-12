use crate::cli::McpClient;
use crate::output;
use espx_core::clients::{self, Change, Client, Machine, Scope};
use espx_core::context;
use espx_core::error::Error;
use espx_core::paths::resolve_dir;

pub fn context(dir: &str, board: Option<&str>, json: bool) -> Result<(), Error> {
    let mut gathered = context::gather(&resolve_dir(dir), board)?;
    gathered.attached = Some(context::attached());
    if json {
        output::print_json(&gathered);
    } else {
        output::print_source(&context::markdown(&gathered));
    }
    Ok(())
}

pub fn install(client: McpClient, print: bool) -> Result<(), Error> {
    let client = match client {
        McpClient::ClaudeCode => Client::ClaudeCode,
        McpClient::ClaudeDesktop => Client::ClaudeDesktop,
        McpClient::Cursor => Client::Cursor,
        McpClient::Codex => Client::Codex,
        McpClient::Vscode => Client::Vscode,
    };
    let exe = std::env::current_exe()?;
    let exe = exe.canonicalize().unwrap_or(exe);
    let scope = Scope::Project(std::env::current_dir()?);
    let machine = Machine::current();
    let change = clients::connect(&machine, client, &exe, &scope)?;
    let write = !print && matches!(change, Change::File { .. });
    if write {
        clients::apply(&machine, &change)?;
    }
    output::print_mcp_install(client.label(), &change, write);
    Ok(())
}
