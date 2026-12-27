//! Loopback inspect attach (`flow screenshot --attach`, `flow inspect --attach`,
//! `flow mcp`). One JSON object per line, on `127.0.0.1` only. A running
//! `flow run` or `flow dev` writes a [`Discovery`] record so another command
//! can find the session.

use std::{
    io::{BufRead, BufReader, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

use serde::{Deserialize, Serialize};

/// A request from an attach client.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AttachRequest {
    /// Correlates the reply.
    pub id: u64,
    /// `tree`, `layout`, `screenshot`, and the other inspect ops.
    pub op: String,
    /// Op arguments. Absent is `null`.
    #[serde(default)]
    pub args: serde_json::Value,
}

/// The server's reply to an [`AttachRequest`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AttachReply {
    /// The request's id.
    pub id: u64,
    /// The op ran.
    pub ok: bool,
    /// What the op returned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<serde_json::Value>,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Where a live dev session listens for attach, written next to the dev
/// session locks.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Discovery {
    /// `127.0.0.1:port`.
    pub addr: String,
    /// The app entry the session serves.
    pub entry: String,
    /// The process that owns the session.
    pub pid: u32,
}

/// A loopback attach listener.
pub struct AttachServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AttachServer {
    /// Binds `127.0.0.1` on a free port and serves `handler`.
    pub fn bind(
        handler: impl Fn(AttachRequest) -> AttachReply + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        let addr = listener.local_addr()?;
        if !addr.ip().is_loopback() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AddrNotAvailable,
                "inspect attach binds 127.0.0.1 only",
            ));
        }
        listener.set_nonblocking(false)?;
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let handler = Arc::new(handler);
        let thread = std::thread::Builder::new()
            .name("flow-attach".into())
            .spawn(move || serve(listener, flag, handler))
            .map_err(std::io::Error::other)?;
        Ok(Self {
            addr,
            stop,
            thread: Some(thread),
        })
    }

    /// The bound loopback address.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for AttachServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn serve(
    listener: TcpListener,
    stop: Arc<AtomicBool>,
    handler: Arc<dyn Fn(AttachRequest) -> AttachReply + Send + Sync>,
) {
    let _ = listener.set_nonblocking(true);
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, peer)) => {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                if is_loopback(peer.ip()) {
                    disable_nagle(&stream);
                    let _ = answer(stream, handler.as_ref());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(_) => break,
        }
    }
}

fn is_loopback(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback(),
        IpAddr::V6(ip) => ip.is_loopback(),
    }
}

/// Sends each write at once. Inspect and test frames are small, so with
/// Nagle the last segment of each one waited for the peer's delayed ACK.
fn disable_nagle(stream: &TcpStream) {
    if let Err(err) = stream.set_nodelay(true) {
        log::debug!("TCP_NODELAY not set: {err}");
    }
}

fn answer(
    stream: TcpStream,
    handler: &dyn Fn(AttachRequest) -> AttachReply,
) -> std::io::Result<()> {
    disable_nagle(&stream);
    // Windows and macOS accept connections in the listener's mode.
    stream.set_nonblocking(false)?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(());
    }
    let reply = match serde_json::from_str::<AttachRequest>(line.trim()) {
        Ok(request) => handler(request),
        Err(error) => AttachReply {
            id: 0,
            ok: false,
            value: None,
            error: Some(error.to_string()),
        },
    };
    let mut stream = reader.into_inner();
    serde_json::to_writer(&mut stream, &reply)?;
    stream.write_all(b"\n")?;
    Ok(())
}

/// Sends one op to `addr` and returns its value.
pub fn call(
    addr: SocketAddr,
    op: &str,
    args: serde_json::Value,
) -> Result<serde_json::Value, String> {
    if !addr.ip().is_loopback() {
        return Err("attach only connects to 127.0.0.1".into());
    }
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(5))
        .map_err(|e| format!("connect to {addr}: {e}"))?;
    disable_nagle(&stream);
    stream
        .set_read_timeout(Some(Duration::from_secs(120)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(30)))
        .map_err(|e| e.to_string())?;
    let request = AttachRequest {
        id: 1,
        op: op.to_owned(),
        args,
    };
    serde_json::to_writer(&mut stream, &request).map_err(|e| e.to_string())?;
    stream.write_all(b"\n").map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|e| format!("read attach reply: {e}"))?;
    let reply: AttachReply =
        serde_json::from_str(line.trim()).map_err(|e| format!("broken attach reply: {e}"))?;
    if reply.ok {
        Ok(reply.value.unwrap_or(serde_json::Value::Null))
    } else {
        Err(reply.error.unwrap_or_else(|| "attach failed".into()))
    }
}

/// Writes `record` as JSON.
pub fn write_discovery(path: &Path, record: &Discovery) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let body = serde_json::to_vec_pretty(record)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    std::fs::write(path, body)
}

/// Reads a discovery record.
pub fn read_discovery(path: &Path) -> std::io::Result<Discovery> {
    let body = std::fs::read(path)?;
    serde_json::from_slice(&body)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

/// `127.0.0.1:port` from a discovery record.
pub fn parse_addr(text: &str) -> Result<SocketAddr, String> {
    let addr: SocketAddr = text
        .parse()
        .map_err(|_| format!("attach address `{text}` is not host:port"))?;
    if !addr.ip().is_loopback() {
        return Err(format!("attach address `{text}` is not on 127.0.0.1"));
    }
    Ok(addr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attach_connections_disable_nagle() {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let addr = listener.local_addr().unwrap();
        let connected = TcpStream::connect(addr).unwrap();
        let (accepted, _) = listener.accept().unwrap();
        disable_nagle(&connected);
        disable_nagle(&accepted);
        assert!(connected.nodelay().unwrap());
        assert!(accepted.nodelay().unwrap());
    }

    /// Windows and macOS hand the listener's non-blocking mode on to the
    /// connections it accepts, so a request a moment behind its connection
    /// was dropped. Set by hand here: Linux does not.
    #[test]
    fn a_request_behind_its_connection_is_answered() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let client = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(addr).unwrap();
            std::thread::sleep(Duration::from_millis(100));
            let _ = stream.write_all(b"{\"id\":7,\"op\":\"tree\"}\n");
            let mut line = String::new();
            let _ = BufReader::new(stream).read_line(&mut line);
            line
        });
        let (stream, _) = listener.accept().unwrap();
        stream.set_nonblocking(true).unwrap();
        let answered = answer(stream, &|request| AttachReply {
            id: request.id,
            ok: true,
            value: None,
            error: None,
        });
        assert!(answered.is_ok(), "{answered:?}");
        assert!(client.join().unwrap().contains("\"id\":7"));
    }

    #[test]
    fn a_loopback_attach_round_trip_returns_the_op_value() {
        let server = AttachServer::bind(|request| AttachReply {
            id: request.id,
            ok: true,
            value: Some(serde_json::json!({
                "op": request.op,
                "echo": request.args,
            })),
            error: None,
        })
        .unwrap();
        assert!(server.addr().ip().is_loopback());
        assert_eq!(server.addr().ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
        let value = call(
            server.addr(),
            "tree",
            serde_json::json!({"selector": "id:name"}),
        )
        .unwrap();
        assert_eq!(value["op"], "tree");
        assert_eq!(value["echo"]["selector"], "id:name");
    }

    #[test]
    fn discovery_round_trips_and_rejects_a_public_address() {
        let dir =
            std::env::temp_dir().join(format!("flow-attach-discovery-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("attach-1.json");
        let record = Discovery {
            addr: "127.0.0.1:9".into(),
            entry: "examples/starter/App.tsx".into(),
            pid: std::process::id(),
        };
        write_discovery(&path, &record).unwrap();
        assert_eq!(read_discovery(&path).unwrap(), record);
        assert!(parse_addr("127.0.0.1:9").is_ok());
        assert!(parse_addr("0.0.0.0:9").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
