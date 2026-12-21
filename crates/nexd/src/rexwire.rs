//! A small Rex control client (`rex.control.v1`: JSON over a WebSocket at
//! `/api/control`), for Nex's `rex` command to reach the session server.

use serde_json::{Value as Json, json};
use std::io::{self, Read, Write};
use std::time::Duration;

const PROTOCOL: &str = "rex.control.v1";
const API_REVISION: u32 = 37;

trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

pub struct Client {
    stream: Box<dyn Stream>,
    next_id: u64,
    pub endpoint: String,
    pub welcome: Json,
}

/// A request the server refused: its error code and message.
#[derive(Debug)]
pub struct Refused {
    pub code: String,
    pub message: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl Client {
    /// Connects to `endpoint` (`unix://PATH`, percent-encoded as in
    /// `REX_SERVER`, or `HOST:PORT`) and says hello.
    pub fn connect(endpoint: &str) -> io::Result<Client> {
        let timeout = Some(Duration::from_secs(30));
        let stream: Box<dyn Stream> = if endpoint.starts_with("unix://") {
            #[cfg(unix)]
            {
                let path = nex_core::paths::unix_endpoint_path(endpoint).unwrap_or_default();
                let s = std::os::unix::net::UnixStream::connect(&path)?;
                s.set_read_timeout(timeout)?;
                s.set_write_timeout(timeout)?;
                Box::new(s)
            }
            #[cfg(not(unix))]
            {
                return Err(io::Error::other("unix sockets need a Unix system"));
            }
        } else {
            let addr = endpoint.strip_prefix("tcp://").unwrap_or(endpoint);
            let s = std::net::TcpStream::connect(addr)?;
            s.set_read_timeout(timeout)?;
            s.set_write_timeout(timeout)?;
            Box::new(s)
        };
        let mut client = Client { stream, next_id: 0, endpoint: endpoint.to_owned(), welcome: Json::Null };
        client.handshake()?;
        client.send_text(
            &json!({
                "type": "hello",
                "client": { "kind": "cli", "platform": std::env::consts::OS, "name": "rex", "version": nex_core::server::VERSION },
                "api_revision": API_REVISION,
            })
            .to_string(),
        )?;
        loop {
            let msg = client.read_json()?;
            if msg["type"] == "welcome" {
                client.welcome = msg;
                return Ok(client);
            }
            if msg["type"] == "error" {
                return Err(io::Error::other(msg["message"].as_str().unwrap_or("refused").to_owned()));
            }
        }
    }

    fn handshake(&mut self) -> io::Result<()> {
        let key = "bmV4LXJleC1jbGllbnQ=";
        let request = format!(
            "GET /api/control HTTP/1.1\r\nHost: rex\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: {PROTOCOL}\r\n\r\n"
        );
        self.stream.write_all(request.as_bytes())?;
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            self.stream.read_exact(&mut byte)?;
            head.push(byte[0]);
            if head.len() > 16 * 1024 {
                return Err(io::Error::other("bad handshake"));
            }
        }
        let head = String::from_utf8_lossy(&head);
        if !head.starts_with("HTTP/1.1 101") {
            let line = head.lines().next().unwrap_or("").to_owned();
            return Err(io::Error::other(format!("the server refused the connection ({line})")));
        }
        Ok(())
    }

    fn send_text(&mut self, text: &str) -> io::Result<()> {
        self.send_frame(1, text.as_bytes())
    }

    fn send_frame(&mut self, opcode: u8, data: &[u8]) -> io::Result<()> {
        let mut frame = Vec::with_capacity(data.len() + 14);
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
        let mask: [u8; 4] = rand_mask();
        frame.extend_from_slice(&mask);
        frame.extend(data.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.stream.write_all(&frame)
    }

    fn read_frame(&mut self) -> io::Result<(u8, Vec<u8>)> {
        let mut message = Vec::new();
        let mut message_op = 0;
        loop {
            let mut h = [0u8; 2];
            self.stream.read_exact(&mut h)?;
            let fin = h[0] & 0x80 != 0;
            let opcode = h[0] & 0x0f;
            let masked = h[1] & 0x80 != 0;
            let mut len = u64::from(h[1] & 0x7f);
            if len == 126 {
                let mut b = [0u8; 2];
                self.stream.read_exact(&mut b)?;
                len = u64::from(u16::from_be_bytes(b));
            } else if len == 127 {
                let mut b = [0u8; 8];
                self.stream.read_exact(&mut b)?;
                len = u64::from_be_bytes(b);
            }
            if len > 64 * 1024 * 1024 {
                return Err(io::Error::other("message too large"));
            }
            let mut mask = [0u8; 4];
            if masked {
                self.stream.read_exact(&mut mask)?;
            }
            let mut payload = vec![0u8; len as usize];
            self.stream.read_exact(&mut payload)?;
            if masked {
                for (i, b) in payload.iter_mut().enumerate() {
                    *b ^= mask[i % 4];
                }
            }
            match opcode {
                8 => return Err(io::Error::new(io::ErrorKind::ConnectionAborted, "the server closed the connection")),
                9 => {
                    self.send_frame(10, &payload)?;
                    continue;
                }
                10 => continue,
                0 => message.extend_from_slice(&payload),
                op => {
                    message_op = op;
                    message = payload;
                }
            }
            if fin {
                return Ok((message_op, message));
            }
        }
    }

    fn read_json(&mut self) -> io::Result<Json> {
        loop {
            let (opcode, payload) = self.read_frame()?;
            if opcode == 1 {
                return serde_json::from_slice(&payload).map_err(io::Error::other);
            }
        }
    }

    /// Sends a request and waits for its answer, skipping events.
    pub fn request(&mut self, method: &str, payload: Json) -> Result<Json, Refused> {
        self.next_id += 1;
        let id = format!("nex-{}", self.next_id);
        let mut req = json!({ "type": "request", "id": id, "method": method });
        if !payload.is_null() {
            req["payload"] = payload;
        }
        let lost = |e: io::Error| Refused { code: "unavailable".into(), message: format!("lost the server: {e}") };
        self.send_text(&req.to_string()).map_err(lost)?;
        loop {
            let msg = self.read_json().map_err(lost)?;
            if msg["type"] == "response" && msg["id"] == id.as_str() {
                if let Some(err) = msg.get("error").filter(|e| !e.is_null()) {
                    return Err(Refused {
                        code: err["code"].as_str().unwrap_or("error").to_owned(),
                        message: err["message"].as_str().unwrap_or("the server refused the request").to_owned(),
                    });
                }
                return Ok(msg.get("payload").cloned().unwrap_or(Json::Null));
            }
        }
    }
}

fn rand_mask() -> [u8; 4] {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    (h.finish() as u32).to_le_bytes()
}
