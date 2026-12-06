//! Bound stdio admission and keep transport control messages off the worker queue.

use std::collections::BTreeMap;
use std::io::{self, BufRead};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use baozi::session::{CancellationToken, Session, SessionControl};
use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{json, value::RawValue};

use super::dispatch::{self, Method};
use super::protocol::{
    Body, INTERNAL_ERROR, INVALID_PARAMS, INVALID_REQUEST, IdKey, Request, Response,
};
use super::roots::AuthorizedRoots;

mod output;
use output::{Output, batch_budget, fallback_size};

const MAX_BATCH_ITEMS: usize = 32;
const MAX_PENDING_JOBS: usize = 32;
const POLL: Duration = Duration::from_millis(25);

#[derive(Default)]
pub(super) struct ActiveRequests {
    interrupt: CancellationToken,
    output_closed: AtomicBool,
    output_error: Mutex<Option<io::Error>>,
    tokens: Mutex<BTreeMap<IdKey, CancellationToken>>,
}

impl ActiveRequests {
    pub(super) fn interrupt(&self) {
        self.interrupt.cancel();
        self.cancel_all();
    }

    pub(super) fn interrupted(&self) -> bool {
        self.interrupt.is_cancelled()
    }

    pub(super) fn interrupt_token(&self) -> CancellationToken {
        self.interrupt.clone()
    }

    fn stopped(&self) -> bool {
        self.interrupted() || self.output_closed.load(Ordering::Acquire)
    }

    fn output_failed(&self, error: io::Error) {
        let mut failure = self.output_error.lock().expect("output error lock");
        if failure.is_none() {
            *failure = Some(error);
        }
        self.output_closed.store(true, Ordering::Release);
        drop(failure);
        self.cancel_all();
    }

    fn output_result(&self) -> io::Result<()> {
        self.output_error
            .lock()
            .expect("output error lock")
            .take()
            .map_or(Ok(()), Err)
    }

    fn cancel_all(&self) {
        for token in self.tokens.lock().expect("request map lock").values() {
            token.cancel();
        }
    }

    fn available(&self) -> usize {
        MAX_PENDING_JOBS - self.tokens.lock().expect("request map lock").len()
    }

    fn register(&self, id: IdKey) -> Option<CancellationToken> {
        let mut tokens = self.tokens.lock().expect("request map lock");
        let std::collections::btree_map::Entry::Vacant(entry) = tokens.entry(id) else {
            return None;
        };
        let token = CancellationToken::new();
        if self.stopped() {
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

impl Pending {
    fn id(&self) -> Option<&RawValue> {
        match self {
            Self::Response(response) => response.id(),
            Self::Job(job) => Some(&job.id),
        }
    }
}

struct Work {
    batch: bool,
    items: Vec<Pending>,
}

impl Work {
    fn has_jobs(&self) -> bool {
        self.items
            .iter()
            .any(|item| matches!(item, Pending::Job(_)))
    }
}

pub(super) fn serve(
    session: &Session,
    control: &SessionControl,
    roots: &AuthorizedRoots,
    active: &Arc<ActiveRequests>,
    limit: usize,
) -> io::Result<()> {
    let (output, writer) = Output::start(active)?;
    // Every enqueued frame contains at least one registered job. The item-count
    // admission check therefore also bounds the number of queued frames.
    let (sender, receiver) = mpsc::sync_channel(MAX_PENDING_JOBS);
    let reader_output = output.clone();
    let reader_active = active.clone();
    let reader = std::thread::Builder::new()
        .name("baozi-mcp-stdin".into())
        .spawn(move || {
            read_loop(
                io::stdin().lock(),
                limit,
                &reader_output,
                &reader_active,
                sender,
            )
        })?;

    // Normal stdin EOF drains accepted work. A failed output pipe instead cancels
    // active work and prevents queued mutations from starting.
    while !active.stopped() {
        match receiver.recv_timeout(POLL) {
            Ok(work) => {
                let bytes = work.encode(active, batch_budget(limit), |job| {
                    let control = SessionControl {
                        cancellation: job.token.clone(),
                        ..control.clone()
                    };
                    dispatch::execute(job.method, job.params.as_deref(), session, &control, roots)
                })?;
                if let Some(bytes) = bytes {
                    output.work(bytes);
                }
            }
            Err(RecvTimeoutError::Timeout) => (),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    drop(output);
    // On cancellation there may be no EOF and the writer may be blocked in the
    // OS. Never join either I/O thread until it is safe to do so.
    if active.stopped() {
        return active.output_result();
    }
    let read_result = reader
        .join()
        .map_err(|_| io::Error::other("MCP reader panicked"))?;
    while !writer.is_finished() && !active.stopped() {
        std::thread::sleep(POLL);
    }
    if active.stopped() {
        return active.output_result();
    }
    writer
        .join()
        .map_err(|_| io::Error::other("MCP writer panicked"))?;
    read_result
}

fn read_loop(
    mut stdin: impl BufRead,
    limit: usize,
    output: &Output,
    active: &ActiveRequests,
    sender: SyncSender<Work>,
) -> io::Result<()> {
    let mut lifecycle = Lifecycle::Uninitialized;
    let response_budget = batch_budget(limit);
    while !active.stopped() {
        let bytes = match read_frame(&mut stdin, limit)? {
            Frame::Eof => return Ok(()),
            Frame::Bytes(bytes) => bytes,
            Frame::Oversized => {
                output.immediate(serde_json::to_vec(&Response::error(
                    None,
                    INVALID_REQUEST,
                    "JSON-RPC frame exceeds the byte limit",
                ))?);
                continue;
            }
        };
        if active.stopped() {
            break;
        }
        let work = match decode(&bytes, active, &mut lifecycle, response_budget) {
            Ok(work) => work,
            Err(response) => {
                output.immediate(serde_json::to_vec(&response)?);
                continue;
            }
        };
        if work.has_jobs() {
            match sender.try_send(work) {
                Ok(()) => (),
                // Admission already counted all pending jobs, so this cannot
                // occur with an open receiver; fail safely if that changes.
                Err(TrySendError::Full(work)) => {
                    if let Some(bytes) = work.encode(active, response_budget, |_| {
                        Body::error(INTERNAL_ERROR, "MCP request queue is full")
                    })? {
                        output.immediate(bytes);
                    }
                }
                Err(TrySendError::Disconnected(_)) => return Ok(()),
            }
        } else if let Some(bytes) = work.encode(active, response_budget, |_| {
            unreachable!("immediate frame contains no jobs")
        })? {
            output.immediate(bytes);
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Lifecycle {
    Uninitialized,
    AwaitingInitialized { protocol_version: &'static str },
    Ready { protocol_version: &'static str },
}

impl Lifecycle {
    fn accepts_batch(self) -> bool {
        match self {
            Self::Uninitialized => true,
            Self::AwaitingInitialized { protocol_version } | Self::Ready { protocol_version } => {
                protocol_version == "2025-03-26"
            }
        }
    }
}

// Do not deserialize arbitrary-length arrays into a Vec before checking the
// item limit. The original raw frame has already been validated as JSON.
struct Batch<'a>(Vec<&'a RawValue>);

impl<'de> Deserialize<'de> for Batch<'de> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BatchVisitor;
        impl<'de> Visitor<'de> for BatchVisitor {
            type Value = Batch<'de>;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(
                    formatter,
                    "a JSON-RPC batch with at most {MAX_BATCH_ITEMS} items"
                )
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut items = Vec::new();
                while let Some(raw) = seq.next_element::<&RawValue>()? {
                    if items.len() == MAX_BATCH_ITEMS {
                        return Err(de::Error::custom("MCP batch item limit exceeded"));
                    }
                    items.push(raw);
                }
                Ok(Batch(items))
            }
        }
        deserializer.deserialize_seq(BatchVisitor)
    }
}

type Parsed<'a> = Result<(Request<'a>, Option<IdKey>), Response>;

fn decode(
    bytes: &[u8],
    active: &ActiveRequests,
    lifecycle: &mut Lifecycle,
    response_budget: usize,
) -> Result<Work, Response> {
    let raw: &RawValue =
        serde_json::from_slice(bytes).map_err(|_| Response::error(None, -32700, "invalid JSON"))?;
    let batch = raw.get().starts_with('[');
    let parsed: Vec<Parsed<'_>> = if batch {
        if !lifecycle.accepts_batch() {
            return Err(Response::error(
                None,
                INVALID_REQUEST,
                "the negotiated MCP version does not support batches",
            ));
        }
        let Batch(values) = serde_json::from_str(raw.get()).map_err(|_| {
            Response::error(None, INVALID_REQUEST, "invalid or oversized MCP batch")
        })?;
        if values.is_empty() {
            return Err(Response::error(None, INVALID_REQUEST, "empty batch"));
        }
        values.into_iter().map(Request::parse).collect()
    } else {
        vec![Request::parse(raw)]
    };
    if batch {
        // Reserve enough bytes to echo every response ID with a compact error
        // even if all successful results exceed the cumulative byte budget.
        let reserve = parsed
            .iter()
            .map(|item| match item {
                Ok((request, _)) => request.id.map_or(0, |id| fallback_size(Some(id))),
                Err(error) => fallback_size(error.id()),
            })
            .fold(2usize, usize::saturating_add);
        if reserve > response_budget {
            return Err(Response::error(
                None,
                INVALID_REQUEST,
                "MCP batch response IDs exceed the byte budget",
            ));
        }
    }
    let jobs = parsed.iter().filter(|item| matches!(item, Ok((request, Some(_))) if matches!(request.method.as_ref(), "tools/list" | "tools/call"))).count();
    if jobs > active.available() {
        return Err(if batch {
            Response::error(
                None,
                INVALID_REQUEST,
                "MCP batch exceeds the pending job limit",
            )
        } else {
            let id = parsed[0].as_ref().ok().and_then(|(request, _)| request.id);
            Response::error(id, INTERNAL_ERROR, "MCP request queue is full")
        });
    }
    let items = parsed
        .into_iter()
        .filter_map(|item| prepare(item, batch, active, lifecycle))
        .collect();
    Ok(Work { batch, items })
}

fn prepare(
    parsed: Parsed<'_>,
    batch: bool,
    active: &ActiveRequests,
    lifecycle: &mut Lifecycle,
) -> Option<Pending> {
    let (request, key) = match parsed {
        Ok(result) => result,
        Err(response) => return Some(Pending::Response(response)),
    };
    let Some((id, key)) = request.id.zip(key) else {
        match request.method.as_ref() {
            "notifications/cancelled" => cancel(request.params, active),
            "notifications/initialized"
                if request.params.is_none_or(|raw| raw.get().starts_with('{')) =>
            {
                if let Lifecycle::AwaitingInitialized { protocol_version } = *lifecycle {
                    *lifecycle = Lifecycle::Ready { protocol_version };
                }
            }
            _ => (),
        }
        return None;
    };
    let error = |code, message| Some(Pending::Response(Response::error(Some(id), code, message)));
    let method = match request.method.as_ref() {
        "initialize" => {
            if batch {
                return error(INVALID_REQUEST, "initialize must be sent on its own");
            }
            if !matches!(lifecycle, Lifecycle::Uninitialized) {
                return error(INVALID_REQUEST, "session is already initialized");
            }
            let Some((protocol_version, body)) = dispatch::initialize(request.params) else {
                return error(
                    INVALID_PARAMS,
                    "initialize requires protocolVersion, capabilities and clientInfo (name and version)",
                );
            };
            *lifecycle = Lifecycle::AwaitingInitialized { protocol_version };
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
    if !matches!(lifecycle, Lifecycle::Ready { .. }) {
        return error(
            INVALID_REQUEST,
            "complete initialization before requesting tools",
        );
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
