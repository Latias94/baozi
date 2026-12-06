//! Bound stdio frames and keep transport control messages off the worker queue.

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use baozi::session::{CancellationToken, Session, SessionControl};
use serde::{Deserialize, Serialize};
use serde_json::{json, value::RawValue};

use super::dispatch::{self, Method};
use super::protocol::{
    Body, INTERNAL_ERROR, INVALID_PARAMS, INVALID_REQUEST, IdKey, Request, Response,
};

#[derive(Default)]
pub(super) struct ActiveRequests {
    interrupted: AtomicBool,
    tokens: Mutex<BTreeMap<IdKey, CancellationToken>>,
}

impl ActiveRequests {
    pub(super) fn interrupt(&self) {
        self.interrupted.store(true, Ordering::Relaxed);
        for token in self.tokens.lock().expect("request map lock").values() {
            token.cancel();
        }
    }

    pub(super) fn interrupted(&self) -> bool {
        self.interrupted.load(Ordering::Relaxed)
    }

    fn register(&self, id: IdKey) -> Option<CancellationToken> {
        let mut tokens = self.tokens.lock().expect("request map lock");
        let std::collections::btree_map::Entry::Vacant(entry) = tokens.entry(id) else {
            return None;
        };
        let token = CancellationToken::new();
        if self.interrupted() {
            token.cancel();
        }
        entry.insert(token.clone());
        Some(token)
    }

    fn cancel(&self, id: &IdKey) {
        if let Some(token) = self.tokens.lock().expect("request map lock").get(id) {
            token.cancel();
        }
    }

    fn finish(&self, id: &IdKey) {
        self.tokens.lock().expect("request map lock").remove(id);
    }
}

struct Stdout(Mutex<io::Stdout>);

impl Stdout {
    fn write(&self, frame: &impl Serialize) -> io::Result<()> {
        let mut stdout = self.0.lock().expect("MCP stdout lock");
        serde_json::to_writer(&mut *stdout, frame)?;
        stdout.write_all(b"\n")?;
        stdout.flush()
    }
}

struct Job {
    method: Method,
    id: Box<RawValue>,
    key: IdKey,
    params: Option<Box<RawValue>>,
    token: CancellationToken,
}

enum Pending {
    Response(Response),
    Job(Job),
}

struct Work {
    batch: bool,
    items: Vec<Pending>,
}

impl Work {
    fn write(
        self,
        stdout: &Stdout,
        active: &ActiveRequests,
        mut resolve: impl FnMut(&Job) -> Body,
    ) -> io::Result<()> {
        let responses = self
            .items
            .into_iter()
            .map(|item| match item {
                Pending::Response(response) => response,
                Pending::Job(job) => {
                    let body = resolve(&job);
                    active.finish(&job.key);
                    Response::new(Some(job.id), body)
                }
            })
            .collect::<Vec<_>>();
        if self.batch && !responses.is_empty() {
            stdout.write(&responses)
        } else if let Some(response) = responses.first() {
            stdout.write(response)
        } else {
            Ok(())
        }
    }
}

pub(super) fn serve(
    session: &Session,
    control: &SessionControl,
    active: &Arc<ActiveRequests>,
    limit: usize,
) -> io::Result<()> {
    let stdout = Arc::new(Stdout(Mutex::new(io::stdout())));
    let (sender, receiver) = mpsc::sync_channel(16);
    let reader_stdout = stdout.clone();
    let reader_active = active.clone();
    let reader = std::thread::Builder::new()
        .name("baozi-mcp-stdin".into())
        .spawn(move || {
            read_loop(
                io::stdin().lock(),
                limit,
                &reader_stdout,
                &reader_active,
                sender,
            )
        })?;

    // The main thread is the worker. A disconnected channel means the reader is
    // done, and recv_timeout still yields all frames it already accepted.
    while !active.interrupted() {
        match receiver.recv_timeout(Duration::from_millis(25)) {
            Ok(work) => work.write(&stdout, active, |job| {
                let control = SessionControl {
                    cancellation: job.token.clone(),
                    ..control.clone()
                };
                dispatch::execute(job.method, job.params.as_deref(), session, &control)
            })?,
            Err(RecvTimeoutError::Timeout) => (),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    // A client can leave stdin open indefinitely. Process exit releases the blocked reader.
    if active.interrupted() {
        return Ok(());
    }
    reader
        .join()
        .map_err(|_| io::Error::other("MCP reader panicked"))?
}

fn read_loop(
    mut stdin: impl BufRead,
    limit: usize,
    stdout: &Stdout,
    active: &ActiveRequests,
    sender: SyncSender<Work>,
) -> io::Result<()> {
    let mut initialized = false;
    loop {
        if active.interrupted() {
            return Ok(());
        }
        let bytes = match read_frame(&mut stdin, limit)? {
            Frame::Eof => return Ok(()),
            Frame::Bytes(bytes) => bytes,
            Frame::Oversized => {
                stdout.write(&Response::error(
                    None,
                    INVALID_REQUEST,
                    "JSON-RPC frame exceeds the byte limit",
                ))?;
                continue;
            }
        };
        let work = match decode(&bytes, active, &mut initialized) {
            Ok(work) => work,
            Err(response) => {
                stdout.write(&response)?;
                continue;
            }
        };
        if work
            .items
            .iter()
            .any(|item| matches!(item, Pending::Job(_)))
        {
            match sender.try_send(work) {
                Ok(()) => (),
                // Admission cannot block ping or cancellation behind a full worker queue.
                Err(TrySendError::Full(work)) => work.write(stdout, active, |_| {
                    Body::error(INTERNAL_ERROR, "MCP request queue is full")
                })?,
                Err(TrySendError::Disconnected(_)) => return Ok(()),
            }
        } else {
            work.write(stdout, active, |_| {
                unreachable!("no jobs in an immediate frame")
            })?;
        }
    }
}

fn decode(bytes: &[u8], active: &ActiveRequests, initialized: &mut bool) -> Result<Work, Response> {
    let raw: &RawValue =
        serde_json::from_slice(bytes).map_err(|_| Response::error(None, -32700, "invalid JSON"))?;
    let batch = raw.get().starts_with('[');
    let items = if batch {
        let values: Vec<&RawValue> = serde_json::from_str(raw.get())
            .map_err(|_| Response::error(None, INVALID_REQUEST, "invalid batch"))?;
        if values.is_empty() {
            return Err(Response::error(None, INVALID_REQUEST, "empty batch"));
        }
        values
            .into_iter()
            .filter_map(|value| prepare(value, true, active, initialized))
            .collect()
    } else {
        prepare(raw, false, active, initialized)
            .into_iter()
            .collect()
    };
    Ok(Work { batch, items })
}

fn prepare(
    raw: &RawValue,
    batch: bool,
    active: &ActiveRequests,
    initialized: &mut bool,
) -> Option<Pending> {
    let (request, key) = match Request::parse(raw) {
        Ok(result) => result,
        Err(response) => return Some(Pending::Response(response)),
    };
    let Some((id, key)) = request.id.zip(key) else {
        if request.method == "notifications/cancelled" {
            cancel(request.params, active);
        }
        return None;
    };
    let error = |code, message| Some(Pending::Response(Response::error(Some(id), code, message)));
    let method = match request.method.as_ref() {
        "initialize" => {
            if batch {
                return error(INVALID_REQUEST, "initialize must be sent on its own");
            }
            if *initialized {
                return error(INVALID_REQUEST, "session is already initialized");
            }
            let Some(body) = dispatch::initialize(request.params) else {
                return error(
                    INVALID_PARAMS,
                    "initialize requires a protocolVersion string",
                );
            };
            *initialized = true;
            return Some(Pending::Response(Response::new(Some(id.to_owned()), body)));
        }
        "ping" => {
            if request
                .params
                .is_some_and(|raw| !raw.get().starts_with('{'))
            {
                return error(INVALID_PARAMS, "ping params must be an object");
            }
            return Some(Pending::Response(Response::new(
                Some(id.to_owned()),
                Body::result(json!({})),
            )));
        }
        "tools/list" => Method::List,
        "tools/call" => Method::Call,
        _ => return error(-32601, "method not found"),
    };
    if !*initialized {
        return error(INVALID_REQUEST, "initialize before requesting tools");
    }
    let Some(token) = active.register(key.clone()) else {
        return error(INVALID_REQUEST, "request ID is already in flight");
    };
    Some(Pending::Job(Job {
        method,
        id: id.to_owned(),
        key,
        params: request.params.map(ToOwned::to_owned),
        token,
    }))
}

fn cancel(params: Option<&RawValue>, active: &ActiveRequests) {
    #[derive(Deserialize)]
    struct Cancel<'a> {
        #[serde(rename = "requestId", borrow)]
        request_id: &'a RawValue,
    }
    if let Some(raw) = params.filter(|raw| raw.get().starts_with('{'))
        && let Ok(cancel) = serde_json::from_str::<Cancel<'_>>(raw.get())
        && let Ok(id) = IdKey::parse(cancel.request_id)
    {
        active.cancel(&id);
    }
}

enum Frame {
    Eof,
    Bytes(Vec<u8>),
    Oversized,
}

fn read_frame(input: &mut impl BufRead, limit: usize) -> io::Result<Frame> {
    let mut bytes = Vec::new();
    let mut oversized = false;
    loop {
        let buffer = match input.fill_buf() {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if buffer.is_empty() {
            return Ok(if oversized {
                Frame::Oversized
            } else if bytes.is_empty() {
                Frame::Eof
            } else {
                Frame::Bytes(bytes)
            });
        }
        let newline = buffer.iter().position(|&byte| byte == b'\n');
        let count = newline.unwrap_or(buffer.len());
        if !oversized {
            if count > limit - bytes.len() {
                oversized = true;
                bytes = Vec::new();
            } else {
                bytes.extend_from_slice(&buffer[..count]);
            }
        }
        input.consume(count + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(if oversized {
                Frame::Oversized
            } else {
                Frame::Bytes(bytes)
            });
        }
    }
}
