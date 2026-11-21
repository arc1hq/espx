use crate::catalog;
use crate::jobs::{self, Job, Progress, Waited, DEFAULT_WAIT};
use crate::params;
use crate::reply::Reply;
use crate::resources;
use crate::tools::{self, Call, Involved, Shared};
use espx_core::audit;
use espx_core::error::{Error, ErrorReport};
use espx_core::update;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, GetPromptRequestParams, GetPromptResponse,
    Implementation, ListPromptsResult, ListResourceTemplatesResult, ListResourcesResult,
    ListToolsResult, PaginatedRequestParams, ProgressNotificationParam, ReadResourceRequestParams,
    ReadResourceResponse, ReadResourceResult, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const INSTRUCTIONS: &str = "espx builds, flashes and watches bare-metal Rust (esp-hal) firmware on ESP32 boards attached to this machine. \
Work in a loop: build, flash (or run, which also watches the boot log), monitor_read, fix, repeat. \
Read context (or the project's AGENTS.md) before writing code, and take pins from board_catalog and API usage from the esp-hal examples context links to, at the project's exact esp-hal release. \
Long tools return {job, state: \"running\"} after wait_s; continue with job_wait. \
Panics come back symbolized, with the source lines around each frame in the project. \
Only ask a person for help when a result carries needs_human.";

const CANCEL_GRACE: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub struct Espx {
    shared: Arc<Shared>,
}

impl Espx {
    pub fn new(cwd: PathBuf) -> Espx {
        Espx {
            shared: Arc::new(Shared::new(cwd)),
        }
    }

    pub fn shutdown(&self) {
        self.shared.shutdown();
    }

    async fn direct(
        &self,
        client: String,
        context: &RequestContext<RoleServer>,
        work: impl FnOnce(&mut Call, &AtomicBool) -> Result<Reply, Error> + Send + 'static,
    ) -> (Result<Reply, Error>, Involved) {
        let shared = Arc::clone(&self.shared);
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let task = tokio::task::spawn_blocking(move || {
            let mut call = Call {
                shared,
                client,
                involved: Involved::default(),
            };
            let result = work(&mut call, &flag);
            (result, call.involved)
        });
        tokio::select! {
            joined = task => joined.unwrap_or_else(|e| (Err(Error::CommandFailed(e.to_string())), Involved::default())),
            () = context.ct.cancelled() => {
                cancel.store(true, Ordering::SeqCst);
                (Err(Error::Interrupted), Involved::default())
            }
        }
    }

    fn start(
        &self,
        tool: &'static str,
        client: String,
        audit: audit::Call,
        work: impl FnOnce(&mut Call, &Job) -> Result<Reply, Error> + Send + 'static,
    ) -> Arc<Job> {
        let shared = Arc::clone(&self.shared);
        self.shared.jobs.start(tool, move |job| {
            let mut call = Call {
                shared,
                client,
                involved: Involved::default(),
            };
            let result = work(&mut call, job);
            record(audit, call.involved, &result);
            result
        })
    }

    async fn wait(
        &self,
        job: &Arc<Job>,
        wait_s: Option<u64>,
        context: &RequestContext<RoleServer>,
    ) -> Reply {
        let wait = wait_s.map_or(DEFAULT_WAIT, Duration::from_secs);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Progress>();
        let forward = context.meta.get_progress_token().map(|token| {
            let peer = context.peer.clone();
            tokio::spawn(async move {
                while let Some(progress) = rx.recv().await {
                    let mut param =
                        ProgressNotificationParam::new(token.clone(), progress.step as f64)
                            .with_message(progress.message);
                    if let Some(total) = progress.total {
                        param = param.with_total(total as f64);
                    }
                    let _ = peer.notify_progress(param).await;
                }
            })
        });
        let waited = jobs::wait(job, wait, context.ct.cancelled(), |progress| {
            let _ = tx.send(progress.clone());
        })
        .await;
        drop(tx);
        if let Some(forward) = forward {
            let _ = forward.await;
        }
        match waited {
            Waited::Finished => job.reply(),
            Waited::Running | Waited::Cancelled => job.status(),
        }
    }

    async fn job_call(
        &self,
        name: &str,
        args: &Value,
        client: String,
        audit: audit::Call,
        context: &RequestContext<RoleServer>,
    ) -> Result<Reply, Reply> {
        let (job, wait_s) = match name {
            "setup" => {
                let args: params::Setup = parse(name, args)?;
                let wait = args.wait_s;
                (
                    self.start("setup", client, audit, move |_, job| {
                        tools::setup(&args, job)
                    }),
                    wait,
                )
            }
            "build" => {
                let args: params::Build = parse(name, args)?;
                let wait = args.wait_s;
                (
                    self.start("build", client, audit, move |call, job| {
                        tools::build(call, &args, job)
                    }),
                    wait,
                )
            }
            "flash" => {
                let args: params::Flash = parse(name, args)?;
                let wait = args.wait_s;
                (
                    self.start("flash", client, audit, move |call, job| {
                        tools::flash(call, &args, job)
                    }),
                    wait,
                )
            }
            "erase" => {
                let args: params::Erase = parse(name, args)?;
                let wait = args.wait_s;
                (
                    self.start("erase", client, audit, move |call, job| {
                        tools::erase(call, &args, job)
                    }),
                    wait,
                )
            }
            "flash_read" => {
                let args: params::FlashRead = parse(name, args)?;
                let wait = args.wait_s;
                (
                    self.start("flash_read", client, audit, move |call, _| {
                        tools::flash_read(call, &args)
                    }),
                    wait,
                )
            }
            _ => {
                let args: params::Run = parse(name, args)?;
                let wait = args.wait_s;
                (
                    self.start("run", client, audit, move |call, job| {
                        tools::run(call, &args, job)
                    }),
                    wait,
                )
            }
        };
        Ok(self.wait(&job, wait_s, context).await)
    }

    async fn job_control(
        &self,
        name: &str,
        args: &Value,
        context: &RequestContext<RoleServer>,
    ) -> Result<Reply, Reply> {
        if name == "job_wait" {
            let args: params::JobWait = parse(name, args)?;
            let job = self.shared.jobs.find(&args.job)?;
            return Ok(self.wait(&job, args.wait_s, context).await);
        }
        let args: params::Job = parse(name, args)?;
        let job = self.shared.jobs.find(&args.job)?;
        if name == "job_cancel" {
            job.cancel();
            let _ = jobs::wait(&job, CANCEL_GRACE, std::future::pending(), |_| {}).await;
        }
        Ok(job.status())
    }

    async fn call(
        &self,
        name: &str,
        args: Value,
        client: String,
        context: &RequestContext<RoleServer>,
    ) -> Result<Reply, Reply> {
        let audit = audit::Call::start(&client, name, args.clone());
        if catalog::JOBS.contains(&name) {
            return self.job_call(name, &args, client, audit, context).await;
        }
        if name.starts_with("job_") {
            let result = self.job_control(name, &args, context).await;
            let outcome = match &result {
                Ok(reply) | Err(reply) => Ok(reply.clone()),
            };
            record(audit, Involved::default(), &outcome);
            return result;
        }
        let tool = name.to_string();
        let (result, involved) = self
            .direct(client, context, move |call, cancel| {
                run_direct(&tool, &args, call, cancel)
            })
            .await;
        record(audit, involved, &result);
        result.map_err(Reply::from)
    }
}

fn run_direct(
    name: &str,
    args: &Value,
    call: &mut Call,
    cancel: &AtomicBool,
) -> Result<Reply, Error> {
    let parsed = |result: Result<Reply, Reply>| -> Result<Reply, Error> {
        Ok(result.unwrap_or_else(|reply| reply))
    };
    macro_rules! with {
        ($kind:ty, |$a:ident| $body:expr) => {
            match parse::<$kind>(name, args) {
                Ok($a) => $body,
                Err(reply) => parsed(Err(reply)),
            }
        };
    }
    match name {
        "doctor" => with!(params::Nothing, |_a| Ok(tools::doctor())),
        "chips" => with!(params::Nothing, |_a| Ok(tools::chips())),
        "board_catalog" => with!(params::BoardCatalog, |a| tools::board_catalog(&a)),
        "devices" => with!(params::Nothing, |_a| Ok(tools::devices(call))),
        "board_info" => with!(params::Board, |a| tools::board_info(call, &a)),
        "board_firmware" => with!(params::Board, |a| tools::board_firmware(call, &a)),
        "project_new" => with!(params::New, |a| tools::project_new(call, &a)),
        "project_info" => with!(params::Dir, |a| tools::project_info(call, &a)),
        "deps" => with!(params::Dir, |a| tools::deps(call, &a)),
        "memory_map" => with!(params::MemoryMap, |a| tools::memory_map(call, &a)),
        "memory_read" => with!(params::MemoryRead, |a| tools::memory_read(call, &a)),
        "pins_read" => with!(params::PinsRead, |a| tools::pins_read(call, &a)),
        "context" => with!(params::Context, |a| tools::context(call, &a)),
        "reset" => with!(params::Board, |a| tools::reset(call, &a)),
        "monitor_start" => with!(params::MonitorStart, |a| tools::monitor_start(call, &a)),
        "monitor_read" => with!(params::MonitorRead, |a| tools::monitor_read(
            call, &a, cancel
        )),
        "monitor_write" => with!(params::MonitorWrite, |a| tools::monitor_write(call, &a)),
        "monitor_stop" => with!(params::MonitorStop, |a| tools::monitor_stop(call, &a)),
        other => parsed(Err(Reply::invalid(other, "no such tool"))),
    }
}

fn parse<T: DeserializeOwned>(tool: &str, args: &Value) -> Result<T, Reply> {
    serde_json::from_value(args.clone()).map_err(|e| Reply::invalid(tool, e))
}

fn record(mut call: audit::Call, involved: Involved, result: &Result<Reply, Error>) {
    if let Some(board) = involved.board {
        call.board(&board);
    }
    if let Some(project) = involved.project {
        call.project(&project);
    }
    let needs = match result {
        Ok(reply) => reply.data.get("needs_human").cloned(),
        Err(_) => None,
    };
    if let Some(needs) = needs.and_then(|needs| serde_json::from_value(needs).ok()) {
        call.needs_human(needs);
    }
    let entry = match result {
        Ok(reply) if reply.error => call.failed(failure(reply)),
        other => call.finish(other),
    };
    let _ = audit::record(&entry);
}

fn failure(reply: &Reply) -> ErrorReport {
    let message = reply.summary.clone();
    match reply
        .data
        .get("error")
        .and_then(|error| serde_json::from_value::<ErrorReport>(error.clone()).ok())
    {
        Some(report) => ErrorReport { message, ..report },
        None => Error::CommandFailed(message).report(),
    }
}

fn client_name(context: &RequestContext<RoleServer>) -> String {
    context
        .peer
        .peer_info()
        .map(|info| info.client_info.name.clone())
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "mcp".to_string())
}

impl ServerHandler for Espx {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_prompts()
                .build(),
        )
        .with_server_info(Implementation::new("espx", update::current_version()))
        .with_instructions(INSTRUCTIONS)
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl std::future::Future<Output = Result<ListToolsResult, McpError>> + Send + '_ {
        std::future::ready(Ok(ListToolsResult::with_all_items(catalog::tools())))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        let name = request.name.to_string();
        if !catalog::tools().iter().any(|tool| tool.name == name) {
            return Err(McpError::invalid_params(
                format!("unknown tool `{name}`; tools/list has the espx tools"),
                None,
            ));
        }
        let args = Value::Object(request.arguments.unwrap_or_default());
        let client = client_name(&context);
        let reply = match self.call(&name, args, client, &context).await {
            Ok(reply) | Err(reply) => reply,
        };
        Ok(reply.into_result().into())
    }

    fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl std::future::Future<Output = Result<ListResourcesResult, McpError>> + Send + '_ {
        std::future::ready(Ok(ListResourcesResult::with_all_items(resources::list())))
    }

    fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl std::future::Future<Output = Result<ListResourceTemplatesResult, McpError>> + Send + '_
    {
        std::future::ready({
            Ok(ListResourceTemplatesResult::with_all_items(
                resources::templates(),
            ))
        })
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        let shared = Arc::clone(&self.shared);
        let uri = request.uri.clone();
        let read = tokio::task::spawn_blocking(move || resources::read(&shared, &uri))
            .await
            .unwrap_or_else(|e| Err(Error::CommandFailed(e.to_string())));
        match read {
            Ok(contents) => Ok(ReadResourceResult::new(vec![contents]).into()),
            Err(error) => Err(McpError::resource_not_found(
                error.to_string(),
                Some(json!({ "uri": request.uri, "error": error.report() })),
            )),
        }
    }

    fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl std::future::Future<Output = Result<ListPromptsResult, McpError>> + Send + '_ {
        std::future::ready(Ok(ListPromptsResult::with_all_items(resources::prompts())))
    }

    fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> impl std::future::Future<Output = Result<GetPromptResponse, McpError>> + Send + '_ {
        std::future::ready({
            resources::prompt(&request.name, request.arguments.as_ref())
                .map(Into::into)
                .map_err(|error| McpError::invalid_params(error.to_string(), None))
        })
    }
}
