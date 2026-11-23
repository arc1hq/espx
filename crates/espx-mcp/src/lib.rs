mod catalog;
mod jobs;
mod params;
mod replay;
mod reply;
mod resources;
mod server;
mod shape;
mod tools;

pub use server::Espx;

use espx_core::error::Error;
use espx_core::exec;
use rmcp::ServiceExt;
use std::time::Duration;

const SHUTDOWN: Duration = Duration::from_secs(5);

pub fn run() -> Result<(), Error> {
    exec::hide_console_windows();
    let cwd = std::env::current_dir()?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let server = Espx::new(cwd);
    let handle = server.clone();
    let result = runtime.block_on(async move {
        let service = server
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| Error::CommandFailed(format!("MCP handshake failed: {e}")))?;
        service
            .waiting()
            .await
            .map(|_| ())
            .map_err(|e| Error::CommandFailed(e.to_string()))
    });
    handle.shutdown();
    runtime.shutdown_timeout(SHUTDOWN);
    result
}
