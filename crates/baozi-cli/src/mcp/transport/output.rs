//! Assemble bounded response frames and publish through a single writer.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use serde_json::value::RawValue;

use super::{ActiveRequests, Job, POLL, Pending, Work};
use crate::mcp::dispatch::compact_receipt;
use crate::mcp::protocol::{Body, INTERNAL_ERROR, Response};

const MAX_BATCH_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const MIN_BATCH_RESPONSE_BYTES: usize = 64 * 1024;
const BATCH_LIMIT_MESSAGE: &str = "MCP batch response byte budget exceeded";
// Covers the compact error envelope, including separators, apart from its raw ID.
const FALLBACK_OVERHEAD: usize = 128;
const OUTPUT_FRAMES: usize = 16;
const DEFERRED_FRAMES: usize = 32;
const DEFERRED_BYTES: usize = 16 * 1024 * 1024;

pub(super) fn batch_budget(input_limit: usize) -> usize {
    input_limit.clamp(MIN_BATCH_RESPONSE_BYTES, MAX_BATCH_RESPONSE_BYTES)
}

pub(super) fn fallback_size(id: Option<&RawValue>, mutation: Option<&str>) -> usize {
    let error = FALLBACK_OVERHEAD.saturating_add(id.map_or(4, |raw| raw.get().len()));
    let Some(key) = mutation else { return error };
    // Measure both JSON layers, including escaped request IDs and the longest possible head.
    let head = baozi::session::SessionHead {
        store_instance_id: "f".repeat(64),
        commit_seq: u64::MAX,
        recipe_rev: Some("f".repeat(64)),
        head_commit: Some("f".repeat(64)),
    };
    let response = Response::new(
        id.map(ToOwned::to_owned),
        compact_receipt(key, &head, false),
    );
    error.max(
        serde_json::to_vec(&response)
            .expect("compact receipt")
            .len()
            + 1,
    )
}

impl Work {
    pub(super) fn encode(
        self,
        active: &ActiveRequests,
        limit: usize,
        mut resolve: impl FnMut(&Job) -> Body,
    ) -> io::Result<Option<Vec<u8>>> {
        if self.items.is_empty() || active.stopped() {
            return Ok(None);
        }
        let mut resolve_item = |item| match item {
            Pending::Response(response) => response,
            Pending::Job(job) => {
                let body = resolve(&job);
                active.finish(&job.key);
                Response::new(Some(job.id), body)
            }
        };
        if !self.batch {
            let response = resolve_item(self.items.into_iter().next().expect("nonempty work"));
            return Ok((!active.stopped())
                .then(|| serde_json::to_vec(&response))
                .transpose()?);
        }
        let items: Vec<_> = self
            .items
            .into_iter()
            .map(|item| {
                let id = item.mutation_id();
                let reserve = item.reserve(id.as_deref());
                (item, id, reserve)
            })
            .collect();
        let mut reserve = items.iter().map(|(_, _, size)| *size).sum::<usize>();
        let mut frame = BoundedFrame {
            bytes: Vec::new(),
            limit,
        };
        frame.write_all(b"[")?;
        for (index, (item, mutation, size)) in items.into_iter().enumerate() {
            if active.stopped() {
                return Ok(None);
            }
            reserve -= size;
            if index > 0 {
                frame.write_all(b",")?;
            }
            let mut response = resolve_item(item);
            // Reserve space for all remaining compact replies and the closing bracket.
            let start = frame.bytes.len();
            frame.limit = limit - reserve - 1;
            while let Err(error) = serde_json::to_writer(&mut frame, &response) {
                if error.io_error_kind() != Some(io::ErrorKind::FileTooLarge) {
                    return Err(error.into());
                }
                frame.bytes.truncate(start);
                if let Body::Result {
                    result,
                    committed_head,
                } = &mut response.body
                {
                    if let Some(content) = result
                        .get_mut("content")
                        .and_then(serde_json::Value::as_array_mut)
                        && content.len() > 1
                    {
                        let stripped = content.len() - 1;
                        content.truncate(1);
                        if let Some(text_val) = content[0].get_mut("text")
                            && let Some(raw) = text_val.as_str()
                            && let Ok(mut meta) = serde_json::from_str::<serde_json::Value>(raw)
                            && meta.is_object()
                        {
                            let prev_omitted = meta
                                .get("inline_images")
                                .and_then(|v| v.get("omitted"))
                                .and_then(serde_json::Value::as_u64)
                                .unwrap_or(0);
                            meta["inline_images"] = serde_json::json!({
                                "truncated": true,
                                "attached": 0,
                                "omitted": prev_omitted.saturating_add(stripped as u64),
                            });
                            if let Ok(updated) = serde_json::to_string(&meta) {
                                *text_val = serde_json::Value::String(updated);
                            }
                        }
                        continue;
                    }
                    if let Some(head) = committed_head.take()
                        && let Some(id) = mutation.as_deref()
                    {
                        response.body = compact_receipt(id, &head, result["isError"] == true);
                        continue;
                    }
                }
                response.body = Body::error(INTERNAL_ERROR, BATCH_LIMIT_MESSAGE);
                serde_json::to_writer(&mut frame, &response)?;
                break;
            }
            frame.limit = limit;
        }
        frame.write_all(b"]")?;
        Ok((!active.stopped()).then_some(frame.bytes))
    }
}

struct BoundedFrame {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for BoundedFrame {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.bytes.len()) {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let needed = self.bytes.len() + bytes.len();
        if needed > self.bytes.capacity() {
            let capacity = self
                .bytes
                .capacity()
                .saturating_mul(2)
                .max(1024)
                .max(needed)
                .min(self.limit);
            self.bytes
                .try_reserve_exact(capacity - self.bytes.len())
                .map_err(io::Error::other)?;
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct Outbound {
    bytes: Vec<u8>,
    written: Option<SyncSender<()>>,
}

#[derive(Default)]
struct DeferredReplies {
    frames: VecDeque<Outbound>,
    bytes: usize,
}

impl DeferredReplies {
    fn push(&mut self, frame: Outbound) -> io::Result<()> {
        if self.frames.len() == DEFERRED_FRAMES || frame.bytes.len() > DEFERRED_BYTES - self.bytes {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "MCP deferred reply budget exceeded",
            ));
        }
        self.bytes += frame.bytes.len();
        self.frames.push_back(frame);
        Ok(())
    }

    fn pop(&mut self) -> Option<Outbound> {
        let frame = self.frames.pop_front()?;
        self.bytes -= frame.bytes.len();
        Some(frame)
    }
}

#[derive(Clone)]
pub(super) struct Output {
    sender: SyncSender<Outbound>,
    deferred: Arc<Mutex<DeferredReplies>>,
    active: Arc<ActiveRequests>,
}

impl Output {
    pub(super) fn start(active: &Arc<ActiveRequests>) -> io::Result<(Self, JoinHandle<()>)> {
        let (sender, receiver) = mpsc::sync_channel(OUTPUT_FRAMES);
        let deferred = Arc::new(Mutex::new(DeferredReplies::default()));
        let writer_deferred = deferred.clone();
        let writer_active = active.clone();
        let writer = thread::Builder::new()
            .name("baozi-mcp-stdout".into())
            .spawn(move || {
                let mut stdout = io::stdout().lock();
                while let Some(frame) = next_frame(&receiver, &writer_deferred) {
                    if writer_active.stopped() {
                        break;
                    }
                    if let Err(error) = stdout
                        .write_all(&frame.bytes)
                        .and_then(|()| stdout.write_all(b"\n"))
                        .and_then(|()| stdout.flush())
                    {
                        writer_active.output_failed(error);
                        break;
                    }
                    if let Some(written) = frame.written {
                        let _ = written.send(());
                    }
                }
            })?;
        Ok((
            Self {
                sender,
                deferred,
                active: active.clone(),
            },
            writer,
        ))
    }

    pub(super) fn immediate(&self, bytes: Vec<u8>) {
        if self.active.stopped() {
            return;
        }
        // Poll once. When stdout is paused and the channel fills, defer replies
        // so the reader can keep processing cancellation and lifecycle messages.
        let mut frame = Outbound {
            bytes,
            written: None,
        };
        let mut deferred = self.deferred.lock().expect("deferred reply lock");
        if deferred.frames.is_empty() {
            match self.sender.try_send(frame) {
                Ok(()) => return,
                Err(TrySendError::Full(returned)) => frame = returned,
                Err(TrySendError::Disconnected(_)) => {
                    self.writer_disconnected();
                    return;
                }
            }
        }
        let result = deferred.push(frame);
        drop(deferred);
        // A peer that keeps requesting replies past both bounds must reconnect.
        if let Err(error) = result {
            self.active.output_failed(error);
        }
    }

    pub(super) fn work(&self, bytes: Vec<u8>) {
        let (written, receiver) = mpsc::sync_channel(1);
        if self.submit(Outbound {
            bytes,
            written: Some(written),
        }) {
            // Do not start further work until this frame has reached stdout.
            // This wait is independent of stdin and is interruptible even if
            // the writer is stuck in a blocking kernel write.
            while !self.active.stopped() {
                match receiver.recv_timeout(POLL) {
                    Ok(()) => break,
                    Err(RecvTimeoutError::Timeout) => (),
                    Err(RecvTimeoutError::Disconnected) => {
                        self.writer_disconnected();
                        break;
                    }
                }
            }
        }
    }

    fn submit(&self, mut frame: Outbound) -> bool {
        while !self.active.stopped() {
            match self.sender.try_send(frame) {
                Ok(()) => return true,
                Err(TrySendError::Full(returned)) => {
                    frame = returned;
                    thread::sleep(POLL);
                }
                Err(TrySendError::Disconnected(_)) => {
                    self.writer_disconnected();
                    return false;
                }
            }
        }
        false
    }

    fn writer_disconnected(&self) {
        if !self.active.stopped() {
            self.active
                .output_failed(io::Error::other("MCP writer disconnected"));
        }
    }
}

fn next_frame(
    receiver: &Receiver<Outbound>,
    deferred: &Mutex<DeferredReplies>,
) -> Option<Outbound> {
    let ready = {
        let mut deferred = deferred.lock().expect("deferred reply lock");
        receiver.try_recv().ok().or_else(|| deferred.pop())
    };
    // If both queues are empty, the next immediate reply uses the channel and
    // wakes the writer. Keep the deferred lock free while reading or writing I/O.
    ready.or_else(|| receiver.recv().ok())
}
