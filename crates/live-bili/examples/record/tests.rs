//! 录报文的工具带登录（施工 LV-16 乙）：读凭据文件的几种情况；带登录时存接口调用不写正文，匿名时照旧写。
//! 凭据、令牌都是编的。

use live_bili::{HttpError, HttpResponse};
use serde_json::json;

use super::{INCOMPLETE, UNREADABLE, http_record, parse_credentials};

const FULL: &str = r#"{"cookies": {"SESSDATA": "FAKE-SESSDATA", "bili_jct": "FAKE-JCT", "DedeUserID": "90001", "buvid3": "FAKE-BUVID"}, "refresh_token": "FAKE-REFRESH", "user": "样本主播"}"#;

/// 齐全的：几项 Cookie 都带上，别的字段（续期令牌、昵称）不看。
#[test]
fn full_credentials_are_read() {
    let credentials = parse_credentials(FULL).unwrap();
    assert!(credentials.is_complete());
    assert_eq!(credentials.user_id(), 90001);
    assert_eq!(credentials.refresh_token(), None);
    let names: Vec<String> = credentials
        .pairs()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(names, ["DedeUserID", "SESSDATA", "bili_jct", "buvid3"]);
}

/// 缺 `SESSDATA`（或者它不是字符串、是空的）：不齐全。
#[test]
fn missing_sessdata_is_incomplete() {
    for text in [
        r#"{"cookies": {"bili_jct": "FAKE-JCT", "DedeUserID": "90001"}}"#,
        r#"{"cookies": {"SESSDATA": 1, "bili_jct": "FAKE-JCT", "DedeUserID": "90001"}}"#,
        r#"{"cookies": {"SESSDATA": "", "bili_jct": "FAKE-JCT", "DedeUserID": "90001"}}"#,
    ] {
        assert_eq!(parse_credentials(text), Err(INCOMPLETE), "{text}");
    }
}

/// 不是 JSON：读不出。
#[test]
fn not_json_is_unreadable() {
    for text in [
        "",
        "SESSDATA=FAKE-SESSDATA; bili_jct=FAKE-JCT",
        "{\"cookies\":",
    ] {
        assert_eq!(parse_credentials(text), Err(UNREADABLE), "{text}");
    }
}

/// `cookies` 不是对象（或者没有）：不是这个格式，算读不出。
#[test]
fn cookies_must_be_an_object() {
    for text in [
        r#"{"cookies": ["SESSDATA", "FAKE-SESSDATA"]}"#,
        r#"{"cookies": "SESSDATA=FAKE-SESSDATA"}"#,
        r#"{"cookies": null}"#,
        r#"{"SESSDATA": "FAKE-SESSDATA", "bili_jct": "FAKE-JCT", "DedeUserID": "90001"}"#,
        r#"["FAKE-SESSDATA"]"#,
    ] {
        assert_eq!(parse_credentials(text), Err(UNREADABLE), "{text}");
    }
}

const URL: &str =
    "https://api.live.bilibili.com/xlive/web-room/v1/index/getDanmuInfo?id=90001&w_rid=FAKE-RID";

fn response(body: &str) -> HttpResponse {
    HttpResponse {
        status: 200,
        set_cookies: vec!["buvid3=FAKE-COOKIE-VALUE; path=/; domain=.example.invalid".to_string()],
        body: body.as_bytes().to_vec(),
    }
}

const BODY: &str = r#"{"code": 0, "message": "0", "data": {"token": "FAKE-TOKEN-0000", "uname": "样本主播", "host_list": [{"host": "example.invalid"}]}}"#;

/// 带登录：只有路径、状态码、Cookie 的名字、最外层的 `code`；正文里的令牌、昵称，Cookie 的值，地址的参数都不在。
#[test]
fn logged_in_records_leave_the_body_out() {
    let record = http_record(URL, &Ok(response(BODY)), false);
    assert_eq!(
        record,
        json!({"path": "https://api.live.bilibili.com/xlive/web-room/v1/index/getDanmuInfo",
               "status": 200, "set_cookie_names": ["buvid3"], "code": 0})
    );
    let written = record.to_string();
    for secret in [
        "FAKE-TOKEN-0000",
        "样本主播",
        "FAKE-COOKIE-VALUE",
        "FAKE-RID",
    ] {
        assert!(!written.contains(secret), "{written}");
    }
    let not_json = http_record(URL, &Ok(response("FAKE-TOKEN-0000 not json")), false);
    assert_eq!(not_json["code"], json!(null));
    assert!(!not_json.to_string().contains("FAKE-TOKEN"), "{not_json}");
    let failed = http_record(URL, &Err(HttpError("timed out".to_string())), false);
    assert_eq!(
        failed,
        json!({"path": "https://api.live.bilibili.com/xlive/web-room/v1/index/getDanmuInfo",
               "error": "timed out"})
    );
}

/// 匿名：和以前一样存正文（读不懂的存原文），没有 `code` 这一格。
#[test]
fn anonymous_records_keep_the_body() {
    let record = http_record(URL, &Ok(response(BODY)), true);
    assert_eq!(
        record,
        json!({"path": "https://api.live.bilibili.com/xlive/web-room/v1/index/getDanmuInfo",
               "status": 200, "set_cookie_names": ["buvid3"],
               "body": serde_json::from_str::<serde_json::Value>(BODY).unwrap()})
    );
    let raw = http_record(URL, &Ok(response("not json")), true);
    assert_eq!(raw["body"], "not json");
}
