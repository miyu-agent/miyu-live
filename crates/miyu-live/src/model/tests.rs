//! 照设置给直播会话设对话模型（施工 LV-65），对着一个只认得几家供应商、几个池的假核心：什么时候发、发什么，不可用时怎么退回，
//! 记录坏了、写不了、查不成时怎么办。开直播、推配置那一层什么时候叫它在 `service/tests/model.rs`。

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use miyu_ext::{Core, FakeCore};
use serde_json::{Value, json};

use super::{FILE, Gone, SessionModel, status};
use crate::eventlog::EventLog;
use crate::settings::Settings;
use crate::testdir::TempDir;

const KEY: &str = "live.session.model";

/// 假核心、连着它的 `Core`、它现在配着的供应商和池、一个自己的状态目录。
struct Rig {
    core: FakeCore,
    client: Core,
    known: Known,
    dir: TempDir,
}

/// 假核心现在配着的供应商（`b`）和池（`@mine`）。
pub type Known = Arc<Mutex<BTreeSet<String>>>;

/// 假核心照 `known` 答：`session.configure` 不认得的回 `unknown_model`；`model.list` 列出现在配着的。
pub fn resolving(core: &FakeCore, known: &Known) {
    let configured = Arc::clone(known);
    core.answer("session.configure", move |params| match params["model"] {
        Value::Null => Ok(json!({})),
        ref model => {
            let model = model.as_str().unwrap_or_default();
            let name = model.split('/').next().unwrap_or_default();
            if configured.lock().unwrap().contains(name) {
                Ok(json!({}))
            } else {
                Err(refusal("unknown_model"))
            }
        }
    });
    let listed = Arc::clone(known);
    core.answer("model.list", move |_| {
        let known = listed.lock().unwrap();
        let (pools, providers): (Vec<&String>, Vec<&String>) =
            known.iter().partition(|name| name.starts_with('@'));
        let pools: Vec<Value> = pools
            .iter()
            .map(|name| json!({"name": name[1..], "usable": true, "fixed": false}))
            .collect();
        let providers: Vec<Value> = providers.iter().map(|id| json!({"id": id})).collect();
        Ok(json!({"providers": providers, "pools": pools}))
    });
}

impl Rig {
    /// 配着供应商 `a`、`b`。
    fn new() -> Rig {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = TempDir::new(&format!("model-{}", NEXT.fetch_add(1, Ordering::SeqCst)));
        let (core, client) = crate::testing::rig();
        let rig = Rig {
            core,
            client,
            known: Arc::new(Mutex::new(["a", "b"].map(str::to_string).into())),
            dir,
        };
        resolving(&rig.core, &rig.known);
        rig
    }

    fn add(&self, name: &str) {
        self.known.lock().unwrap().insert(name.to_string());
    }

    fn remove(&self, name: &str) {
        assert!(self.known.lock().unwrap().remove(name));
    }

    /// 改设置（`null` 是清掉），等开发包收下。
    fn choose(&self, model: &Value) {
        self.core
            .notify("extension.config", json!({"keys": {KEY: model}}));
        let deadline = Instant::now() + Duration::from_secs(5);
        while self
            .client
            .config()
            .get(KEY)
            .cloned()
            .unwrap_or(Value::Null)
            != *model
        {
            assert!(Instant::now() < deadline, "the push was not taken");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// 重新起来一次的包：同一个状态目录，内存里的都从头来。
    fn model(&self) -> SessionModel {
        SessionModel::new(Arc::new(EventLog::new(Some(self.dir.path()))))
    }

    /// 状态里有没有那一句。
    fn told(&self, model: &SessionModel) -> bool {
        let configured = Settings::from_config(&self.client.config());
        status("zh", model.gone().as_deref(), &configured).is_some()
    }

    /// 假核心收到的 `session.configure`：会话、模型。
    fn set(&self) -> Vec<(String, Value)> {
        self.received("session.configure")
            .into_iter()
            .map(|params| {
                assert_eq!(
                    params.as_object().unwrap().len(),
                    2,
                    "only the model: {params}"
                );
                let session = params["session"].as_str().unwrap().to_string();
                (session, params["model"].clone())
            })
            .collect()
    }

    /// 假核心收到的 `method` 的参数。
    fn received(&self, method: &str) -> Vec<Value> {
        self.core
            .received()
            .into_iter()
            .filter(|line| line["method"] == method)
            .map(|line| line["params"].clone())
            .collect()
    }

    /// 打开找回来的会话 `s1`，照会话那一层的先后（开好以后再看）。
    fn found(&self, model: &SessionModel) {
        if model.opened(&self.client, "s1", false) {
            model.check(&self.client, "s1");
        }
    }

    fn saved(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.dir.path().join(FILE)).unwrap()).unwrap()
    }
}

/// 核心拒了。
pub fn refusal(reason: &str) -> Value {
    json!({"code": -32010, "message": "no", "data": {"reason": reason}})
}

fn s1(model: Value) -> (String, Value) {
    ("s1".to_string(), model)
}

/// 新造的会话：没选的发 `null`，选了的发那个引用；对过的记下来。
#[test]
fn a_new_session_follows_the_default_or_takes_the_chosen_model() {
    let rig = Rig::new();
    let model = rig.model();
    assert!(!model.opened(&rig.client, "s1", true));
    assert_eq!(rig.set(), [s1(Value::Null)]);
    assert_eq!(rig.saved(), json!({"s1": {"model": null}}));
    rig.choose(&json!("b/large"));
    assert!(!model.opened(&rig.client, "s2", true));
    assert_eq!(rig.set()[1], ("s2".to_string(), json!("b/large")));
    assert_eq!(
        rig.saved(),
        json!({"s1": {"model": null}, "s2": {"model": "b/large"}})
    );
    assert!(!rig.told(&model));
}

/// 找回来的旧会话：没有记录的（以前的程序造的）发一次；之后每次打开、每次重新起来都不再发，人单独换的模型留着。
#[test]
fn a_found_session_is_matched_once() {
    for chosen in [Value::Null, json!("b/large")] {
        let rig = Rig::new();
        rig.choose(&chosen);
        rig.found(&rig.model());
        assert_eq!(rig.set(), [s1(chosen.clone())]);
        for _ in 0..3 {
            rig.found(&rig.model());
        }
        assert_eq!(rig.set().len(), 1, "{chosen}");
    }
}

/// 关着的时候改了设置（含清掉）：下次找回来时发一次。
#[test]
fn a_choice_made_while_closed_is_sent_at_the_next_open() {
    let rig = Rig::new();
    rig.found(&rig.model());
    rig.choose(&json!("b/large"));
    rig.found(&rig.model());
    rig.found(&rig.model());
    rig.choose(&Value::Null);
    rig.found(&rig.model());
    rig.found(&rig.model());
    assert_eq!(
        rig.set(),
        [s1(Value::Null), s1(json!("b/large")), s1(Value::Null)]
    );
}

/// 选的不可用：改发 `null`，状态里说得出来，记录里不算对过；下次打开再试选的那个，仍然不可用就不再发 `null`（人后来单独换的
/// 模型留着），状态照说。
#[test]
fn an_unknown_model_falls_back_to_the_default_and_is_tried_again() {
    let rig = Rig::new();
    rig.choose(&json!("c/gone"));
    let model = rig.model();
    rig.found(&model);
    assert_eq!(rig.set(), [s1(json!("c/gone")), s1(Value::Null)]);
    assert!(rig.told(&model));
    assert_eq!(
        rig.saved(),
        json!({"s1": {"model": "c/gone", "fell_back": true}})
    );
    let model = rig.model();
    rig.found(&model);
    assert_eq!(rig.set()[2..], [s1(json!("c/gone"))]);
    assert!(rig.told(&model));
    // 换成可用的、清掉的，那一句都没有了。
    rig.choose(&json!("a/small"));
    assert!(!rig.told(&model));
    model.changed(&rig.client, "s1").unwrap();
    assert!(!rig.told(&model));
    assert_eq!(rig.saved(), json!({"s1": {"model": "a/small"}}));
}

/// 选的那家删了 → 退回；加回来 → 重开设回选的；再删 → 再退回一次（「退回过」那一笔在设回去的时候清掉了）。
#[test]
fn falling_back_starts_over_after_the_choice_came_back() {
    let rig = Rig::new();
    rig.choose(&json!("b/large"));
    rig.found(&rig.model());
    for round in 0..2 {
        rig.remove("b");
        let model = rig.model();
        rig.found(&model);
        assert_eq!(rig.set().len(), 2 + 3 * round, "{:?}", rig.set());
        assert_eq!(rig.set().last(), Some(&s1(Value::Null)));
        assert!(rig.told(&model));
        // 还没加回来：只试选的那个。
        rig.found(&rig.model());
        assert_eq!(rig.set().len(), 3 + 3 * round);
        assert_eq!(rig.set().last(), Some(&s1(json!("b/large"))));
        rig.add("b");
        let model = rig.model();
        rig.found(&model);
        assert_eq!(rig.set().len(), 4 + 3 * round);
        assert_eq!(rig.set().last(), Some(&s1(json!("b/large"))));
        assert!(!rig.told(&model));
        assert_eq!(rig.saved(), json!({"s1": {"model": "b/large"}}));
    }
}

/// 看一眼还在不在：只在选了具体模型、记录相同时问一次，问的只有这一个；没选的、刚发过的不问。
#[test]
fn the_model_list_is_asked_only_for_a_choice_matched_before() {
    let rig = Rig::new();
    rig.found(&rig.model());
    rig.found(&rig.model());
    rig.choose(&json!("b/large"));
    rig.found(&rig.model());
    assert!(rig.received("model.list").is_empty());
    rig.found(&rig.model());
    assert_eq!(rig.received("model.list"), [json!({"models": ["b/large"]})]);
    assert_eq!(rig.set().len(), 2);
}

/// 查不成的、回得看不懂的当作还在：什么都不改。
#[test]
fn a_model_list_that_cannot_be_read_changes_nothing() {
    let rig = Rig::new();
    rig.choose(&json!("b/large"));
    rig.found(&rig.model());
    for answer in [
        Err(refusal("internal")),
        Ok(json!({})),
        Ok(json!({"providers": null})),
    ] {
        rig.core.answer("model.list", move |_| answer.clone());
        let model = rig.model();
        rig.found(&model);
        assert!(!rig.told(&model));
    }
    assert_eq!(rig.set(), [s1(json!("b/large"))]);
}

/// 选的是池：人自己建的池删了、空了的退回；三个固定的池空着时核心照默认的来，不算不可用。
#[test]
fn a_pool_counts_as_gone_when_deleted_or_emptied_except_the_fixed_ones() {
    for (pools, falls_back) in [
        (
            json!([{"name": "mine", "usable": true, "fixed": false}]),
            false,
        ),
        (
            json!([{"name": "mine", "usable": false, "fixed": true}]),
            false,
        ),
        (
            json!([{"name": "mine", "usable": false, "fixed": false}]),
            true,
        ),
        (
            json!([{"name": "other", "usable": true, "fixed": false}]),
            true,
        ),
    ] {
        let rig = Rig::new();
        rig.add("@mine");
        rig.choose(&json!("@mine"));
        rig.found(&rig.model());
        let listed = pools.clone();
        rig.core.answer("model.list", move |_| {
            Ok(json!({"providers": [], "pools": listed}))
        });
        rig.found(&rig.model());
        assert_eq!(rig.received("model.list"), [json!({"models": []})]);
        assert_eq!(rig.set().len(), if falls_back { 2 } else { 1 }, "{pools}");
    }
}

/// 别的错（含超时那一类说不准的）：不留记录，下次打开再发；会话没有了的告诉调用的一方。
#[test]
fn other_refusals_leave_no_record_and_a_lost_session_is_told() {
    let rig = Rig::new();
    rig.core
        .answer("session.configure", |_| Err(refusal("needs_approval")));
    let model = rig.model();
    rig.found(&model);
    assert_eq!(rig.set(), [s1(Value::Null)]);
    assert!(!rig.told(&model));
    assert_eq!(model.changed(&rig.client, "s1"), Ok(()));
    rig.core
        .answer("session.configure", |_| Err(refusal("session_not_found")));
    assert_eq!(model.changed(&rig.client, "s1"), Err(Gone));
    resolving(&rig.core, &rig.known);
    rig.found(&rig.model());
    rig.found(&rig.model());
    assert_eq!(rig.set().len(), 4, "{:?}", rig.set());
}

/// 记录坏了、写成别的样子的当作没有：发一次，写成好的。
#[test]
fn a_broken_record_counts_as_none() {
    let rig = Rig::new();
    for (round, broken) in ["", "{", "[1]", r#"{"s1": 3}"#, r#"{"s1": {"model": 3}}"#]
        .into_iter()
        .enumerate()
    {
        std::fs::write(rig.dir.path().join(FILE), broken).unwrap();
        rig.found(&rig.model());
        rig.found(&rig.model());
        assert_eq!(rig.set().len(), round + 1, "{broken}");
        assert_eq!(rig.saved(), json!({"s1": {"model": null}}));
    }
}

/// 没有状态目录：记不了，只在新造的时候、改了设置的时候发，找回来的不动。
#[test]
fn without_a_state_directory_only_new_sessions_and_changes_are_sent() {
    let rig = Rig::new();
    let model = SessionModel::new(Arc::new(EventLog::new(None)));
    rig.found(&model);
    assert!(rig.set().is_empty());
    assert!(!model.opened(&rig.client, "s2", true));
    rig.choose(&json!("b/large"));
    model.changed(&rig.client, "s2").unwrap();
    assert_eq!(
        rig.set(),
        [
            ("s2".to_string(), Value::Null),
            ("s2".to_string(), json!("b/large"))
        ]
    );
}

/// 状态里那一句，三种语言；选的不是那一个（清掉了、换了别的）就没有。
#[test]
fn the_status_line_has_three_languages() {
    let configured = Settings {
        model: Some("b/large".to_string()),
        ..Settings::default()
    };
    let gone = Some("b/large");
    assert_eq!(
        status("zh", gone, &configured).as_deref(),
        Some("选定的对话模型不可用，已改用默认的对话模型")
    );
    let texts: BTreeSet<String> = ["zh", "en", "ja"]
        .into_iter()
        .filter_map(|language| status(language, gone, &configured))
        .collect();
    assert_eq!(texts.len(), 3);
    assert_eq!(status("zh", None, &configured), None);
    assert_eq!(status("zh", None, &Settings::default()), None);
    assert_eq!(status("zh", Some("a/small"), &configured), None);
    assert_eq!(status("zh", gone, &Settings::default()), None);
}
