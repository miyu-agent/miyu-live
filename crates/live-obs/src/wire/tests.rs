//! 真的 TCP 那一层，对着本机回环上的一个小服务：收发文字、到时限、对方带关闭码关掉、端口没人听。

use std::net::TcpListener;
use std::time::{Duration, Instant};

use tungstenite::Message;
use tungstenite::protocol::CloseFrame;

use super::{Dial, Tcp, WireError};

const LONG: Duration = Duration::from_secs(5);

/// 回环上听一个端口，来一条连接就交给 `serve`。
fn listen(
    serve: impl FnOnce(tungstenite::WebSocket<std::net::TcpStream>) + Send + 'static,
) -> (u16, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let thread = std::thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        serve(tungstenite::accept(tcp).unwrap());
    });
    (port, thread)
}

#[test]
fn text_goes_both_ways_and_a_close_code_is_told() {
    let (port, thread) = listen(|mut socket| {
        let got = socket.read().unwrap();
        socket.send(Message::Ping(vec![1].into())).unwrap();
        socket.send(got).unwrap();
        let frame = CloseFrame {
            code: 4009.into(),
            reason: "no".into(),
        };
        socket.close(Some(frame)).unwrap();
        while socket.read().is_ok() {}
    });
    let mut wire = Tcp.dial(port, LONG).unwrap();
    wire.send("你好").unwrap();
    assert_eq!(wire.recv(LONG).unwrap(), "你好");
    assert_eq!(wire.recv(LONG), Err(WireError::Closed(Some(4009))));
    drop(wire);
    thread.join().unwrap();
}

#[test]
fn a_silent_server_times_out() {
    let (done, wait) = std::sync::mpsc::channel::<()>();
    let (port, thread) = listen(move |_socket| {
        let _ = wait.recv();
    });
    let mut wire = Tcp.dial(port, LONG).unwrap();
    let began = Instant::now();
    assert_eq!(
        wire.recv(Duration::from_millis(50)),
        Err(WireError::TimedOut)
    );
    assert!(began.elapsed() < LONG);
    drop(done);
    thread.join().unwrap();
}

/// 听着、可是从来不握手的：连的那一步到时限。没人听的端口：马上连不上。
#[test]
fn a_server_that_never_answers_the_handshake_times_out() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let got = Tcp.dial(port, Duration::from_millis(100));
    assert!(matches!(got, Err(WireError::TimedOut)));
    drop(listener);
    assert!(matches!(Tcp.dial(port, LONG), Err(WireError::Broken(_))));
}
