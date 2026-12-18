//! 登录的每一种状态（假的平台、假的存放、手拨的时钟）；凭据不出现在结果、报错、调试输出里。

use std::sync::Arc;

use live_bili::login::{LoginError, PollStatus};

use super::{Login, Passport, QR_FILE, Vault};
use crate::clock::ManualClock;
use crate::testdir::TempDir;
use crate::testing::{FakePassport, FakeVault, fake_credentials};

struct Rig {
    login: Login,
    passport: Arc<FakePassport>,
    vault: Arc<FakeVault>,
    clock: ManualClock,
    dir: TempDir,
}

fn rig(name: &str) -> Rig {
    let dir = TempDir::new(name);
    let passport = Arc::new(FakePassport::default());
    let vault = Arc::new(FakeVault::default());
    let clock = ManualClock::default();
    let login = Login::new(
        Arc::clone(&passport) as Arc<dyn Passport>,
        Arc::clone(&vault) as Arc<dyn Vault>,
        Arc::new(clock.clone()),
        Some(dir.path()),
    );
    Rig {
        login,
        passport,
        vault,
        clock,
        dir,
    }
}

/// 第一次：存图、`pending`、180 秒；再来：`waiting`（剩的秒数）、`scanned`；成功：存凭据、删图、`success` 和昵称。
#[test]
fn pending_waiting_scanned_success() {
    let mut rig = rig("login-flow");
    let image = rig.dir.path().join(QR_FILE);
    let first = rig.login.step().unwrap();
    assert_eq!(first.status, "pending");
    assert_eq!(first.qr_image.as_deref(), Some(image.as_path()));
    assert_eq!(first.expires_in, Some(180));
    assert_eq!(
        first.qr_text.as_deref(),
        Some("https://example.invalid/qr/1")
    );
    assert!(image.exists());
    assert_eq!(
        first.tool_json(),
        serde_json::json!({"status": "pending", "qr_image": image.to_string_lossy(), "expires_in": 180})
    );
    rig.clock.advance(30_000);
    let waiting = rig.login.step().unwrap();
    assert_eq!((waiting.status, waiting.expires_in), ("waiting", Some(150)));
    rig.passport.polls.lock().unwrap().extend([
        Ok(PollStatus::Scanned),
        Ok(PollStatus::Success(fake_credentials())),
    ]);
    *rig.passport.valid.lock().unwrap() = Some(42);
    assert_eq!(rig.login.step().unwrap().status, "scanned");
    let done = rig.login.step().unwrap();
    assert_eq!(done.status, "success");
    assert_eq!(done.user.as_deref(), Some("样本主播"));
    assert_eq!(
        done.tool_json(),
        serde_json::json!({"status": "success", "user": "样本主播"})
    );
    assert!(!image.exists());
    assert_eq!(rig.vault.load(), Some(fake_credentials()));
    assert_eq!(rig.login.user(), Some("样本主播"));
    let again = rig.login.step().unwrap();
    assert_eq!(again.status, "already_logged_in");
    assert_eq!(*rig.passport.started.lock().unwrap(), 1);
}

/// 过期了：换一张新的，交回 `pending`（图换成新的）。
#[test]
fn expired_gets_a_new_code() {
    let mut rig = rig("login-expired");
    rig.login.step().unwrap();
    rig.passport
        .polls
        .lock()
        .unwrap()
        .push_back(Ok(PollStatus::Expired));
    rig.clock.advance(200_000);
    let fresh = rig.login.step().unwrap();
    assert_eq!((fresh.status, fresh.expires_in), ("pending", Some(180)));
    assert_eq!(
        std::fs::read(rig.dir.path().join(QR_FILE)).unwrap().last(),
        Some(&2)
    );
}

/// 存着的凭据失效了：照新登录走（取二维码）。退出登录：删凭据、删图。
#[test]
fn stale_credentials_and_logout() {
    let mut rig = rig("login-stale");
    rig.vault.save(&fake_credentials()).unwrap();
    assert_eq!(rig.login.step().unwrap().status, "pending");
    rig.login.logout().unwrap();
    assert!(rig.vault.load().is_none());
    assert!(!rig.dir.path().join(QR_FILE).exists());
    assert_eq!(rig.login.user(), None);
}

/// 平台的错照原因码交回；扫码成功但凭据不全也是错；凭据不出现在任何结果、报错、调试输出里。
#[test]
fn errors_and_credentials_never_show() {
    let mut rig = rig("login-errors");
    rig.login.step().unwrap();
    rig.passport.polls.lock().unwrap().extend([
        Err(LoginError::Network("timed out".into())),
        Err(LoginError::Api {
            code: 86_000,
            message: "busy".into(),
        }),
        Err(LoginError::Incomplete),
    ]);
    let codes: Vec<&str> = (0..3).map(|_| rig.login.step().unwrap_err().code).collect();
    assert_eq!(codes, ["network", "platform", "incomplete"]);
    rig.passport
        .polls
        .lock()
        .unwrap()
        .push_back(Ok(PollStatus::Success(fake_credentials())));
    let done = rig.login.step().unwrap();
    assert_eq!((done.status, done.user.as_deref()), ("success", None));
    let shown = format!("{done:?} {} {:?}", done.tool_json(), rig.login.step());
    assert!(!shown.contains("FAKE-"), "{shown}");
}
