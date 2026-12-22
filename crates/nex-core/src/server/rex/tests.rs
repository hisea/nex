//! End to end: a real server, real programs in pseudo-terminals, and a
//! minimal Rex control client over a WebSocket to the local TCP listener.

use super::*;
use crate::server::{ServerConfig, start};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// Runs `script` in a shell. Scripts use `;` and `sleep`, which cmd.exe does
/// not understand, so Windows runs them in PowerShell (`sleep` is its alias for
/// `Start-Sleep`).
fn shell_command(script: &str) -> Vec<String> {
    #[cfg(windows)]
    {
        vec!["powershell.exe".into(), "-NoLogo".into(), "-NoProfile".into(), "-Command".into(), script.into()]
    }
    #[cfg(not(windows))]
    {
        vec!["/bin/sh".into(), "-c".into(), script.into()]
    }
}

/// Prints `marker`, then keeps a shell reading input so text written to the
/// pane is echoed. Unix terminals echo input even while `sleep` runs; a Windows
/// pseudo console only echoes what a program reads, so Windows stays in an
/// interactive cmd.exe.
fn ready_shell(marker: &str) -> Vec<String> {
    #[cfg(windows)]
    {
        vec!["cmd.exe".into(), "/Q".into(), "/K".into(), format!("echo {marker}")]
    }
    #[cfg(not(windows))]
    {
        shell_command(&format!("echo {marker}; sleep 30"))
    }
}

fn interactive_command() -> Vec<String> {
    #[cfg(windows)]
    {
        vec!["cmd.exe".into(), "/Q".into()]
    }
    #[cfg(not(windows))]
    {
        vec!["/bin/sh".into()]
    }
}

fn test_server(rex_listen: Vec<String>) -> crate::server::ServerHandle {
    start(ServerConfig {
        publish_endpoint: false,
        initial_session: false,
        token: Some("t".into()),
        rex_listen,
        ..ServerConfig::default()
    })
    .unwrap()
}

struct Ws {
    stream: TcpStream,
    buf: Vec<u8>,
    next_id: u32,
}

impl Ws {
    fn connect(addr: &str) -> Ws {
        let mut ws = Self::connect_path(addr, "/api/control", PROTOCOL);
        ws.send_text(
            &json!({
                "type": "hello",
                "client": { "kind": "cli", "platform": "macos", "name": "rex", "version": "test" },
                "api_revision": API_REVISION,
            })
            .to_string(),
        );
        let welcome = ws.read_json().unwrap();
        assert_eq!(welcome["type"], "welcome");
        assert_eq!(welcome["protocol"], PROTOCOL);
        assert_eq!(welcome["api_revision"], API_REVISION);
        assert!(welcome["client"]["id"].as_str().unwrap().starts_with("client:"));
        ws
    }

    fn connect_path(addr: &str, path: &str, protocol: &str) -> Ws {
        let mut stream = TcpStream::connect(addr).unwrap();
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: rex\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: {protocol}\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut buf = Vec::new();
        let mut byte = [0u8; 1];
        while !buf.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            buf.push(byte[0]);
        }
        let head = String::from_utf8(buf).unwrap();
        assert!(head.starts_with("HTTP/1.1 101"), "{head}");
        assert!(head.to_ascii_lowercase().contains(&format!("sec-websocket-protocol: {}", protocol.to_ascii_lowercase())), "{head}");
        Ws { stream, buf: Vec::new(), next_id: 0 }
    }

    fn send_text(&mut self, text: &str) {
        self.try_send_text(text).unwrap();
    }

    fn send_binary(&mut self, data: &[u8]) {
        self.send_frame(2, data).unwrap();
    }

    fn try_send_text(&mut self, text: &str) -> io::Result<()> {
        self.send_frame(1, text.as_bytes())
    }

    fn send_frame(&mut self, opcode: u8, data: &[u8]) -> io::Result<()> {
        let mut frame = Vec::new();
        frame.push(0x80 | opcode);
        let len = data.len();
        if len < 126 {
            frame.push(0x80 | len as u8);
        } else if len <= u16::MAX as usize {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
        let mask = [1u8, 2, 3, 4];
        frame.extend_from_slice(&mask);
        frame.extend(data.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.stream.write_all(&frame)
    }

    fn read_byte(&mut self) -> Option<u8> {
        if let Some(b) = self.buf.first().copied() {
            self.buf.remove(0);
            return Some(b);
        }
        let mut b = [0u8; 1];
        self.stream.read_exact(&mut b).ok().map(|_| b[0])
    }

    fn read_exact(&mut self, n: usize) -> Option<Vec<u8>> {
        let mut out = Vec::with_capacity(n);
        while out.len() < n {
            let b = self.read_byte()?;
            out.push(b);
        }
        Some(out)
    }

    fn read_frame(&mut self) -> Option<(u8, Vec<u8>)> {
        loop {
            let h = self.read_exact(2)?;
            let opcode = h[0] & 0x0f;
            let mut len = u64::from(h[1] & 0x7f);
            if len == 126 {
                let b = self.read_exact(2)?;
                len = u64::from(u16::from_be_bytes([b[0], b[1]]));
            } else if len == 127 {
                let b = self.read_exact(8)?;
                len = u64::from_be_bytes(b.try_into().unwrap());
            }
            let payload = self.read_exact(len as usize)?;
            if opcode == 8 {
                return None;
            }
            if opcode == 9 {
                let _ = self.send_frame(10, &payload);
                continue;
            }
            if opcode == 10 {
                continue;
            }
            return Some((opcode, payload));
        }
    }

    fn read_json(&mut self) -> Option<Value> {
        loop {
            let (opcode, payload) = self.read_frame()?;
            if opcode == 1 {
                let value: Value = serde_json::from_slice(&payload).ok()?;
                return Some(value);
            }
        }
    }

    fn request(&mut self, method: &str, payload: Value) -> Result<Value, Value> {
        self.next_id += 1;
        let id = format!("test-{}", self.next_id);
        let mut req = json!({ "type": "request", "id": id, "method": method });
        if !payload.is_null() {
            req["payload"] = payload;
        }
        self.send_text(&req.to_string());
        loop {
            let msg = self.read_json().expect("connection closed before reply");
            if msg["type"] == "response" && msg["id"] == id {
                if let Some(err) = msg.get("error") {
                    return Err(err.clone());
                }
                return Ok(msg.get("payload").cloned().unwrap_or(Value::Null));
            }
        }
    }

    fn req(&mut self, method: &str, payload: Value) -> Value {
        self.request(method, payload).unwrap_or_else(|err| panic!("{method} failed: {err}"))
    }
}

fn decode_ticket(ticket: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0u32;
    for c in ticket.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return out,
        };
        buf = (buf << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    out
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

fn count_bytes(haystack: &[u8], needle: &[u8]) -> usize {
    haystack.windows(needle.len()).filter(|window| *window == needle).count()
}

fn collect_stream(data: &mut Ws, stream: &mut Vec<u8>, predicate: impl Fn(&[u8]) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        let Some((opcode, payload)) = data.read_frame() else {
            break;
        };
        if opcode == 2 {
            stream.extend_from_slice(&payload);
            if predicate(stream) {
                return;
            }
        }
    }
    panic!("timed out waiting for stream data; tail: {:?}", String::from_utf8_lossy(&stream[stream.len().saturating_sub(400)..]));
}

fn wait_for_format(ws: &mut Ws, session_id: &str, block_id: &str, needle: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let value = ws.req(
            "block.method",
            json!({
                "session_id": session_id,
                "block_id": block_id,
                "method": "format",
                "args": { "format": "text", "max_bytes": 983040 },
            }),
        );
        let content = value["content"].as_str().unwrap_or("").to_owned();
        if content.contains(needle) {
            return content;
        }
        if Instant::now() >= deadline {
            panic!("timed out waiting for {needle:?}; last content: {content:?}");
        }
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn rex_client_shares_sessions_with_nex_clients() {
    let h = test_server(vec!["127.0.0.1:0".into()]);
    let addr = h.rex_endpoints[0].clone();
    let mut rex = Ws::connect(&addr);

    let list = rex.req("session.list", Value::Null);
    assert_eq!(list["sessions"], json!([]));

    let created = rex.req(
        "session.create",
        json!({
            "label": "demo",
            "initial_windows": [{
                "layout": {
                    "block": {
                        "flavor": "com.superlogical.terminal.shell",
                        "options": { "command": ready_shell("rex-ready") }
                    }
                }
            }]
        }),
    );
    let sid = created["session_id"].as_str().unwrap().to_owned();
    assert!(sid.starts_with("session:"));
    let wid = created["initial_windows"][0]["window_id"].as_str().unwrap().to_owned();
    let bid = created["initial_windows"][0]["block_ids"][0].as_str().unwrap().to_owned();
    assert!(wid.starts_with("window:"));
    assert!(bid.starts_with("block:"));

    let boot = rex.req("session.bootstrap", json!({ "event_scope": "session" }));
    assert_eq!(boot["attach_all"]["sessions"][0]["session_id"], sid.as_str());
    assert_eq!(boot["selected_session"]["session"]["session_id"], sid.as_str());
    assert!(boot["server_status"]["api_revision"].as_u64().is_some());
    assert_eq!(boot["data_tickets"], json!([]));
    let boot = rex.req(
        "session.bootstrap",
        json!({ "event_scope": "session", "attach_session_ids": [sid], "data_tickets": [] }),
    );
    assert_eq!(boot["attached_sessions"][0]["session"]["session_id"], sid.as_str());
    assert_eq!(boot["selected_session"], Value::Null);

    // A normal Nex client sees the session created through Rex.
    let (tx, rx) = channel();
    let nex = crate::client::Connection::connect(h.address(), "t", "nex-test", move |ev| {
        if let crate::client::ClientEvent::Message(msg) = ev {
            let _ = tx.send(msg);
        }
    })
    .unwrap();
    let sid_num = parse_id("session", &sid).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(ServerMsg::Model(model)) = rx.recv_timeout(Duration::from_millis(100))
            && let Some(session) = model.session(sid_num)
            && session.name == "demo"
        {
            break;
        }
        assert!(Instant::now() < deadline, "Nex client did not see the Rex session");
    }
    drop(nex);

    let resolved = rex.req("target.resolve", json!({ "kinds": ["session"], "queries": ["demo"] }));
    assert_eq!(resolved["results"][0]["status"], "resolved");
    assert_eq!(resolved["results"][0]["target"]["session_id"], sid.as_str());
    let blocks = rex.req(
        "target.resolve",
        json!({
            "kinds": ["block"],
            "queries": [""],
            "scope": { "session": "demo" }
        }),
    );
    assert_eq!(blocks["results"][0]["status"], "resolved", "{blocks}");
    assert_eq!(blocks["results"][0]["target"]["block_id"], bid.as_str());

    let attached = rex.req("session.attach", json!({ "session_id": sid }));
    assert!(attached["view"]["windows"].as_array().is_some_and(|w| w.len() == 1));
    assert_eq!(attached["view"]["windows"][0]["layers"][0]["kind"], "tiled");

    let described = rex.req("session.describe_block", json!({ "session_id": sid, "block_id": bid }));
    assert_eq!(described["block"]["block_id"], bid.as_str());
    assert!(described["api"]["methods"].get("format").is_some());

    let content = wait_for_format(&mut rex, &sid, &bid, "rex-ready");
    assert!(content.contains("rex-ready"));

    let written = rex.req(
        "block.method",
        json!({
            "session_id": sid,
            "block_id": bid,
            "method": "write",
            "args": { "data": "echo typed-from-rex\r" }
        }),
    );
    assert!(written["bytes_written"].as_u64().unwrap() > 0);
    wait_for_format(&mut rex, &sid, &bid, "typed-from-rex");

    // `rex send --submit` uses the terminal input method.
    let input = rex.req(
        "block.method",
        json!({
            "session_id": sid,
            "block_id": bid,
            "method": "input",
            "args": { "parts": [
                { "paste": "echo submitted-from-rex" },
                { "key": "enter" }
            ] }
        }),
    );
    assert!(input["bytes_written"].as_u64().unwrap() > 0);

    // New window and split map onto Nex tabs and panes.
    let second = rex.req(
        "session.new_window",
        json!({
            "session_id": sid,
            "layout": { "block": { "options": { "command": shell_command("echo second-window; sleep 30") } } }
        }),
    );
    let wid2 = second["window_id"].as_str().unwrap().to_owned();
    let bid2 = second["block_ids"][0].as_str().unwrap().to_owned();
    assert_ne!(wid2, wid);
    let scoped = rex.req(
        "target.resolve",
        json!({
            "kinds": ["block"],
            "queries": [""],
            "scope": { "session": "demo", "window": "2" }
        }),
    );
    assert_eq!(scoped["results"][0]["status"], "resolved", "{scoped}");
    assert_eq!(scoped["results"][0]["target"]["block_id"], bid2.as_str());

    let split = rex.req(
        "session.new_split",
        json!({
            "session_id": sid,
            "anchor_id": bid2,
            "direction": "vertical",
            "side": "after",
            "layout": { "block": { "options": { "command": shell_command("echo split-block; sleep 30") } } },
            "focus": true
        }),
    );
    let bid3 = split["block_ids"][0].as_str().unwrap().to_owned();
    assert!(split["split_ids"][0].as_str().unwrap().starts_with("split:"));
    let view = rex.req("session.view", json!({ "session_id": sid }));
    assert_eq!(view["windows"].as_array().unwrap().len(), 2);
    let layer = &view["windows"][1]["layers"][0];
    assert_eq!(layer["blocks"].as_array().unwrap().len(), 2);
    assert!(layer["layout"].get("split").is_some(), "{layer}");

    // Relabel, close and destroy.
    let renamed = rex.req("session.set_label", json!({ "session_id": sid, "label": "renamed" }));
    assert!(renamed["revision"].as_u64().is_some());
    let relabeled = rex.req("session.set_block_label", json!({ "session_id": sid, "block_id": bid3, "label": "logs" }));
    assert!(relabeled["revision"].as_u64().is_some());
    let closed = rex.req("block.close", json!({ "session_id": sid, "block_id": bid3 }));
    assert_eq!(closed["block_id"], bid3.as_str());

    let clients = rex.req("session.list_clients", json!({ "session_id": sid }));
    assert!(!clients["clients"].as_array().unwrap().is_empty());

    let destroyed = rex.req("session.destroy", json!({ "session_id": sid }));
    assert!(destroyed.as_object().is_some());
    let list = rex.req("session.list", Value::Null);
    assert_eq!(list["sessions"], json!([]));
    h.shutdown();
}

#[test]
fn rex_errors_and_message_limits() {
    let h = test_server(vec!["127.0.0.1:0".into()]);
    let addr = h.rex_endpoints[0].clone();
    let mut rex = Ws::connect(&addr);
    let err = rex.request("nope.method", json!({})).unwrap_err();
    assert_eq!(err["code"], "method_not_found");
    assert_eq!(err["status"], 404);

    let missing = "session:00000000-0000-4000-8000-0000000000ff";
    let err = rex.request("session.view", json!({ "session_id": missing })).unwrap_err();
    assert_eq!(err["code"], "session_not_found");
    assert_eq!(err["status"], 404);

    let bad = rex.request("session.view", json!({ "session_id": "nope" })).unwrap_err();
    assert_eq!(bad["code"], "bad_request");
    assert_eq!(bad["status"], 400);

    // The connection stays usable after a bad request.
    assert_eq!(rex.req("session.list", Value::Null)["sessions"], json!([]));

    // Malformed JSON closes that connection, and the server keeps accepting.
    let mut bad_json = Ws::connect(&addr);
    bad_json.send_text("{not json");
    assert!(bad_json.read_json().is_none());
    let mut after_bad = Ws::connect(&addr);
    assert_eq!(after_bad.req("session.list", Value::Null)["sessions"], json!([]));

    // An oversized message is rejected and does not stop the listener.
    let mut huge = Ws::connect(&addr);
    let big = "x".repeat(MAX_MESSAGE + 1);
    let _ = huge.try_send_text(&big);
    assert!(huge.read_json().is_none());
    let mut after_huge = Ws::connect(&addr);
    assert_eq!(after_huge.req("session.list", Value::Null)["sessions"], json!([]));
    h.shutdown();
}

#[test]
fn non_loopback_rex_tcp_needs_explicit_anonymous_flag() {
    let err = start(ServerConfig {
        publish_endpoint: false,
        initial_session: false,
        token: Some("t".into()),
        rex_listen: vec!["0.0.0.0:0".into()],
        ..ServerConfig::default()
    })
    .err()
    .expect("non-loopback listener must be refused");
    assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);

    let h = start(ServerConfig {
        publish_endpoint: false,
        initial_session: false,
        token: Some("t".into()),
        rex_listen: vec!["0.0.0.0:0".into()],
        rex_allow_anonymous: true,
        ..ServerConfig::default()
    })
    .unwrap();
    assert!(h.rex_endpoints[0].starts_with("0.0.0.0:"));
    h.shutdown();
}

#[cfg(unix)]
#[test]
fn rex_unix_socket_is_private_and_reachable() {
    use std::os::unix::fs::PermissionsExt;
    let dir = std::env::temp_dir().join(format!("nex-rex-test-{}-{}", std::process::id(), now_nanos()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("rex.sock");
    let listen = format!("unix://{}", path.display());
    let h = test_server(vec![listen]);
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    let mut stream = std::os::unix::net::UnixStream::connect(&path).unwrap();
    let request = "GET /api/control HTTP/1.1\r\nHost: rex\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: rex.control.v1\r\n\r\n";
    stream.write_all(request.as_bytes()).unwrap();
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut b).unwrap();
        head.push(b[0]);
    }
    assert!(String::from_utf8_lossy(&head).starts_with("HTTP/1.1 101"));
    h.shutdown();
    assert!(!path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

fn now_nanos() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

#[test]
fn rex_terminal_data_stream_and_key_input() {
    let h = test_server(vec!["127.0.0.1:0".into()]);
    let addr = h.rex_endpoints[0].clone();
    let mut control = Ws::connect(&addr);
    let created = control.req(
        "session.create",
        json!({
            "label": "term",
            "initial_windows": [{
                "layout": { "block": { "options": { "command": interactive_command() } } }
            }]
        }),
    );
    let sid = created["session_id"].as_str().unwrap().to_owned();
    let bid = created["initial_windows"][0]["block_ids"][0].as_str().unwrap().to_owned();
    control.req("session.attach", json!({ "session_id": sid }));

    let ticket = control.req(
        "data.connect",
        json!({
            "session_id": sid,
            "block_id": bid,
            "data_ref_id": "terminal",
            "subprotocol": "rex.data.terminal.v1",
        }),
    );
    let raw = decode_ticket(ticket["ticket"].as_str().unwrap());
    assert_eq!(raw.len(), 16);
    let mut hello = vec![0x01u8];
    hello.extend_from_slice(&raw);

    let mut data = Ws::connect_path(&addr, "/api/data", "rex.data.terminal.v1");
    data.send_binary(&hello);
    let (opcode, welcome) = data.read_frame().expect("data welcome");
    assert_eq!(opcode, 2);
    assert_eq!(welcome.len(), 32);
    assert_eq!(welcome[0], 0x81);

    let mut stream = Vec::new();
    collect_stream(&mut data, &mut stream, |s| {
        contains_bytes(s, b"GHOSTSNP") && contains_bytes(s, b"\"type\":\"resize\"") && contains_bytes(s, b"_rex1;")
    });

    let resized = control.req(
        "block.method",
        json!({
            "session_id": sid,
            "block_id": bid,
            "method": "resize",
            "args": { "columns": 40, "rows": 20, "cell_width_px": 10, "cell_height_px": 20 }
        }),
    );
    assert_eq!(resized, json!({}));

    control.req(
        "client.key",
        json!({
            "session_id": sid,
            "block_id": bid,
            "key": {
                "action": "press",
                "composing": false,
                "consumed_mods": "",
                "key": "unidentified",
                "mods": "",
                "text": "echo key-ok",
                "unshifted_codepoint": 0,
            }
        }),
    );
    control.req(
        "client.key",
        json!({
            "session_id": sid,
            "block_id": bid,
            "key": {
                "action": "press",
                "composing": false,
                "consumed_mods": "",
                "key": "enter",
                "mods": "",
                "text": "",
                "unshifted_codepoint": 0,
            }
        }),
    );
    collect_stream(&mut data, &mut stream, |s| count_bytes(s, b"key-ok") >= 2);
    assert!(contains_bytes(&stream, b"key-ok"));

    // A data ticket works once.
    let mut reused = Ws::connect_path(&addr, "/api/data", "rex.data.terminal.v1");
    reused.send_binary(&hello);
    let (opcode, reject) = reused.read_frame().expect("data reject");
    assert_eq!(opcode, 2);
    assert_eq!(reject, vec![0x82, 0x01]);

    drop(data);
    drop(reused);
    drop(control);
    h.shutdown();
}

#[test]
fn rex_tcp_rejects_browser_origin() {
    let h = test_server(vec!["127.0.0.1:0".into()]);
    let addr = h.rex_endpoints[0].clone();
    for (path, protocol) in [("/api/control", PROTOCOL), ("/api/data", "rex.data.terminal.v1")] {
        let mut stream = TcpStream::connect(&addr).unwrap();
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let request = format!(
            "GET {path} HTTP/1.1\r\nHost: rex\r\nOrigin: https://example.invalid\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: {protocol}\r\n\r\n"
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        let head = String::from_utf8(head).unwrap();
        assert!(head.starts_with("HTTP/1.1 403"), "{head}");
    }
    let mut ok = Ws::connect(&addr);
    assert_eq!(ok.req("session.list", Value::Null)["sessions"], json!([]));
    h.shutdown();
}

#[test]
fn rex_rejects_unmasked_client_frames() {
    let h = test_server(vec!["127.0.0.1:0".into()]);
    let addr = h.rex_endpoints[0].clone();
    let mut ws = Ws::connect(&addr);
    ws.stream.write_all(&[0x81, 2, b'{', b'}']).unwrap();
    assert!(ws.read_frame().is_none());
    h.shutdown();
}

#[test]
fn rex_resize_clamps_large_values() {
    let h = test_server(vec!["127.0.0.1:0".into()]);
    let addr = h.rex_endpoints[0].clone();
    let mut rex = Ws::connect(&addr);
    let created = rex.req(
        "session.create",
        json!({
            "label": "resize",
            "initial_windows": [{
                "layout": { "block": { "options": { "command": shell_command("sleep 30") } } }
            }]
        }),
    );
    let sid = created["session_id"].as_str().unwrap().to_owned();
    let bid = created["initial_windows"][0]["block_ids"][0].as_str().unwrap().to_owned();
    rex.req(
        "block.method",
        json!({
            "session_id": sid,
            "block_id": bid,
            "method": "resize",
            "args": { "columns": 65536, "rows": 70000 }
        }),
    );
    let size = rex.req(
        "block.method",
        json!({ "session_id": sid, "block_id": bid, "method": "size", "args": {} }),
    );
    assert_eq!(size, json!({ "cols": 1000, "rows": 500 }));
    h.shutdown();
}

#[test]
fn rex_shutdown_closes_open_connections() {
    let h = test_server(vec!["127.0.0.1:0".into()]);
    let addr = h.rex_endpoints[0].clone();
    let mut rex = Ws::connect(&addr);
    let mut idle = TcpStream::connect(&addr).unwrap();
    let _ = idle.set_read_timeout(Some(Duration::from_secs(10)));
    thread::sleep(Duration::from_millis(100));
    h.shutdown();
    assert!(rex.read_frame().is_none());
    let mut byte = [0u8; 1];
    assert_eq!(idle.read(&mut byte).unwrap_or(0), 0);
}

#[test]
fn bounded_frame_queue_drops_and_marks_overflow() {
    let (tx, _rx) = sync_channel::<Frame>(1);
    let overflow = Arc::new(AtomicBool::new(false));
    let sink = FrameTx::Bounded(tx, overflow.clone());
    assert!(sink.send(Arc::new(vec![1])));
    assert!(!sink.send(Arc::new(vec![2])));
    assert!(overflow.load(Ordering::SeqCst));
}

#[test]
fn rex_wire_helpers() {
    assert_eq!(ws_accept("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    assert_eq!(parse_id("session", &id_of("session", 42)), Some(42));
    assert_eq!(parse_id("session", "session:not-a-uuid"), None);
    let uuid = random_uuid();
    assert_eq!(uuid.len(), 36);
    assert!(parse_id("session", &format!("session:{uuid}")).is_some());
    assert_eq!(parse_id("session", "session:00000000-0000-4000-8000-00000000000z"), None);
    assert_eq!(base64_encode(b"Man"), "TWFu");
}

#[test]
fn paste_marks_only_programs_that_ask() {
    assert_eq!(paste_bytes("make\n", false, true), b"make\r".to_vec());
    assert_eq!(paste_bytes("a\nb", true, true), b"\x1b[200~a\rb\x1b[201~\r".to_vec());
    // A paste mark in the text can't end the paste early.
    assert_eq!(paste_bytes("x\x1b[201~y", true, false), b"\x1b[200~xy\x1b[201~".to_vec());
    // A mark split around another is taken out too, not joined into one.
    assert_eq!(paste_bytes("x\x1b[20\x1b[201~1~\ry", true, false), b"\x1b[200~x\ry\x1b[201~".to_vec());
}

/// `rex send --submit`, `rex run --keep-open` and `rex wait`: a paste goes
/// in bracketed when the program asked for it, a kept block stays after its
/// program ends, and both kinds report the exit code.
#[cfg(unix)]
#[test]
fn rex_paste_keep_open_and_exit_status() {
    let h = test_server(vec!["127.0.0.1:0".into()]);
    let mut rex = Ws::connect(&h.rex_endpoints[0]);
    let created = rex.req(
        "session.create",
        json!({ "label": "p", "initial_windows": [{ "layout": { "block": { "options": {
            "command": shell_command("printf 'ready\\033[?2004h\\n'; stty -echo; cat -v")
        } } } }] }),
    );
    let sid = created["session_id"].as_str().unwrap().to_owned();
    let bid = created["initial_windows"][0]["block_ids"][0].as_str().unwrap().to_owned();
    rex.req("session.attach", json!({ "session_id": sid }));
    wait_for_format(&mut rex, &sid, &bid, "ready");
    let pasted = rex.req(
        "block.method",
        json!({ "session_id": sid, "block_id": bid, "method": "paste", "args": { "text": "hi\n", "submit": true } }),
    );
    assert_eq!(pasted["bracketed"], true);
    wait_for_format(&mut rex, &sid, &bid, "^[[200~hi^[[201~");
    assert_eq!(rex.req("nex.block_status", json!({ "block_id": bid }))["state"], "running");

    let kept = rex.req(
        "session.new_window",
        json!({ "session_id": sid, "layout": { "block": { "options": {
            "command": shell_command("echo bye; exit 4"), "keep_open": true
        } } } }),
    );
    let kept = kept["block_ids"][0].as_str().unwrap().to_owned();
    let gone = rex.req(
        "session.new_window",
        json!({ "session_id": sid, "layout": { "block": { "options": { "command": shell_command("exit 5") } } } }),
    );
    let gone = gone["block_ids"][0].as_str().unwrap().to_owned();
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = |rex: &mut Ws, b: &str| rex.req("nex.block_status", json!({ "block_id": b }));
    while (status(&mut rex, &kept)["state"] != "exited" || status(&mut rex, &gone)["state"] != "exited") && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(50));
    }
    let k = status(&mut rex, &kept);
    assert_eq!((k["state"].as_str(), k["exit_code"].as_i64()), (Some("exited"), Some(4)));
    assert_eq!(k["session_id"], sid.as_str());
    wait_for_format(&mut rex, &sid, &kept, "bye");
    let g = status(&mut rex, &gone);
    assert_eq!((g["state"].as_str(), g["exit_code"].as_i64()), (Some("exited"), Some(5)));
    assert!(g.get("session_id").is_none(), "a block that closed is in no session: {g}");
    let unknown = status(&mut rex, &id_of("block", 999));
    assert_eq!(unknown["state"], "unknown");
}
