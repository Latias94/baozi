//! Synchronous MCP stdio server pinned to a single Baozi session.

mod dispatch;
mod protocol;
mod transport;

use std::process::ExitCode;
use std::sync::Arc;

use baozi::session::{Session, SessionBudget, SessionControl};

use crate::cli::session::McpArgs;
use crate::commands::CliHost;
use crate::session_support::open_store;

pub(crate) fn run(args: McpArgs) -> ExitCode {
    let active = Arc::new(transport::ActiveRequests::default());
    let signal = active.clone();
    if let Err(error) = ctrlc::set_handler(move || signal.interrupt()) {
        eprintln!("mcp: install interrupt handler: {error}");
        return ExitCode::FAILURE;
    }

    let control = SessionControl {
        read_only: args.read_only,
        asset_root: args.asset_root,
        export_root: args.export_root,
        ..SessionControl::default()
    };
    let limit = args
        .max_message_bytes
        .unwrap_or_else(|| SessionBudget::default().max_request_bytes);
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let store = open_store(&args.session, args.init, args.read_only)?;
        let session = Session::new(store).with_host(CliHost::default());
        transport::serve(&session, &control, &active, limit)?;
        Ok(())
    })();
    if let Err(error) = &result {
        eprintln!("mcp: {error}");
    }
    if active.interrupted() {
        ExitCode::from(130)
    } else if result.is_err() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
