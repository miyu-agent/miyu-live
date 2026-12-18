use serde_json::json;

use super::*;
use crate::http::HttpResponse;
use crate::testing::FakeHttp;

const GEN: &str = "/x/passport-login/web/qrcode/generate";
const POLL: &str = "/x/passport-login/web/qrcode/poll";

fn poll_body(code: i64, url: &str) -> serde_json::Value {
    json!({"code":0,"message":"0","data":{"url":url,"refresh_token":if code == 0 {"RT-secret"} else {""},"timestamp":0,"code":code,"message":"m"}})
}

#[test]
fn start_returns_png_of_the_url() {
    let http = FakeHttp::default();
    let url = "https://account.example/h5/qrcode/?qrcode_key=0123456789abcdef0123456789abcdef";
    http.on_json(
        GEN,
        &json!({"code":0,"data":{"url":url,"qrcode_key":"0123456789abcdef0123456789abcdef"}}),
    );
    let q = start(&http).unwrap();
    assert_eq!(q.key, "0123456789abcdef0123456789abcdef");
    assert_eq!(q.url, url);
    assert_eq!(&q.png[..8], b"\x89PNG\r\n\x1a\n");
    let (modules, scale, px) = crate::qr::layout(url).unwrap();
    assert!(
        scale >= 4 && (300..=600).contains(&px),
        "{modules} {scale} {px}"
    );
    assert!(!format!("{q:?}").contains("0123456789abcdef"));
    let (called, sent_headers) = http.calls.lock().unwrap()[0].clone();
    assert!(called.starts_with("https://passport.bilibili.com"));
    assert!(
        !sent_headers.iter().any(|(k, _)| k == "cookie"),
        "登录不带任何现成的 Cookie"
    );
}

#[test]
fn start_errors() {
    let http = FakeHttp::default();
    http.on_json(GEN, &json!({"code":0,"data":{"url":""}}));
    assert!(matches!(start(&http), Err(LoginError::Format(_))));
    let http = FakeHttp::default();
    http.on_json(GEN, &json!({"code":-412,"message":"请求被拦截"}));
    assert_eq!(
        start(&http).unwrap_err(),
        LoginError::Api {
            code: -412,
            message: "请求被拦截".into()
        }
    );
}

#[test]
fn poll_maps_the_four_states() {
    let http = FakeHttp::default();
    http.on_json(POLL, &poll_body(86101, ""));
    http.on_json(POLL, &poll_body(86090, ""));
    http.on_json(POLL, &poll_body(86038, ""));
    assert_eq!(poll(&http, "k").unwrap(), PollStatus::Waiting);
    assert_eq!(poll(&http, "k").unwrap(), PollStatus::Scanned);
    assert_eq!(poll(&http, "k").unwrap(), PollStatus::Expired);
    assert!(
        http.calls.lock().unwrap()[0]
            .0
            .ends_with("poll?qrcode_key=k")
    );
}

#[test]
fn poll_success_takes_set_cookie_then_fills_from_url() {
    let http = FakeHttp::default();
    let jump = "https://passport.example/crossDomain?DedeUserID=1001&DedeUserID__ckMd5=ck&Expires=1&SESSDATA=from-url&bili_jct=J&gourl=x";
    http.on(
        POLL,
        Ok(HttpResponse {
            status: 200,
            set_cookies: vec![
                "SESSDATA=S%2Csecret; Path=/; HttpOnly".into(),
                "sid=SID; Path=/".into(),
            ],
            body: poll_body(0, jump).to_string().into_bytes(),
        }),
    );
    let PollStatus::Success(c) = poll(&http, "k").unwrap() else {
        panic!()
    };
    let pairs: BTreeMap<String, String> = c.pairs().into_iter().collect();
    assert_eq!(
        pairs["SESSDATA"], "S%2Csecret",
        "Set-Cookie 里有的不被地址里的盖掉"
    );
    assert_eq!(pairs["bili_jct"], "J");
    assert_eq!(pairs["DedeUserID"], "1001");
    assert_eq!(pairs["DedeUserID__ckMd5"], "ck");
    assert_eq!(pairs["sid"], "SID");
    assert!(!pairs.contains_key("gourl") && !pairs.contains_key("Expires"));
    assert_eq!(c.refresh_token(), Some("RT-secret"));
    assert_eq!(c.user_id(), 1001);
}

#[test]
fn poll_success_without_cookies_is_incomplete() {
    let http = FakeHttp::default();
    http.on_json(POLL, &poll_body(0, "https://passport.example/x?gourl=y"));
    assert_eq!(poll(&http, "k").unwrap_err(), LoginError::Incomplete);
    let http = FakeHttp::default();
    http.on_json(POLL, &poll_body(12345, ""));
    assert!(matches!(
        poll(&http, "k"),
        Err(LoginError::Api { code: 12345, .. })
    ));
}

#[test]
fn credentials_never_print_values() {
    let c = Credentials::from_pairs(
        [
            ("SESSDATA", "sess-VALUE-1"),
            ("bili_jct", "jct-VALUE-2"),
            ("DedeUserID", "4242"),
        ],
        Some("refresh-VALUE-3".into()),
    );
    for out in [format!("{c:?}"), format!("{c:#?}"), format!("{c}")] {
        for secret in [
            "sess-VALUE-1",
            "jct-VALUE-2",
            "4242",
            "refresh-VALUE-3",
            "VALUE",
        ] {
            assert!(!out.contains(secret), "{out}");
        }
        assert!(
            out.contains("SESSDATA") && out.contains("refresh_token"),
            "{out}"
        );
    }
    let status = PollStatus::Success(c.clone());
    assert!(!format!("{status:?}").contains("VALUE"));
    assert!(c.is_complete());
    assert!(!Credentials::from_pairs([("SESSDATA", "x")], None).is_complete());
}

#[test]
fn who_reads_nav_with_credentials() {
    let http = std::sync::Arc::new(FakeHttp::default());
    http.on_json(
        "/x/web-interface/nav",
        &json!({"code":0,"data":{"isLogin":true,"mid":1001,"uname":"观众甲"}}),
    );
    http.on_json(
        "/x/web-interface/nav",
        &json!({"code":-101,"message":"账号未登录","data":{"isLogin":false}}),
    );
    let c = Credentials::from_pairs(
        [("SESSDATA", "S"), ("bili_jct", "J"), ("DedeUserID", "1001")],
        None,
    );
    assert_eq!(
        who(http.clone(), &c).unwrap(),
        Some((1001, "观众甲".into()))
    );
    assert_eq!(who(http.clone(), &c).unwrap(), None);
    let calls = http.calls.lock().unwrap();
    let cookie = calls[0].1.iter().find(|(k, _)| k == "cookie").unwrap();
    assert!(cookie.1.contains("SESSDATA=S"));
}
