//! 凭据文件：存了再读相等、重开读得到、Unix 上 0600、不留临时文件、坏文件当没登录、退出登录删文件。

use super::{FILE, FileVault, decode, encode};
use crate::login::Vault;
use crate::testdir::TempDir;
use crate::testing::fake_credentials;

#[test]
fn saved_credentials_read_back_and_survive_a_restart() {
    let dir = TempDir::new("vault-save");
    let vault = FileVault::new(Some(dir.path()));
    assert_eq!(vault.load(), None);
    assert!(!vault.unreadable(), "no file is just not logged in");
    vault.save(&fake_credentials()).unwrap();
    assert_eq!(vault.load(), Some(fake_credentials()));
    let reopened = FileVault::new(Some(dir.path()));
    assert_eq!(reopened.load(), Some(fake_credentials()));
    let names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, [FILE], "no temporary file is left");
    assert_eq!(
        decode(&encode(&fake_credentials())),
        Some(fake_credentials())
    );
}

#[cfg(unix)]
#[test]
fn the_file_is_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TempDir::new("vault-mode");
    let vault = FileVault::new(Some(dir.path()));
    vault.save(&fake_credentials()).unwrap();
    let mode = std::fs::metadata(dir.path().join(FILE))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    // 上一次留下的临时文件（权限宽的）不会被沿用。
    let temp = dir.path().join(format!("{FILE}.tmp"));
    std::fs::write(&temp, "left over").unwrap();
    std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o644)).unwrap();
    vault.save(&fake_credentials()).unwrap();
    let mode = std::fs::metadata(dir.path().join(FILE))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert!(!temp.exists());
}

/// 坏文件、不齐全的当作没有登录，记一笔；再存好的以后不算读不出了。
#[test]
fn a_broken_file_is_not_a_login() {
    let dir = TempDir::new("vault-broken");
    let path = dir.path().join(FILE);
    let vault = FileVault::new(Some(dir.path()));
    for bad in [
        "not json".to_string(),
        r#"{"cookies": {"SESSDATA": "FAKE-SESSDATA-0000"}}"#.to_string(),
    ] {
        std::fs::write(&path, bad).unwrap();
        assert_eq!(vault.load(), None);
        assert!(vault.unreadable());
    }
    vault.save(&fake_credentials()).unwrap();
    assert!(!vault.unreadable());
    assert!(vault.load().is_some());
}

/// 退出登录删文件；本来就没有也算成功。没有状态目录的存不了、删算成功。
#[test]
fn logout_removes_the_file() {
    let dir = TempDir::new("vault-delete");
    let vault = FileVault::new(Some(dir.path()));
    vault.save(&fake_credentials()).unwrap();
    vault.delete().unwrap();
    assert!(!dir.path().join(FILE).exists());
    vault.delete().unwrap();
    assert_eq!(FileVault::new(Some(dir.path())).load(), None);
    let nowhere = FileVault::new(None);
    assert!(nowhere.save(&fake_credentials()).is_err());
    assert!(nowhere.delete().is_ok());
}
