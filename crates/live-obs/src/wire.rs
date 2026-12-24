//! 一条 WebSocket：发一段文字、收一段文字，每次给时限。真的用 `tungstenite`，只连本机。

use std::fmt;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use tungstenite::client::client_with_config;
use tungstenite::handshake::HandshakeError;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};

/// 一条消息最长多少字节：一张截图的 base64，留了余地。
const MESSAGE_MAX: usize = 16 << 20;

/// 连不上、收发不成。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireError {
    /// 到时限了。
    TimedOut,
    /// 对方关了连接；有的带关闭码。
    Closed(Option<u16>),
    /// 别的：是什么。
    Broken(String),
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireError::TimedOut => f.write_str("timed out"),
            WireError::Closed(Some(code)) => write!(f, "closed ({code})"),
            WireError::Closed(None) => f.write_str("closed"),
            WireError::Broken(why) => f.write_str(why),
        }
    }
}

/// 一条连上的 WebSocket。
pub trait Wire: Send {
    /// 发一段文字。
    ///
    /// # Errors
    ///
    /// 写不出去。
    fn send(&mut self, text: &str) -> Result<(), WireError>;

    /// 收一段文字，最多等 `within`。
    ///
    /// # Errors
    ///
    /// 到时限、对方关了、读出错。
    fn recv(&mut self, within: Duration) -> Result<String, WireError>;
}

/// 连本机的一个端口。
pub trait Dial: Send + Sync {
    /// 连上 `port`、握完 WebSocket 的手，最多 `within`。
    ///
    /// # Errors
    ///
    /// 连不上、握手不成、到时限。
    fn dial(&self, port: u16, within: Duration) -> Result<Box<dyn Wire>, WireError>;
}

/// 真的 TCP。
#[derive(Debug, Default, Clone, Copy)]
pub struct Tcp;

fn broken(error: impl fmt::Display) -> WireError {
    WireError::Broken(error.to_string())
}

fn io(error: &std::io::Error) -> WireError {
    match error.kind() {
        ErrorKind::WouldBlock | ErrorKind::TimedOut => WireError::TimedOut,
        _ => broken(error),
    }
}

fn failed(error: tungstenite::Error) -> WireError {
    match error {
        tungstenite::Error::Io(error) => io(&error),
        tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed => {
            WireError::Closed(None)
        }
        other => broken(other),
    }
}

/// 离 `deadline` 还有多久；到了的是到时限。
pub(crate) fn left(deadline: Instant) -> Result<Duration, WireError> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        Err(WireError::TimedOut)
    } else {
        Ok(left)
    }
}

impl Dial for Tcp {
    fn dial(&self, port: u16, within: Duration) -> Result<Box<dyn Wire>, WireError> {
        let deadline = Instant::now() + within;
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let tcp = TcpStream::connect_timeout(&address, within).map_err(|error| io(&error))?;
        let rest = left(deadline)?;
        tcp.set_read_timeout(Some(rest)).map_err(broken)?;
        tcp.set_write_timeout(Some(rest)).map_err(broken)?;
        let _ = tcp.set_nodelay(true);
        let config = WebSocketConfig::default()
            .max_message_size(Some(MESSAGE_MAX))
            .max_frame_size(Some(MESSAGE_MAX));
        // 不写子协议：不写的，服务照 JSON 说话。
        match client_with_config(format!("ws://{address}/"), tcp, Some(config)) {
            Ok((socket, _)) => Ok(Box::new(Socket(socket))),
            Err(HandshakeError::Interrupted(_)) => Err(WireError::TimedOut),
            Err(HandshakeError::Failure(error)) => Err(failed(error)),
        }
    }
}

struct Socket(WebSocket<TcpStream>);

impl Wire for Socket {
    fn send(&mut self, text: &str) -> Result<(), WireError> {
        self.0.send(Message::text(text)).map_err(failed)
    }

    fn recv(&mut self, within: Duration) -> Result<String, WireError> {
        let deadline = Instant::now() + within;
        loop {
            self.0
                .get_ref()
                .set_read_timeout(Some(left(deadline)?))
                .map_err(broken)?;
            match self.0.read().map_err(failed)? {
                Message::Text(text) => return Ok(text.as_str().to_string()),
                Message::Close(frame) => {
                    return Err(WireError::Closed(frame.map(|frame| frame.code.into())));
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests;
