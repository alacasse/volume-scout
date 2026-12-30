//! The SDK owns the transport. One task owns every child and capture.
mod files;
mod lifecycle;
mod protocol;
mod tools;

use lifecycle::{Call, Request};
use rmcp::{
    ErrorData, RoleServer, ServerHandler, ServiceExt,
    model::*,
    service::{NotificationContext, RequestContext},
};
use serde_json::{Value, json};
use std::{
    env,
    path::PathBuf,
    pin::Pin,
    process::ExitCode,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, ReadBuf},
    signal::unix::{SignalKind, signal},
    sync::{mpsc, oneshot},
};

type Result<T> = std::result::Result<T, &'static str>;
const FAILED: &str = "capture_failed";
const UNKNOWN: &str = "unknown_capture";
const BUSY: &str = "busy";

struct Config {
    cli: PathBuf,
    socket: PathBuf,
    root: PathBuf,
}

impl Config {
    fn parse() -> Option<Self> {
        let mut args = env::args_os().skip(1);
        let (mut cli, mut socket, mut root) = (None, None, None);
        while let Some(key) = args.next() {
            let path = PathBuf::from(args.next()?);
            let slot = match key.to_str()? {
                "--cli" => &mut cli,
                "--socket" => &mut socket,
                "--capture-dir" => &mut root,
                _ => return None,
            };
            if !path.is_absolute() || slot.replace(path).is_some() {
                return None;
            }
        }
        let config = Self {
            cli: cli?,
            socket: socket?,
            root: root?,
        };
        (config.cli.is_file() && files::private_dir(&config.root)).then_some(config)
    }
}

struct Server(mpsc::Sender<Request>);

impl Server {
    async fn run(
        &self,
        request: CallToolRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> Result<Value> {
        let op = tools::parse(&request.name, request.arguments.unwrap_or_default())?;
        let (reply, result) = oneshot::channel();
        if ctx.ct.is_cancelled() {
            return Err("cancelled");
        }
        self.0
            .try_send(Request::Call(Call {
                id: ctx.id,
                op,
                reply,
            }))
            .map_err(|_| BUSY)?;
        tokio::select! {
            biased;
            _ = ctx.ct.cancelled() => Err("cancelled"),
            result = result => result.unwrap_or(Err(FAILED)),
        }
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(
            Implementation::new(env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION")),
        )
    }

    async fn list_tools(
        &self,
        params: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> std::result::Result<ListToolsResult, ErrorData> {
        rmcp::handler::server::common::reject_cursor(params.as_ref())?;
        Ok(ListToolsResult {
            tools: tools::list(),
            ..Default::default()
        })
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> std::result::Result<CallToolResponse, ErrorData> {
        let result = match self.run(request, ctx).await {
            Ok(value) => CallToolResult::structured(value),
            Err(code) => CallToolResult::structured_error(json!({"code": code})),
        };
        Ok(result.into())
    }

    async fn on_cancelled(
        &self,
        notice: CancelledNotificationParam,
        _: NotificationContext<RoleServer>,
    ) {
        // A cancellation can cross the ready response on the wire.
        if let Some(id) = notice.request_id {
            let _ = self.0.send(Request::Cancel(id)).await;
        }
    }
}

// rmcp allows outstanding handlers to drain after EOF. Tell the owner
// immediately so a blocked start or read can actually finish that drain.
struct Input {
    stdin: rmcp::transport::StdioReader,
    shutdown: mpsc::Sender<()>,
}

impl AsyncRead for Input {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let capacity = buf.remaining();
        let result = Pin::new(&mut self.stdin).poll_read(cx, buf);
        if result.is_ready() && capacity != 0 && buf.remaining() == capacity {
            let _ = self.shutdown.try_send(());
        }
        result
    }
}

async fn serve(config: Config) -> Option<()> {
    let mut terminate = signal(SignalKind::terminate()).ok()?;
    let mut interrupt = signal(SignalKind::interrupt()).ok()?;
    let (tx, rx) = mpsc::channel(8);
    let (shutdown, stopped) = mpsc::channel(1);
    let (stdin, stdout) = rmcp::transport::stdio_pipes();
    let input = Input {
        stdin,
        shutdown: shutdown.clone(),
    };
    let owner = tokio::spawn(lifecycle::run(config, rx, stopped));
    let status = tokio::select! {
        _ = terminate.recv() => Some(()),
        _ = interrupt.recv() => Some(()),
        result = async {
            let service = Server(tx).serve((input, stdout)).await.ok()?;
            service.waiting().await.ok()
        } => result.map(|_| ()),
    };
    let _ = shutdown.try_send(());
    owner.await.ok()?;
    status
}

fn main() -> ExitCode {
    let Some(config) = Config::parse() else {
        eprintln!("Expected --cli ABS --socket ABS --capture-dir ABS (existing private directory)");
        return ExitCode::FAILURE;
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return ExitCode::FAILURE;
    };
    let status = runtime.block_on(serve(config));
    // The SDK can fall back to blocking stdin for non-pipes.
    runtime.shutdown_timeout(Duration::from_millis(100));
    if status.is_some() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests;
