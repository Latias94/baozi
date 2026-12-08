//! Synchronous MCP stdio server pinned to a single Baozi session.

mod disk;
mod dispatch;
mod protocol;
mod roots;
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

    let limit = args
        .max_message_bytes
        .unwrap_or_else(|| SessionBudget::default().max_request_bytes);
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let entry = args.recipe.as_deref().map(disk::entry).transpose()?;
        let roots = roots::AuthorizedRoots::new(
            args.asset_root.as_deref(),
            args.export_root.as_deref(),
            entry.as_deref(),
        )?;
        let control = SessionControl {
            read_only: args.read_only,
            asset_root: roots.asset_root(),
            export_root: roots.export_root(),
            cancellation: active.interrupt_token(),
            ..SessionControl::default()
        };
        let store = open_store(&args.session, args.init, args.read_only, &control)?;
        let session = Session::new(store).with_host(CliHost::default());
        if let Some(entry) = entry.as_deref() {
            disk::refresh(&session, &control, &roots, Some(entry))?;
        }
        transport::serve(&session, &control, &roots, &active, limit)?;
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
