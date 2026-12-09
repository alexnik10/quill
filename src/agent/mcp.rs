//! `quill mcp`: an MCP server on stdio that bridges to the running Quill.
//!
//! The catalog, the instructions and the guide come from this binary, so
//! `initialize`, `tools/list` and `resources/list` answer even before Quill
//! runs. `tools/call` and `resources/read` go to Quill over the local socket
//! verbatim, and Quill's answers come back verbatim. The first forwarded
//! request starts Quill when it is not running and waits for its socket.

use super::link::SharedStream;
use super::server::code;
use crate::single_instance::{Connection, Endpoint};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::io::{self, BufRead, BufReader, Write};
use std::sync::{Arc, Mutex};

const LATEST_PROTOCOL: &str = "2025-06-18";
const PROTOCOL_VERSIONS: [&str; 3] = [LATEST_PROTOCOL, "2025-03-26", "2024-11-05"];

type Out = Arc<Mutex<io::Stdout>>;

fn emit(out: &Out, message: &Value) {
    let mut out = crate::locks::lock_or_recover(out);
    let _ = writeln!(out, "{message}");
    let _ = out.flush();
}

fn emit_raw(out: &Out, line: &str) {
    let mut out = crate::locks::lock_or_recover(out);
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn result(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// A failure the agent should read: a tool error for `tools/call`, a
/// JSON-RPC error otherwise.
fn failure(id: &Value, is_tool: bool, message: &str) -> Value {
    if is_tool {
        result(
            id,
            json!({"content": [{"type": "text", "text": message}], "isError": true}),
        )
    } else {
        error(id, code::ACCESS_OFF, message)
    }
}

const LINK_CLOSED: &str = "Quill closed the connection: it quit, or Agent access was turned off. Retry; Quill is started again if needed.";

/// Requests sent to Quill and not yet answered (id → the id and whether it is
/// a tool call), or the link's end. One lock holds both, so a request cannot
/// be filed after the reader drained the map.
enum Waiting {
    Open(HashMap<String, (Value, bool)>),
    Dead,
}

/// The requests waiting for Quill's answer, and a signal for each change,
/// so the bridge can wait for the last answers when stdin closes.
struct Pending {
    waiting: Mutex<Waiting>,
    changed: std::sync::Condvar,
}

impl Pending {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            waiting: Mutex::new(Waiting::Open(HashMap::new())),
            changed: std::sync::Condvar::new(),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Waiting> {
        crate::locks::lock_or_recover(&self.waiting)
    }

    /// Wait until every forwarded request has its answer on stdout, or the
    /// link closed and failed the rest.
    fn wait_answered(&self) {
        let mut waiting = self.lock();
        while matches!(&*waiting, Waiting::Open(map) if !map.is_empty()) {
            waiting = self
                .changed
                .wait(waiting)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
}

impl Waiting {
    /// File a request; false when the link already ended.
    fn file(&mut self, id: &Value, is_tool: bool) -> bool {
        match self {
            Waiting::Open(map) => {
                map.insert(id.to_string(), (id.clone(), is_tool));
                true
            }
            Waiting::Dead => false,
        }
    }

    fn answered(&mut self, id: &Value) {
        if let Waiting::Open(map) = self {
            map.remove(&id.to_string());
        }
    }

    /// End the link and hand back what was still waiting.
    fn end(&mut self) -> Vec<(Value, bool)> {
        match std::mem::replace(self, Waiting::Dead) {
            Waiting::Open(map) => map.into_values().collect(),
            Waiting::Dead => Vec::new(),
        }
    }
}

struct Link {
    send: SharedStream,
    pending: Arc<Pending>,
}

impl Link {
    fn alive(&self) -> bool {
        matches!(*self.pending.lock(), Waiting::Open(_))
    }
}

/// The MCP client's name from `initialize`, which Quill shows in prompts.
static CLIENT_NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn initialize(id: &Value, params: &Value) -> Value {
    let info = params.get("clientInfo");
    if let Some(name) = info
        .and_then(|i| i.get("title"))
        .or_else(|| info.and_then(|i| i.get("name")))
        .and_then(Value::as_str)
    {
        let _ = CLIENT_NAME.set(friendly_client_name(name));
    }
    let asked = params
        .get("protocolVersion")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let version = PROTOCOL_VERSIONS
        .iter()
        .find(|v| **v == asked)
        .copied()
        .unwrap_or(LATEST_PROTOCOL);
    result(
        id,
        json!({
            "protocolVersion": version,
            "capabilities": {"tools": {"listChanged": false}, "resources": {"subscribe": true}},
            "serverInfo": {"name": "quill", "title": "Quill", "version": crate::version::APP},
            "instructions": super::guide::INSTRUCTIONS,
        }),
    )
}

/// "claude-code" → "Claude Code"; names that already look written stay.
fn friendly_client_name(name: &str) -> String {
    if name.contains(' ') || name.chars().any(|c| c.is_ascii_uppercase()) {
        return name.to_string();
    }
    name.split(['-', '_'])
        .filter(|w| !w.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Run the bridge until stdin closes. Returns the process exit code.
pub fn run() -> i32 {
    let out: Out = Arc::new(Mutex::new(io::stdout()));
    let mut link: Option<Link> = None;
    let mut subscribed: BTreeSet<String> = BTreeSet::new();
    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else {
            break;
        };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            emit(&out, &error(&Value::Null, code::PARSE, "Not JSON."));
            continue;
        };
        let Some(id) = message.get("id").cloned() else {
            continue;
        };
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        match message.get("method").and_then(Value::as_str) {
            Some("initialize") => emit(&out, &initialize(&id, &params)),
            Some("ping") => emit(&out, &result(&id, json!({}))),
            Some("tools/list") => emit(
                &out,
                &result(&id, json!({"tools": super::tools::catalog()})),
            ),
            Some("resources/list") => emit(
                &out,
                &result(&id, json!({"resources": super::guide::resources()})),
            ),
            Some("resources/templates/list") => {
                emit(&out, &result(&id, json!({"resourceTemplates": []})))
            }
            Some("resources/read")
                if params.get("uri").and_then(Value::as_str) == Some(super::guide::GUIDE_URI) =>
            {
                if let Some(read) = super::guide::read_resource(super::guide::GUIDE_URI) {
                    emit(&out, &result(&id, read));
                }
            }
            Some(
                method @ ("tools/call"
                | "resources/read"
                | "resources/subscribe"
                | "resources/unsubscribe"),
            ) => forward(
                &out,
                &mut link,
                &mut subscribed,
                &id,
                (method, &params),
                line,
            ),
            Some(other) => emit(
                &out,
                &error(&id, code::NO_METHOD, &format!("Unknown method {other}.")),
            ),
            None => emit(&out, &error(&id, code::INVALID, "Missing method.")),
        }
    }
    // stdin closed (a script piped its requests in): answer what was
    // forwarded before exiting, instead of dropping it.
    if let Some(live) = &link {
        live.pending.wait_answered();
    }
    0
}

/// Id prefix of the subscribe requests the bridge replays on a new link; the
/// agent never sent them, so their answers are not passed on.
const RESUBSCRIBE_ID: &str = "quill-resubscribe-";

/// The `resources/subscribe` lines that restore `subscribed` on a new link.
fn resubscribe_lines(subscribed: &BTreeSet<String>) -> Vec<String> {
    subscribed
        .iter()
        .enumerate()
        .map(|(n, uri)| {
            json!({
                "jsonrpc": "2.0",
                "id": format!("{RESUBSCRIBE_ID}{n}"),
                "method": "resources/subscribe",
                "params": {"uri": uri},
            })
            .to_string()
        })
        .collect()
}

/// Remember or forget the subscription `method` made, after it was sent.
fn note_subscription(subscribed: &mut BTreeSet<String>, method: &str, params: &Value) {
    let Some(uri) = params.get("uri").and_then(Value::as_str) else {
        return;
    };
    match method {
        "resources/subscribe" => {
            subscribed.insert(uri.to_string());
        }
        "resources/unsubscribe" => {
            subscribed.remove(uri);
        }
        _ => {}
    }
}

fn forward(
    out: &Out,
    link: &mut Option<Link>,
    subscribed: &mut BTreeSet<String>,
    id: &Value,
    (method, params): (&str, &Value),
    line: &str,
) {
    let is_tool = method == "tools/call";
    if link.as_ref().is_none_or(|l| !l.alive()) {
        *link = None;
        match open_link(out) {
            Ok(opened) => *link = Some(opened),
            Err(message) => {
                emit(out, &failure(id, is_tool, &message));
                return;
            }
        }
        // The old watcher stopped with its connection: watch again.
        if let Some(live) = link.as_mut() {
            for resubscribe in resubscribe_lines(subscribed) {
                let _ = live
                    .send
                    .write_all(resubscribe.as_bytes())
                    .and_then(|()| live.send.write_all(b"\n"))
                    .and_then(|()| live.send.flush());
            }
        }
    }
    let Some(live) = link.as_mut() else {
        return;
    };
    if !live.pending.lock().file(id, is_tool) {
        emit(out, &failure(id, is_tool, LINK_CLOSED));
        return;
    }
    let sent = live
        .send
        .write_all(line.as_bytes())
        .and_then(|()| live.send.write_all(b"\n"))
        .and_then(|()| live.send.flush());
    if sent.is_err() {
        let mut pending = live.pending.lock();
        for (waiting_id, waiting_tool) in pending.end() {
            emit(
                out,
                &failure(
                    &waiting_id,
                    waiting_tool,
                    "Lost the connection to Quill. Retry.",
                ),
            );
        }
        drop(pending);
        live.pending.changed.notify_all();
    } else {
        note_subscription(subscribed, method, params);
    }
}

fn open_link(out: &Out) -> Result<Link, String> {
    let root = crate::settings::safe_app_root()
        .ok_or_else(|| "Quill's data folder is unavailable on this computer.".to_string())?;
    let endpoint = Endpoint::for_root(&root);
    let stream = super::link::open(
        &root,
        &endpoint,
        true,
        CLIENT_NAME.get().map(String::as_str),
    )
    .map_err(|refused| refused.message())?;
    let send = SharedStream::new(Connection::new(stream));
    let recv = send.clone();
    let pending = Pending::new();
    let reader = {
        let out = out.clone();
        let pending = pending.clone();
        move || relay(recv, &out, &pending)
    };
    crate::thread_guard::spawn_guarded("quill-mcp-relay", reader)
        .map_err(|_| "Could not start the bridge thread. Retry.".to_string())?;
    Ok(Link { send, pending })
}

/// Copy Quill's answers to stdout; when Quill goes away, fail what is still
/// waiting so the agent is never left hanging.
fn relay(recv: SharedStream, out: &Out, pending: &Pending) {
    // An answer is on stdout before its request stops counting as waiting,
    // so `wait_answered` never lets the bridge exit ahead of it.
    let reader = BufReader::new(recv);
    for line in reader.lines() {
        let Ok(line) = line else {
            break;
        };
        if let Ok(answer) = serde_json::from_str::<Value>(&line)
            && let Some(id) = answer.get("id")
        {
            if id.as_str().is_some_and(|s| s.starts_with(RESUBSCRIBE_ID)) {
                continue;
            }
            let mut waiting = pending.lock();
            emit_raw(out, &line);
            waiting.answered(id);
            drop(waiting);
            pending.changed.notify_all();
            continue;
        }
        emit_raw(out, &line);
    }
    let mut waiting = pending.lock();
    for (id, is_tool) in waiting.end() {
        emit(out, &failure(&id, is_tool, LINK_CLOSED));
    }
    drop(waiting);
    pending.changed.notify_all();
}

#[cfg(test)]
mod tests {
    use super::{Waiting, failure, initialize, note_subscription, resubscribe_lines};
    use serde_json::json;
    use std::collections::BTreeSet;

    #[test]
    fn a_new_link_replays_the_subscriptions_the_agent_made() {
        let mut subscribed = BTreeSet::new();
        let params = json!({"uri": "quill://unread"});
        note_subscription(&mut subscribed, "resources/subscribe", &params);
        note_subscription(&mut subscribed, "tools/call", &json!({"uri": "x"}));
        let lines = resubscribe_lines(&subscribed);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("resources/subscribe") && lines[0].contains("quill://unread"));
        note_subscription(&mut subscribed, "resources/unsubscribe", &params);
        assert!(resubscribe_lines(&subscribed).is_empty());
    }

    #[test]
    fn initialize_echoes_a_supported_version_and_orients() {
        let answer = initialize(&json!(1), &json!({"protocolVersion": "2025-03-26"}));
        assert_eq!(answer["result"]["protocolVersion"], "2025-03-26");
        assert!(
            answer["result"]["instructions"]
                .as_str()
                .unwrap_or_default()
                .contains("quill_status")
        );
        let answer = initialize(&json!(1), &json!({"protocolVersion": "1999-01-01"}));
        assert_eq!(answer["result"]["protocolVersion"], "2025-06-18");
    }

    #[test]
    fn a_request_filed_after_the_link_ended_is_refused_not_kept() {
        let mut waiting = Waiting::Open(std::collections::HashMap::new());
        assert!(waiting.file(&json!(1), true));
        assert_eq!(waiting.end().len(), 1);
        assert!(!waiting.file(&json!(2), true));
        assert!(waiting.end().is_empty());
    }

    #[test]
    fn client_names_read_naturally() {
        assert_eq!(super::friendly_client_name("claude-code"), "Claude Code");
        assert_eq!(super::friendly_client_name("Cursor"), "Cursor");
    }

    #[test]
    fn tool_failures_reach_the_model_as_tool_errors() {
        assert_eq!(failure(&json!(3), true, "x")["result"]["isError"], true);
        assert!(failure(&json!(3), false, "x")["error"].is_object());
    }
}
