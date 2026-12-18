use super::*;

#[test]
fn cookies_absorb_skips_deleted_and_debug_hides_values() {
    let mut c = Cookies::default();
    c.absorb(&[
        "buvid3=AAA-secret; path=/; domain=.example".into(),
        "sid=deleted; Max-Age=0".into(),
        "empty=; path=/".into(),
        "noequals".into(),
        "b=NULL".into(),
    ]);
    assert_eq!(c.get("buvid3"), Some("AAA-secret"));
    assert_eq!(c.0.len(), 1);
    let dbg = format!("{c:?}");
    assert!(
        dbg.contains("buvid3") && !dbg.contains("AAA-secret"),
        "{dbg}"
    );
    c.set("a", "1");
    assert_eq!(c.header().as_deref(), Some("a=1; buvid3=AAA-secret"));
    assert_eq!(Cookies::default().header(), None);
}

#[test]
fn percent_encoding_matches_rfc3986() {
    assert_eq!(percent_encode("aZ09-_.~"), "aZ09-_.~");
    assert_eq!(percent_encode("a b/中"), "a%20b%2F%E4%B8%AD");
    assert_eq!(
        query(&[("k".into(), "v w".into()), ("x".into(), "1".into())]),
        "k=v%20w&x=1"
    );
}

#[test]
fn query_param_decodes() {
    let url = "https://h/p?a=1&SESSDATA=x%2Cy%2A&b=c+d#frag";
    assert_eq!(query_param(url, "SESSDATA").as_deref(), Some("x,y*"));
    assert_eq!(query_param(url, "b").as_deref(), Some("c d"));
    assert_eq!(query_param(url, "zz"), None);
    assert_eq!(query_param("no-query", "a"), None);
    assert_eq!(percent_decode("%zz%4"), "%zz%4");
}

#[test]
fn response_debug_has_no_body() {
    let r = HttpResponse {
        status: 200,
        set_cookies: vec!["SESSDATA=topsecret".into()],
        body: b"topsecret".to_vec(),
    };
    assert!(!format!("{r:?}").contains("topsecret"));
}
