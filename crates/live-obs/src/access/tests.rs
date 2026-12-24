//! OBS 的配置：几个位置、三格怎么读、调试输出不打印密码。都用假的配置，不看这台机器上真的那一份。

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::{Access, ConfigFiles, Finder, Found, PORT, parse, places};

const TEXT: &str = r#"{"alerts_enabled":false,"auth_required":true,"first_load":false,"server_enabled":true,"server_password":"FAKE-OBS-PASSWORD","server_port":4460}"#;

fn on() -> Found {
    Found::On(Access::new(4460, Some("FAKE-OBS-PASSWORD")))
}

/// 服务开着的读出端口和密码；关着的、没写的是关着；读不懂的当没有；端口不对的照默认。
#[test]
fn the_three_fields_are_read() {
    assert_eq!(parse(TEXT), on());
    assert_eq!(
        parse(&TEXT.replace("\"server_enabled\":true", "\"server_enabled\":false")),
        Found::Off
    );
    assert_eq!(parse("{}"), Found::Off);
    assert_eq!(parse("not json"), Found::Missing);
    for port in ["0", "70000", "\"x\""] {
        let text =
            format!(r#"{{"server_enabled":true,"server_port":{port},"server_password":""}}"#);
        assert_eq!(parse(&text), Found::On(Access::new(PORT, None)));
    }
}

/// 三个系统上的位置；Linux 上另看 Flatpak 的那一份，配置目录照 `XDG_CONFIG_HOME`。
#[test]
fn the_places_follow_the_system() {
    let env = |name: &str| -> Option<OsString> {
        match name {
            "HOME" | "USERPROFILE" => Some("/h".into()),
            "APPDATA" => Some("/h/roaming".into()),
            _ => None,
        }
    };
    let rest = "obs-studio/plugin_config/obs-websocket/config.json";
    let want = |roots: &[&str]| -> Vec<PathBuf> {
        roots
            .iter()
            .map(|root| Path::new(root).join(rest))
            .collect()
    };
    let flatpak = "/h/.var/app/com.obsproject.Studio/config";
    assert_eq!(places("linux", &env), want(&["/h/.config", flatpak]));
    assert_eq!(
        places("macos", &env),
        want(&["/h/Library/Application Support"])
    );
    assert_eq!(places("windows", &env), want(&["/h/roaming"]));
    let xdg = |name: &str| match name {
        "XDG_CONFIG_HOME" => Some("/x".into()),
        other => env(other),
    };
    assert_eq!(places("linux", &xdg), want(&["/x", flatpak]));
    assert!(places("linux", &|_| None).is_empty());
}

/// 几份里头一个服务开着的算数；都关着是关着；一份都没有是没有。改了文件，下一次就看得到。
#[test]
fn the_first_open_server_wins() {
    let dir = std::env::temp_dir().join(format!("live-obs-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (first, second) = (dir.join("a.json"), dir.join("b.json"));
    let files = ConfigFiles::at(vec![first.clone(), second.clone()]);
    assert_eq!(files.find(), Found::Missing);
    std::fs::write(&first, r#"{"server_enabled":false}"#).unwrap();
    assert_eq!(files.find(), Found::Off);
    std::fs::write(&second, TEXT).unwrap();
    assert_eq!(files.find(), on());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// 调试输出没有密码。
#[test]
fn the_password_is_not_printed() {
    let text = format!("{:?}", on());
    assert!(!text.contains("FAKE-OBS-PASSWORD"), "{text}");
    assert!(text.contains("4460") && text.contains("<hidden>"), "{text}");
}
