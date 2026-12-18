use std::time::Instant;

use serde_json::json;

use super::*;
use crate::testing::{FakeClock, FakeConnector, FakeHttp, Script, Step};

const IMG: &str = "https://i0.example/bfs/wbi/7cd084941338484aae1ad9425b84077c.png";
const SUB: &str = "https://i0.example/bfs/wbi/4932caff0ff746eab6f01bf08b70ac45.png";

fn http_ok() -> Arc<FakeHttp> {
    let h = Arc::new(FakeHttp::default());
    h.on_json(
        "/x/frontend/finger/spi",
        &json!({"code":0,"data":{"b_3":"B3","b_4":"B4"}}),
    );
    h.on_json(
        "/room/v1/Room/get_info",
        &json!({"code":0,"data":{"room_id":9050,"uid":42}}),
    );
    h.on_json(
        "/x/web-interface/nav",
        &json!({"code":-101,"data":{"wbi_img":{"img_url":IMG,"sub_url":SUB}}}),
    );
    h.on_json(
        "/xlive/web-room/v1/index/getDanmuInfo",
        &json!({"code":0,"data":{"token":"TOKEN","host_list":[{"host":"h1.example","wss_port":443},{"host":"h2.example","wss_port":443}]}}),
    );
    h
}

fn auth_reply(code: i64) -> Step {
    Step::Frame(packet::encode(
        packet::OP_AUTH_REPLY,
        packet::VER_CLIENT,
        json!({"code":code}).to_string().as_bytes(),
    ))
}

fn live_msg() -> Step {
    Step::Frame(packet::encode(
        packet::OP_MESSAGE,
        packet::VER_PLAIN_JSON,
        br#"{"cmd":"LIVE"}"#,
    ))
}

struct Rig {
    worker: Worker,
    clock: Arc<FakeClock>,
    conn: Arc<FakeConnector>,
    http: Arc<FakeHttp>,
}

fn rig(scripts: Vec<Script>, http: Arc<FakeHttp>) -> Rig {
    let clock = FakeClock::new();
    let stop = StopFlag::default();
    let conn = FakeConnector::new(scripts, clock.clone(), stop.clone());
    let worker = Worker {
        options: Options::new(5050),
        parts: Parts {
            http: http.clone(),
            connector: conn.clone(),
            clock: clock.clone(),
        },
        tap: None,
        stop,
        queue: Arc::new(EventQueue::new(100)),
        stats: Arc::new(Mutex::new(Stats::default())),
    };
    Rig {
        worker,
        clock,
        conn,
        http,
    }
}

fn events(q: &EventQueue) -> Vec<Event> {
    std::iter::from_fn(|| q.pop(Duration::ZERO)).collect()
}

fn connections(q: &EventQueue) -> Vec<Connection> {
    events(q)
        .into_iter()
        .filter_map(|e| {
            if let Event::Connection(c) = e {
                Some(c)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn auth_packet_and_handshake_headers() {
    let mut r = rig(vec![Ok(vec![auth_reply(0), live_msg()])], http_ok());
    r.worker.run();
    let (url, headers) = r.conn.connects.lock().unwrap()[0].clone();
    assert_eq!(url, "wss://h1.example:443/sub");
    assert!(
        headers
            .iter()
            .any(|(k, v)| k == "cookie" && v.contains("buvid3=B3"))
    );
    let sent = r.conn.sent.lock().unwrap()[0].clone();
    let auth: Value = serde_json::from_slice(&sent[0][16..]).unwrap();
    assert_eq!(&sent[0][6..12], &[0, 1, 0, 0, 0, 7], "版本 1、操作码 7");
    assert_eq!(
        auth,
        json!({"uid":0,"roomid":9050,"protover":3,"buvid":"B3","platform":"web","type":2,"key":"TOKEN"})
    );
    let ev = events(&r.worker.queue);
    assert_eq!(
        ev[0],
        Event::Connection(Connection::Connected {
            room_id: 9050,
            live: None
        })
    );
    assert_eq!(ev[1], Event::LiveStart);
    assert!(r.worker.queue.is_closed());
}

/// 连上时交出房间信息里的在不在播（施工 LV-64）：每次重连重新读，第一次没在播、第二次在播。
#[test]
fn each_connection_tells_whether_the_room_is_live() {
    let http = Arc::new(FakeHttp::default());
    for status in [0, 1] {
        http.on_json(
            "/room/v1/Room/get_info",
            &json!({"code":0,"data":{"room_id":9050,"uid":42,"live_status":status}}),
        );
    }
    let others = http_ok();
    for path in [
        "/x/frontend/finger/spi",
        "/x/web-interface/nav",
        "/xlive/web-room/v1/index/getDanmuInfo",
    ] {
        let reply = others
            .get(&format!("https://x.example{path}"), &[])
            .unwrap();
        http.on(path, Ok(reply));
    }
    let scripts = vec![
        Ok(vec![auth_reply(0), Step::Closed]),
        Ok(vec![auth_reply(0)]),
    ];
    let mut r = rig(scripts, http);
    r.worker.run();
    let live: Vec<Option<bool>> = connections(&r.worker.queue)
        .into_iter()
        .filter_map(|c| match c {
            Connection::Connected { live, .. } => Some(live),
            Connection::Disconnected { .. } => None,
        })
        .collect();
    assert_eq!(live, [Some(false), Some(true)]);
}

#[test]
fn heartbeat_every_thirty_seconds_after_auth() {
    let wait = Step::Wait(Duration::from_secs(10));
    let steps = vec![
        auth_reply(0),
        wait.clone(),
        wait.clone(),
        wait.clone(),
        wait.clone(),
        wait.clone(),
        wait,
    ];
    let mut r = rig(vec![Ok(steps)], http_ok());
    r.worker.run();
    let sent = r.conn.sent.lock().unwrap()[0].clone();
    let beats: Vec<&Vec<u8>> = sent.iter().filter(|f| f[11] == 2).collect();
    // 认证成功马上一次，30 秒、60 秒各一次。
    assert_eq!(beats.len(), 3, "{sent:?}");
    assert_eq!(&beats[0][16..], b"[object Object]");
}

#[test]
fn backoff_doubles_to_thirty_and_resets_after_auth() {
    let mut scripts: Vec<Script> = vec![Err("refused"); 7];
    scripts.push(Ok(vec![auth_reply(0), Step::Closed]));
    scripts.push(Err("refused"));
    scripts.push(Ok(vec![auth_reply(0)]));
    let mut r = rig(scripts, http_ok());
    r.worker.run();
    let secs: Vec<u64> = r
        .clock
        .sleeps
        .lock()
        .unwrap()
        .iter()
        .map(Duration::as_secs)
        .collect();
    // 七次连不上：1 2 4 8 16 30 30；连上以后断开：从 1 秒起；再连不上：2。
    assert_eq!(secs, vec![1, 2, 4, 8, 16, 30, 30, 1, 2]);
    let s = r.worker.stats.lock().unwrap().clone();
    assert_eq!((s.connects, s.disconnects), (2, 9));
    // 每次重连都重新走完整流程：取房间和弹幕服务器；buvid 和 wbi 密钥留着。
    assert_eq!(r.http.count("getDanmuInfo"), 10);
    assert_eq!(r.http.count("get_info"), 10);
    assert_eq!(r.http.count("finger/spi"), 1);
    // 服务器地址轮着用。
    let urls: Vec<String> = r
        .conn
        .connects
        .lock()
        .unwrap()
        .iter()
        .map(|c| c.0.clone())
        .collect();
    assert_eq!(urls[0], "wss://h1.example:443/sub");
    assert_eq!(urls[1], "wss://h2.example:443/sub");
}

#[test]
fn auth_rejected_and_network_are_different_errors() {
    let scripts = vec![
        Ok(vec![auth_reply(-101)]),
        Ok(vec![auth_reply(0), Step::Error("reset by peer")]),
        Ok(vec![Step::Wait(Duration::from_secs(11))]),
    ];
    let mut r = rig(scripts, http_ok());
    r.worker.run();
    let c = connections(&r.worker.queue);
    let reasons: Vec<&Disconnect> = c
        .iter()
        .filter_map(|c| {
            if let Connection::Disconnected { reason, .. } = c {
                Some(reason)
            } else {
                None
            }
        })
        .collect();
    assert!(
        matches!(reasons[0], Disconnect::AuthRejected(_)),
        "{reasons:?}"
    );
    assert!(matches!(reasons[1], Disconnect::Network(m) if m == "reset by peer"));
    assert!(matches!(reasons[2], Disconnect::Network(m) if m == "no auth reply"));
}

#[test]
fn api_codes_become_disconnect_reasons() {
    let blocked = Arc::new(FakeHttp::default());
    blocked.on_json(
        "/x/frontend/finger/spi",
        &json!({"code":0,"data":{"b_3":"B3"}}),
    );
    blocked.on_json(
        "/room/v1/Room/get_info",
        &json!({"code":-352,"message":"风控校验失败"}),
    );
    let mut r = rig(vec![], blocked);
    let mut api = ApiSession::new(r.http.clone(), r.clock.clone(), Cookies::default());
    let mut b = BACKOFF_MIN;
    let e = r.worker.session(&mut api, &mut b, 0).unwrap_err();
    assert_eq!(
        e,
        Disconnect::Api {
            code: -352,
            message: "风控校验失败".into()
        }
    );
    assert_eq!(
        api_disconnect(ApiError::Code {
            code: -101,
            message: "x".into()
        }),
        Disconnect::AuthRejected("x".into())
    );
    assert_eq!(
        api_disconnect(ApiError::Status(412)),
        Disconnect::Api {
            code: 412,
            message: "http status".into()
        }
    );
}

#[test]
fn idle_connection_is_dropped() {
    let steps = vec![auth_reply(0), Step::Wait(Duration::from_secs(71))];
    let mut r = rig(vec![Ok(steps), Ok(vec![auth_reply(0)])], http_ok());
    r.worker.run();
    let c = connections(&r.worker.queue);
    assert!(c.iter().any(|c| matches!(c, Connection::Disconnected { reason: Disconnect::Network(m), .. } if m == "idle timeout")));
}

#[test]
fn messages_before_auth_reply_and_counters() {
    let unknown = Step::Frame(packet::encode(
        packet::OP_MESSAGE,
        0,
        br#"{"cmd":"SOMETHING_NEW:1"}"#,
    ));
    let not_json = Step::Frame(packet::encode(packet::OP_MESSAGE, 0, b"oops"));
    let mut r = rig(
        vec![Ok(vec![
            live_msg(),
            auth_reply(0),
            unknown.clone(),
            unknown,
            not_json,
        ])],
        http_ok(),
    );
    r.worker.run();
    let s = r.worker.stats.lock().unwrap().clone();
    assert_eq!(s.unknown.counts.get("SOMETHING_NEW"), Some(&2));
    assert_eq!(s.commands.counts.get("LIVE"), Some(&1));
    assert_eq!(s.bad_json, 1);
    assert_eq!(s.frames, 5);
}

#[test]
fn credentials_uid_and_cookies_are_used() {
    let mut r = rig(vec![Ok(vec![auth_reply(0)])], http_ok());
    r.worker.options.credentials = Some(Credentials::from_pairs(
        [
            ("SESSDATA", "S"),
            ("bili_jct", "J"),
            ("DedeUserID", "777"),
            ("buvid3", "MY"),
        ],
        None,
    ));
    r.worker.run();
    assert_eq!(r.http.count("finger/spi"), 0, "凭据里有 buvid3 就不再取");
    let sent = r.conn.sent.lock().unwrap()[0].clone();
    let auth: Value = serde_json::from_slice(&sent[0][16..]).unwrap();
    assert_eq!(auth["uid"], 777);
    assert_eq!(auth["buvid"], "MY");
}

#[test]
fn stop_ends_real_thread_within_one_second() {
    // 真线程、真时钟，但网络是假的：连接一直收帧超时，每次超时真睡 250 毫秒，同真连接的读超时。
    struct SlowSocket;
    impl Socket for SlowSocket {
        fn send(&mut self, _: &[u8]) -> Result<(), crate::socket::SocketError> {
            Ok(())
        }
        fn recv(&mut self) -> Result<Recv, crate::socket::SocketError> {
            std::thread::sleep(Duration::from_millis(250));
            Ok(Recv::Timeout)
        }
        fn close(&mut self) {}
    }
    struct SlowConnector;
    impl Connector for SlowConnector {
        fn connect(
            &self,
            _: &str,
            _: &[(String, String)],
        ) -> Result<Box<dyn Socket>, crate::socket::SocketError> {
            Ok(Box::new(SlowSocket))
        }
    }
    let parts = Parts {
        http: http_ok(),
        connector: Arc::new(SlowConnector),
        clock: Arc::new(SystemClock::new()),
    };
    let client = Client::start(Options::new(5050), parts, None).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(stop_within(client) < Duration::from_secs(1));

    // 在重连的等待里叫停也一样。
    let parts = Parts {
        http: Arc::new(FakeHttp::default()),
        connector: Arc::new(SlowConnector),
        clock: Arc::new(SystemClock::new()),
    };
    let client = Client::start(Options::new(5050), parts, None).unwrap();
    // 第一次等 1 秒、第二次等 2 秒；1.5 秒时正在第二次等待的中间，剩下的比 1 秒长。
    std::thread::sleep(Duration::from_millis(1500));
    assert!(stop_within(client) < Duration::from_secs(1));
}

/// 在别的线程里叫停并等它结束，最多等 3 秒：超了算失败，不让测试卡住。
fn stop_within(client: Client) -> Duration {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let t = Instant::now();
        client.stop();
        let _ = tx.send(t.elapsed());
    });
    let took = rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap_or_else(|_| panic!("叫停 3 秒还没结束"));
    eprintln!("叫停用了 {took:?}");
    took
}

#[test]
fn backoff_steps() {
    assert_eq!(
        next_backoff(Duration::from_secs(16)),
        Duration::from_secs(30)
    );
    assert_eq!(
        next_backoff(Duration::from_secs(30)),
        Duration::from_secs(30)
    );
}
