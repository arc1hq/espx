use super::Client;
use crate::ops::monitor::{self, Watch};
use crate::ops::{new, resolve_dir};
use esparc_core::cargo::{self, Project};
use esparc_core::chips::{self, Arch};
use esparc_core::doctor;
use esparc_core::env;
use esparc_core::error::Error;
use esparc_core::espflash::{self, Device};
use esparc_core::event::Event;
use esparc_core::exec::Sink;
use esparc_core::lease::Lease;
use esparc_core::monitor::{self as owned, Options};
use esparc_core::rpc::{
    self, BuildParams, DevicesParams, DirParams, FlashParams, HelloParams, Method, MonitorParams,
    NewParams, PortParams, ReplayParams, Request, Response, RunParams, Session, METHOD_NOT_FOUND,
};
use esparc_core::rpc::{BoardParams, ExamplesParams};
use esparc_core::rustup;
use esparc_core::tools::{self, Tool};
use esparc_core::update;
use esparc_core::{boards, deps, examples};
use serde::Serialize;
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;

enum Fail {
    Rpc(Box<Response>),
    Command(Error),
}

impl From<Box<Response>> for Fail {
    fn from(response: Box<Response>) -> Fail {
        Fail::Rpc(response)
    }
}

impl From<Error> for Fail {
    fn from(error: Error) -> Fail {
        Fail::Command(error)
    }
}

pub fn handle(client: &Client, request: &Request) {
    let id = request.id.clone().unwrap_or(Value::Null);
    let response = match dispatch(client, &id, request) {
        Ok(result) => Response::ok(id, result),
        Err(Fail::Rpc(mut response)) => {
            response.id = id;
            *response
        }
        Err(Fail::Command(error)) => Response::from_error(id, &error),
    };
    if request.id.is_some() {
        let _ = client.send(&response);
    }
}

fn json(value: &impl Serialize) -> Result<Value, Fail> {
    serde_json::to_value(value).map_err(|e| Fail::Command(Error::CommandFailed(e.to_string())))
}

struct Call<'a> {
    client: &'a Client,
    id: &'a Value,
    name: &'a str,
    params: Option<&'a Value>,
}

impl Call<'_> {
    fn params<T: for<'de> serde::Deserialize<'de> + Default>(&self) -> Result<T, Box<Response>> {
        rpc::params(self.name, self.params)
    }

    fn lines(&self) -> impl FnMut(String) + '_ {
        move |text| {
            let _ = self.client.notify(self.id, &Event::line(text));
        }
    }

    fn hold(&self, port: &str) -> Result<Held<'_>, Error> {
        Held::take(self.client, port)
    }

    fn watch(&self, until: Option<&str>, timeout: Option<&str>) -> Result<Watch, Error> {
        let mut watch = Watch::new(until, timeout, true)?;
        watch.cancel = Some(Arc::clone(&self.client.closed));
        Ok(watch)
    }

    fn observe(
        &self,
        project: Option<&Project>,
        port: &str,
        baud: Option<u32>,
        watch: &Watch,
        record: Option<&Path>,
    ) -> Result<Event, Error> {
        let elf = project.and_then(Project::release_binary);
        let session = owned::open(&Options {
            port,
            baud,
            elf: elf.as_deref(),
            defmt: project.is_some_and(|project| project.defmt),
            root: project.map(|project| project.dir.as_path()),
            record,
            reset: true,
        })?;
        monitor::observe(session, watch, &mut |event| {
            self.client.notify(self.id, event)
        })
    }
}

fn dispatch(client: &Client, id: &Value, request: &Request) -> Result<Value, Fail> {
    let name = request.method.as_str();
    let Some(method) = Method::parse(name) else {
        return Err(Box::new(Response::fail(
            Value::Null,
            METHOD_NOT_FOUND,
            format!("unknown method `{name}`; the methods are the esparc commands, plus hello, port.lease and port.release"),
        ))
        .into());
    };
    let call = Call {
        client,
        id,
        name,
        params: request.params.as_ref(),
    };
    match method {
        Method::Hello => hello(&call),
        Method::Chips => json(&chips::CHIPS),
        Method::Boards => json(&boards::BOARDS),
        Method::Board => {
            let params: BoardParams = call.params()?;
            json(boards::find(&params.id)?)
        }
        Method::Deps => {
            let params: DirParams = call.params()?;
            json(&deps::read(&Project::open(&resolve_dir(&params.dir))?)?)
        }
        Method::Examples => {
            let params: ExamplesParams = call.params()?;
            json(&examples::read(
                &Project::open(&resolve_dir(&params.dir))?,
                params.name.as_deref(),
            )?)
        }
        Method::Doctor => json(&doctor::checks()),
        Method::Env => json(&env::shell_lines()?),
        Method::Devices => devices(&call),
        Method::Info => info(&call),
        Method::New => new_project(&call),
        Method::Build => build(&call),
        Method::Clean => clean(&call),
        Method::Flash => flash(&call),
        Method::Run => run(&call),
        Method::Monitor => monitor(&call),
        Method::Replay => replay(&call),
        Method::Erase => erase(&call),
        Method::PortLease => port_lease(&call),
        Method::PortRelease => port_release(&call),
    }
}

fn hello(call: &Call) -> Result<Value, Fail> {
    let params: HelloParams = call.params()?;
    if let Some(name) = params.client.filter(|n| !n.trim().is_empty()) {
        call.client.rename(name.trim().to_string());
    }
    json(&Session {
        client: call.client.name(),
        version: update::current_version().to_string(),
    })
}

fn info(call: &Call) -> Result<Value, Fail> {
    let params: PortParams = call.params()?;
    let _held = call.hold(&params.port)?;
    tools::ensure(&[Tool::Espflash])?;
    json(&espflash::board_info(Some(&params.port))?)
}

fn new_project(call: &Call) -> Result<Value, Fail> {
    let params: NewParams = call.params()?;
    let chip = boards::select(params.chip.as_deref(), params.board.as_deref())?;
    let board = params.board.as_deref().map(boards::find).transpose()?;
    tools::ensure(&[Tool::EspGenerate])?;
    if chip.arch == Arch::Xtensa && !rustup::has_toolchain(rustup::XTENSA_TOOLCHAIN) {
        return Err(Error::XtensaToolchainMissing {
            chip: chip.id.to_string(),
        }
        .into());
    }
    let directory = resolve_dir(&params.dir);
    let mut on_line = call.lines();
    tools::generate_project(
        chip.id,
        &params.name,
        &directory,
        &params.options,
        false,
        Sink::Lines(&mut on_line),
    )?;
    let project = directory.join(&params.name);
    new::finish(&project, &params.name, chip, params.port.as_deref(), board)?;
    json(&Project::open(&project)?)
}

fn build(call: &Call) -> Result<Value, Fail> {
    let params: BuildParams = call.params()?;
    let project = Project::open(&resolve_dir(&params.dir))?;
    let mut on_line = call.lines();
    cargo::build(&project, &params.extra, Sink::Lines(&mut on_line))?;
    json(&project)
}

fn clean(call: &Call) -> Result<Value, Fail> {
    let params: DirParams = call.params()?;
    let project = Project::open(&resolve_dir(&params.dir))?;
    let mut on_line = call.lines();
    cargo::clean(&project, Sink::Lines(&mut on_line))?;
    json(&project)
}

fn flash(call: &Call) -> Result<Value, Fail> {
    let params: FlashParams = call.params()?;
    let project = Project::open(&resolve_dir(&params.dir))?;
    let _held = call.hold(&params.port)?;
    let mut on_line = call.lines();
    cargo::flash(
        &project,
        Some(&params.port),
        params.baud,
        false,
        false,
        &params.extra,
        Sink::Lines(&mut on_line),
    )?;
    if params.monitor {
        let watch = call.watch(None, None)?;
        call.observe(Some(&project), &params.port, None, &watch, None)?;
    }
    json(&project)
}

fn run(call: &Call) -> Result<Value, Fail> {
    let params: RunParams = call.params()?;
    let project = Project::open(&resolve_dir(&params.dir))?;
    let watch = call.watch(params.until.as_deref(), params.timeout.as_deref())?;
    let _held = call.hold(&params.port)?;
    let mut on_line = call.lines();
    cargo::flash(
        &project,
        Some(&params.port),
        None,
        false,
        false,
        &params.extra,
        Sink::Lines(&mut on_line),
    )?;
    json(&call.observe(Some(&project), &params.port, None, &watch, None)?)
}

fn monitor(call: &Call) -> Result<Value, Fail> {
    let params: MonitorParams = call.params()?;
    let project = params
        .dir
        .as_deref()
        .map(|dir| Project::open(&resolve_dir(dir)))
        .transpose()?;
    let watch = call.watch(params.until.as_deref(), params.timeout.as_deref())?;
    let _held = call.hold(&params.port)?;
    json(&call.observe(
        project.as_ref(),
        &params.port,
        params.baud,
        &watch,
        params.record.as_deref().map(Path::new),
    )?)
}

fn replay(call: &Call) -> Result<Value, Fail> {
    let params: ReplayParams = call.params()?;
    let watch = call.watch(params.until.as_deref(), params.timeout.as_deref())?;
    let session = owned::replay(Path::new(&params.path), params.fast)?;
    json(&monitor::observe(session, &watch, &mut |event| {
        call.client.notify(call.id, event)
    })?)
}

fn erase(call: &Call) -> Result<Value, Fail> {
    let params: PortParams = call.params()?;
    let _held = call.hold(&params.port)?;
    tools::ensure(&[Tool::Espflash])?;
    let mut on_line = call.lines();
    espflash::erase_flash(Some(&params.port), Sink::Lines(&mut on_line))?;
    Ok(Value::Null)
}

fn port_lease(call: &Call) -> Result<Value, Fail> {
    let params: PortParams = call.params()?;
    let client = call.client;
    client
        .state
        .leases
        .acquire(&params.port, client.id, &client.name())?;
    json(&Lease {
        port: params.port,
        client: client.name(),
    })
}

fn port_release(call: &Call) -> Result<Value, Fail> {
    let params: PortParams = call.params()?;
    call.client
        .state
        .leases
        .release(&params.port, call.client.id)?;
    Ok(Value::Null)
}

fn devices(call: &Call) -> Result<Value, Fail> {
    let params: DevicesParams = call.params()?;
    tools::ensure(&[Tool::Espflash])?;
    let client = call.client;
    let leases = &client.state.leases;
    let mut devices = Vec::new();
    for port in espflash::list_ports(params.all)? {
        let lease = leases.holder(&port.path);
        let (board, error) = if !params.probe {
            (None, None)
        } else if leases
            .owner(&port.path)
            .is_some_and(|owner| owner != client.id)
        {
            (
                None,
                lease.as_ref().map(|l| format!("leased by {}", l.client)),
            )
        } else {
            let _held = call.hold(&port.path)?;
            match espflash::board_info(Some(&port.path)) {
                Ok(info) => (Some(info), None),
                Err(Error::Interrupted) => return Err(Error::Interrupted.into()),
                Err(e) => (None, Some(e.to_string())),
            }
        };
        devices.push(Device {
            port,
            board,
            error,
            lease,
        });
    }
    json(&devices)
}

struct Held<'a> {
    client: &'a Client,
    port: String,
    release: bool,
}

impl<'a> Held<'a> {
    fn take(client: &'a Client, port: &str) -> Result<Held<'a>, Error> {
        let release = client
            .state
            .leases
            .acquire(port, client.id, &client.name())?;
        Ok(Held {
            client,
            port: port.to_string(),
            release,
        })
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        if self.release {
            let _ = self.client.state.leases.release(&self.port, self.client.id);
        }
    }
}
