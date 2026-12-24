//! 直播的说明记成常驻的（施工 LV-56，接核心 KF-1）：`session.note` 的那一块带 `keep: true`，压缩、清空以后核心自己补回来
//! （核心 `docs/zh/dev/extensions.md`「给会话记一直要守的话」）。
//!
//! - 记说明（新造会话、说明换了版本以后补记、清空以后补）一律先带 `keep`。核心收了，记下这个会话「核心会补」：之后对话引擎推来
//!   这个会话被清空了（`cleared`），不再自己补（再记会有两份）。
//! - KF-1 以前的核心事实的参数不认没写过的格（`deny_unknown_fields`），整条回 `bad_params`、什么都不记：去掉 `keep` 照原样再记
//!   一次，这一次没有再回 `bad_params` 的记下这个核心不认，这一次运行以后都不带；清空以后照施工 LV-52 自己补。
//! - 去掉 `keep` 以后还是 `bad_params` 的：毛病不在 `keep`，照拒了处理，下一次照旧先带着问。

use std::collections::HashSet;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, PoisonError};

use miyu_ext::{Core, CoreError};
use serde_json::{Value, json};

use crate::scene;
use crate::words::INTRO;

/// 核心收过带 `keep` 的。
const KNOWS: u8 = 1;
/// 核心不认 `keep`（KF-1 以前的）。
const OLD: u8 = 2;
/// 核心不认参数时的原因码。
const BAD_PARAMS: &str = "bad_params";

/// 核心认不认 `keep`，哪些会话的说明是带着 `keep` 记进去的。
#[derive(Debug, Default)]
pub struct Standing {
    /// 0 是还不知道，`KNOWS`、`OLD`。
    support: AtomicU8,
    kept: Mutex<HashSet<String>>,
}

fn params(session: &str, keep: bool) -> Value {
    let mut fact = json!({"kind": "live", "text": INTRO});
    if keep {
        fact["keep"] = true.into();
    }
    json!({"session": session, "facts": [fact]})
}

impl Standing {
    /// 往会话 `session` 里记一次直播的说明（`kind` 是 `live`，原文是 [`INTRO`]）：造会话时、说明换了版本以后（施工 LV-39）、
    /// 主线被清空以后（施工 LV-52）都走这里。
    ///
    /// # Errors
    ///
    /// 核心拒了（去掉 `keep` 重记的那一次也拒了）。
    pub fn note(&self, core: &Core, session: &str) -> Result<(), CoreError> {
        if self.support.load(Ordering::SeqCst) == OLD {
            return core.call("session.note", params(session, false)).map(drop);
        }
        match core.call("session.note", params(session, true)) {
            Ok(_) => {
                self.support.store(KNOWS, Ordering::SeqCst);
                self.remember(session);
                Ok(())
            }
            Err(error) if scene::code(&error) == BAD_PARAMS => {
                let again = core.call("session.note", params(session, false)).map(drop);
                if !matches!(&again, Err(error) if scene::code(error) == BAD_PARAMS) {
                    self.support.store(OLD, Ordering::SeqCst);
                }
                again
            }
            Err(error) => Err(error),
        }
    }

    /// 记住：会话 `session` 的说明是带着 `keep` 记进去、核心收了的。这一次运行里刚记的，或者以前记的、状态目录里写着的
    /// （施工 LV-74，[`crate::intro::kept`]）。
    pub fn remember(&self, session: &str) {
        self.kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(session.to_string());
    }

    /// 会话 `session` 的说明是不是带着 `keep` 记进去、核心收了的（压缩、清空以后核心会补，这里不再记）。
    #[must_use]
    pub fn kept(&self, session: &str) -> bool {
        self.kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(session)
    }

    /// 核心认不认 `keep`：`None` 是还不知道（给后台日志和测试看）。
    #[must_use]
    pub fn knows_keep(&self) -> Option<bool> {
        match self.support.load(Ordering::SeqCst) {
            KNOWS => Some(true),
            OLD => Some(false),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{calls, rig};

    fn refused(reason: &str) -> Value {
        json!({"code": -32602, "message": "no", "data": {"reason": reason}})
    }

    fn notes(core: &miyu_ext::FakeCore) -> Vec<Value> {
        calls(core)
            .into_iter()
            .filter(|(method, _)| method == "session.note")
            .map(|(_, params)| params)
            .collect()
    }

    /// 认 `keep` 的核心：记一次、带 `keep`，记下这个会话核心会补。
    #[test]
    fn a_core_that_knows_keep_keeps_the_intro() {
        let (core, client) = rig();
        let standing = Standing::default();
        assert_eq!(standing.knows_keep(), None);
        standing.note(&client, "s1").unwrap();
        assert_eq!(
            notes(&core),
            [json!({"session": "s1", "facts": [{"kind": "live", "text": INTRO, "keep": true}]})]
        );
        assert!(standing.kept("s1"));
        assert!(!standing.kept("s2"));
        assert_eq!(standing.knows_keep(), Some(true));
    }

    /// 旧核心对带 `keep` 的回 `bad_params`：去掉重记一次；之后都不带，会话也不算核心会补。
    #[test]
    fn an_old_core_gets_the_intro_without_keep() {
        let (core, client) = rig();
        core.answer("session.note", |params| {
            if params["facts"][0].get("keep").is_some() {
                return Err(refused("bad_params"));
            }
            Ok(json!({"events": [1]}))
        });
        let standing = Standing::default();
        standing.note(&client, "s1").unwrap();
        standing.note(&client, "s1").unwrap();
        let sent = notes(&core);
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[0]["facts"][0]["keep"], true);
        assert_eq!(
            &sent[1..],
            [
                json!({"session": "s1", "facts": [{"kind": "live", "text": INTRO}]}),
                json!({"session": "s1", "facts": [{"kind": "live", "text": INTRO}]})
            ]
        );
        assert!(!standing.kept("s1"));
        assert_eq!(standing.knows_keep(), Some(false));
    }

    /// 去掉 `keep` 以后还是 `bad_params`：毛病不在 `keep`，拒了；下一次照旧先带着问。别的拒绝不重记。
    #[test]
    fn other_refusals_are_not_blamed_on_keep() {
        let (core, client) = rig();
        core.answer("session.note", |_| Err(refused("bad_params")));
        let standing = Standing::default();
        assert!(standing.note(&client, "s1").is_err());
        assert_eq!(standing.knows_keep(), None);
        core.answer("session.note", |_| Err(refused("denied")));
        assert!(standing.note(&client, "s1").is_err());
        let sent = notes(&core);
        assert_eq!(sent.len(), 3);
        assert_eq!(sent[2]["facts"][0]["keep"], true);
        assert!(!standing.kept("s1"));
    }
}
