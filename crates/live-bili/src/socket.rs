//! WebSocket 隔在 [`Socket`] 和 [`Connector`] 后面，测试里换成假的。真实现用 `tungstenite`（rustls）。

use std::fmt;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use tungstenite::Message;
use tungstenite::client::IntoClientRequest;
use tungstenite::http::HeaderValue;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;

/// 收一帧的结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recv {
    /// 收到一个二进制帧（文本帧也按字节交出）。
    Frame(Vec<u8>),
    /// 等到读超时还没有东西。
    Timeout,
    /// 对方关了连接。
    Closed,
}

/// 连接出错（网络层面）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketError(pub String);

impl fmt::Display for SocketError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SocketError {}

/// 一条连上的 WebSocket。
pub trait Socket: Send {
    /// 发一个二进制帧。
    ///
    /// # Errors
    /// 写不出去。
    fn send(&mut self, data: &[u8]) -> Result<(), SocketError>;
    /// 收一帧，最多等连接时定下的读超时。
    ///
    /// # Errors
    /// 读出错。
    fn recv(&mut self) -> Result<Recv, SocketError>;
    /// 关连接。
    fn close(&mut self);
}

/// 建连接。
pub trait Connector: Send + Sync {
    /// 连上 `url`，握手时带上 `headers`。
    ///
    /// # Errors
    /// 连不上或者握手失败。
    fn connect(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<Box<dyn Socket>, SocketError>;
}

/// 用 `tungstenite` 的真实现。
pub struct TungsteniteConnector {
    /// 每次收帧最多等多久；叫停靠它在这个时间内生效。
    pub read_timeout: Duration,
    /// 连 TCP、握手最多等多久。
    pub connect_timeout: Duration,
    /// 单个 WebSocket 消息最长多少字节。
    pub max_message: usize,
}

impl Default for TungsteniteConnector {
    fn default() -> Self {
        Self {
            read_timeout: Duration::from_millis(250),
            connect_timeout: Duration::from_secs(10),
            max_message: 4 << 20,
        }
    }
}

fn err(e: impl fmt::Display) -> SocketError {
    SocketError(e.to_string())
}

impl Connector for TungsteniteConnector {
    fn connect(
        &self,
        url: &str,
        headers: &[(String, String)],
    ) -> Result<Box<dyn Socket>, SocketError> {
        let mut req = url.into_client_request().map_err(err)?;
        for (k, v) in headers {
            let name = tungstenite::http::HeaderName::from_bytes(k.as_bytes()).map_err(err)?;
            let value =
                HeaderValue::from_str(v).map_err(|_| SocketError(format!("bad header {k}")))?;
            req.headers_mut().insert(name, value);
        }
        let host = req
            .uri()
            .host()
            .ok_or_else(|| SocketError("url has no host".into()))?
            .to_string();
        let port = req.uri().port_u16().unwrap_or(443);
        let mut last = SocketError(format!("no address for {host}"));
        let mut tcp = None;
        for addr in (host.as_str(), port).to_socket_addrs().map_err(err)? {
            match TcpStream::connect_timeout(&addr, self.connect_timeout) {
                Ok(s) => {
                    tcp = Some(s);
                    break;
                }
                Err(e) => last = err(e),
            }
        }
        let tcp = tcp.ok_or(last)?;
        // 握手时用长一点的读超时；握完换成短的。留一个克隆，设超时、叫停时用。
        tcp.set_read_timeout(Some(self.connect_timeout))
            .map_err(err)?;
        tcp.set_write_timeout(Some(self.connect_timeout))
            .map_err(err)?;
        let _ = tcp.set_nodelay(true);
        let handle = tcp.try_clone().map_err(err)?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(self.max_message))
            .max_frame_size(Some(self.max_message));
        let (ws, _) =
            tungstenite::client_tls_with_config(req, tcp, Some(config), None).map_err(err)?;
        handle
            .set_read_timeout(Some(self.read_timeout))
            .map_err(err)?;
        Ok(Box::new(TungsteniteSocket { ws, handle }))
    }
}

struct TungsteniteSocket {
    ws: tungstenite::WebSocket<MaybeTlsStream<TcpStream>>,
    handle: TcpStream,
}

impl Socket for TungsteniteSocket {
    fn send(&mut self, data: &[u8]) -> Result<(), SocketError> {
        self.ws
            .send(Message::Binary(data.to_vec().into()))
            .map_err(err)
    }

    fn recv(&mut self) -> Result<Recv, SocketError> {
        loop {
            match self.ws.read() {
                Ok(Message::Binary(b)) => return Ok(Recv::Frame(b.to_vec())),
                Ok(Message::Text(t)) => return Ok(Recv::Frame(t.as_bytes().to_vec())),
                Ok(Message::Close(_)) => return Ok(Recv::Closed),
                Ok(_) => {}
                Err(tungstenite::Error::Io(e))
                    if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
                {
                    return Ok(Recv::Timeout);
                }
                Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                    return Ok(Recv::Closed);
                }
                Err(e) => return Err(err(e)),
            }
        }
    }

    fn close(&mut self) {
        let _ = self.ws.close(None);
        let _ = self.ws.flush();
        let _ = self.handle.shutdown(std::net::Shutdown::Both);
    }
}
