use serde_json::json;

use super::*;
use crate::http::HttpError;
use crate::testing::{FakeClock, FakeHttp};

const IMG: &str = "https://i0.example/bfs/wbi/7cd084941338484aae1ad9425b84077c.png";
const SUB: &str = "https://i0.example/bfs/wbi/4932caff0ff746eab6f01bf08b70ac45.png";

fn session(http: &Arc<FakeHttp>) -> ApiSession {
    ApiSession::new(http.clone(), FakeClock::new(), Cookies::default())
}

#[test]
fn mixin_key_and_sign_match_published_vector() {
    let m = mixin_key(
        "7cd084941338484aae1ad9425b84077c",
        "4932caff0ff746eab6f01bf08b70ac45",
    );
    assert_eq!(m, "ea1db124af3c7062474693fa704f4ff8");
    let p: Vec<(String, String)> = [
        ("foo", "114"),
        ("bar", "514"),
        ("zab", "1919810"),
        ("wts", "1702204169"),
    ]
    .iter()
    .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
    .collect();
    assert_eq!(wbi_sign(&p, &m), "8f6f2b5b3d485fe1886cec6a0be8c5d4");
    // 值里的 !'()* 要先去掉。
    let q = vec![("a".to_string(), "x!'()*y".to_string())];
    let r = vec![("a".to_string(), "xy".to_string())];
    assert_eq!(wbi_sign(&q, &m), wbi_sign(&r, &m));
}

#[test]
fn buvid_is_fetched_once_and_sent_as_cookie() {
    let http = Arc::new(FakeHttp::default());
    http.on_json(
        "/x/frontend/finger/spi",
        &json!({"code":0,"data":{"b_3":"B3","b_4":"B4"}}),
    );
    http.on_json(
        "/room/v1/Room/get_info",
        &json!({"code":0,"data":{"room_id":9050,"uid":42,"short_id":5050}}),
    );
    let mut s = session(&http);
    s.ensure_buvid().unwrap();
    s.ensure_buvid().unwrap();
    assert_eq!(http.count("finger/spi"), 1);
    assert_eq!(s.cookies.get("buvid4"), Some("B4"));
    assert_eq!(
        s.room(5050).unwrap(),
        Room {
            id: 9050,
            streamer: 42,
            live: None
        }
    );
    let calls = http.calls.lock().unwrap();
    let (url, headers) = calls.last().unwrap();
    assert!(url.ends_with("get_info?room_id=5050"), "{url}");
    let cookie = headers
        .iter()
        .find(|(k, _)| k == "cookie")
        .map(|(_, v)| v.as_str());
    assert_eq!(cookie, Some("buvid3=B3; buvid4=B4"));
    assert!(
        headers
            .iter()
            .any(|(k, v)| k == "user-agent" && v == USER_AGENT)
    );
}

#[test]
fn missing_fields_are_errors_not_defaults() {
    let http = Arc::new(FakeHttp::default());
    http.on_json("/x/frontend/finger/spi", &json!({"code":0,"data":{}}));
    http.on_json(
        "/room/v1/Room/get_info",
        &json!({"code":0,"data":{"room_id":0}}),
    );
    let mut s = session(&http);
    assert!(matches!(s.ensure_buvid(), Err(ApiError::Format(_))));
    assert!(matches!(s.room(1), Err(ApiError::Format(_))));
}

/// 在不在播（施工 LV-64）：`live_status` 1 是在播，0、2 是没在播，别的值、不是数、没有这一格的读不到。
#[test]
fn live_status_says_whether_the_room_is_live() {
    for (status, want) in [
        (json!(1), Some(true)),
        (json!(0), Some(false)),
        (json!(2), Some(false)),
        (json!(3), None),
        (json!("1"), None),
        (json!(null), None),
    ] {
        let http = Arc::new(FakeHttp::default());
        http.on_json(
            "/room/v1/Room/get_info",
            &json!({"code":0,"data":{"room_id":9050,"uid":42,"live_status":status}}),
        );
        assert_eq!(session(&http).room(5050).unwrap().live, want, "{status}");
    }
}

#[test]
fn danmu_server_signs_and_parses_hosts() {
    let http = Arc::new(FakeHttp::default());
    http.on_json("/x/web-interface/nav", &json!({"code":-101,"message":"账号未登录","data":{"isLogin":false,"wbi_img":{"img_url":IMG,"sub_url":SUB}}}));
    http.on_json(
        "/xlive/web-room/v1/index/getDanmuInfo",
        &json!({"code":0,"data":{"token":"T","host_list":[
            {"host":"a.example","port":2243,"wss_port":0,"ws_port":2244},
            {"host":"b.example","port":2243,"wss_port":443,"ws_port":2244}]}}),
    );
    let mut s = session(&http);
    let d = s.danmu_server(5050).unwrap();
    assert_eq!(d.token, "T");
    assert_eq!(d.hosts, vec![("b.example".to_string(), 443)]);
    s.danmu_server(5050).unwrap();
    assert_eq!(http.count("web-interface/nav"), 1, "wbi 密钥取一次留着");
    let calls = http.calls.lock().unwrap();
    let url = &calls[1].0;
    // 假时钟的墙上时间是 1700000000 秒；签名对照 md5 算出来的值。
    assert!(
        url.ends_with("getDanmuInfo?id=5050&type=0&web_location=444.8&wts=1700000000&w_rid=9d863f4055fdc0235c73ca83d2292352"),
        "{url}"
    );
}

#[test]
fn api_errors_keep_code_and_status() {
    let http = Arc::new(FakeHttp::default());
    http.on_json(
        "/room/v1/Room/get_info",
        &json!({"code":-352,"message":"风控"}),
    );
    let mut s = session(&http);
    assert_eq!(
        s.room(1),
        Err(ApiError::Code {
            code: -352,
            message: "风控".into()
        })
    );
    let http = Arc::new(FakeHttp::default());
    http.on(
        "/room/v1/Room/get_info",
        Ok(HttpResponse {
            status: 412,
            ..HttpResponse::default()
        }),
    );
    assert_eq!(session(&http).room(1), Err(ApiError::Status(412)));
    let http = Arc::new(FakeHttp::default());
    http.on("/room/v1/Room/get_info", Err(HttpError("down".into())));
    assert_eq!(
        session(&http).room(1),
        Err(ApiError::Network("down".into()))
    );
    let http = Arc::new(FakeHttp::default());
    http.on(
        "/room/v1/Room/get_info",
        Ok(HttpResponse {
            status: 200,
            body: b"<html>".to_vec(),
            ..HttpResponse::default()
        }),
    );
    assert!(matches!(session(&http).room(1), Err(ApiError::Format(_))));
}

#[test]
fn danmu_server_without_hosts_or_token_fails() {
    let http = Arc::new(FakeHttp::default());
    http.on_json(
        "/x/web-interface/nav",
        &json!({"code":0,"data":{"wbi_img":{"img_url":IMG,"sub_url":SUB}}}),
    );
    http.on_json(
        "/xlive/web-room/v1/index/getDanmuInfo",
        &json!({"code":0,"data":{"token":"T","host_list":[]}}),
    );
    assert!(matches!(
        session(&http).danmu_server(1),
        Err(ApiError::Format(_))
    ));
    let http = Arc::new(FakeHttp::default());
    http.on_json("/x/web-interface/nav", &json!({"code":-101,"data":{}}));
    assert!(matches!(
        session(&http).danmu_server(1),
        Err(ApiError::Code { code: -101, .. })
    ));
}

#[test]
fn set_cookie_from_responses_is_kept() {
    let http = Arc::new(FakeHttp::default());
    http.on(
        "/x/frontend/finger/spi",
        Ok(HttpResponse {
            status: 200,
            set_cookies: vec!["b_nut=100; path=/".into()],
            body: br#"{"code":0,"data":{"b_3":"B3","b_4":"B4"}}"#.to_vec(),
        }),
    );
    let mut s = session(&http);
    s.ensure_buvid().unwrap();
    assert_eq!(s.cookies.get("b_nut"), Some("100"));
}
