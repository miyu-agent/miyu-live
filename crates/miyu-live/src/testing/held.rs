//! 能扣住回答的假核心（施工 LV-35 验收第 2 条）：开发包的 `FakeCore` 在一个线程上一条一条地答，一个回答扣住了，后面的
//! 调用全都等着，量不出「同时在路上几个」「后问的先回」「`off` 不等扣着的判官」。这里照同样的协议另起一个：握手、登记照
//! 答，别的每个调用在自己的线程上调测试给的答法，答法可以等（[`Hold`]）。只给测试用，不联网、不真的睡。

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, PipeWriter, Write};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use miyu_ext::{Core, Extension};
use serde_json::{Map, Value, json};

type Answer = Arc<dyn Fn(&Value) -> Result<Value, Value> + Send + Sync>;

#[derive(Default)]
struct Seen {
    received: Mutex<Vec<Value>>,
    answers: Mutex<HashMap<String, Answer>>,
    waiting: Mutex<HashMap<String, Sender<Result<Value, Value>>>>,
}

/// 能扣住回答的假核心。丢掉时关上扩展的输入。
pub struct HeldCore {
    seen: Arc<Seen>,
    writer: Arc<Mutex<Option<PipeWriter>>>,
    next: AtomicU64,
}

fn write(writer: &Mutex<Option<PipeWriter>>, message: &Value) {
    if let Some(pipe) = writer.lock().unwrap().as_mut() {
        let _ = writeln!(pipe, "{message}").and_then(|()| pipe.flush());
    }
}

impl HeldCore {
    /// 起 `ext`，握手时交 `config`，等它登记完（最多 10 秒），交回假核心和连着它的 `Core`。
    pub fn start(mut ext: Extension, config: &Map<String, Value>) -> (HeldCore, Core) {
        let (ready, client) = channel::<Core>();
        let ready = Mutex::new(ready);
        ext.ready(move |core| {
            let _ = ready.lock().unwrap().send(core.clone());
        });
        let (into_ext, to_ext) = std::io::pipe().unwrap();
        let (from_ext, out_of_ext) = std::io::pipe().unwrap();
        std::thread::spawn(move || ext.run_with(BufReader::new(into_ext), Box::new(out_of_ext)));
        let seen = Arc::new(Seen::default());
        let writer = Arc::new(Mutex::new(Some(to_ext)));
        let hello = json!({"protocol": miyu_ext::PROTOCOL[0], "config": config, "language": "en",
                           "account": "admin", "core": {"version": "0.0.0"}});
        let (reading, written) = (Arc::clone(&seen), Arc::clone(&writer));
        std::thread::spawn(move || read_all(&reading, &written, &hello, BufReader::new(from_ext)));
        let client = client.recv_timeout(Duration::from_secs(10)).unwrap();
        let core = HeldCore {
            seen,
            writer,
            next: AtomicU64::new(0),
        };
        (core, client)
    }

    /// 扩展调 `method` 时用 `answer` 答（`Err` 照 JSON-RPC 的错误回）；答法在每个调用自己的线程上跑，可以等。
    pub fn answer(
        &self,
        method: &str,
        answer: impl Fn(&Value) -> Result<Value, Value> + Send + Sync + 'static,
    ) {
        self.seen
            .answers
            .lock()
            .unwrap()
            .insert(method.to_string(), Arc::new(answer));
    }

    /// 扩展写来的调用：方法名和参数，照收到的先后，不算握手、登记那几样。
    pub fn calls(&self) -> Vec<(String, Value)> {
        self.seen
            .received
            .lock()
            .unwrap()
            .iter()
            .filter_map(|line| {
                let method = line["method"].as_str()?.to_string();
                (!matches!(method.as_str(), "hello" | "provide" | "package.methods"))
                    .then(|| (method, line["params"].clone()))
            })
            .collect()
    }

    /// 核心调扩展的一个方法（`method.call` 这类），最多等 10 秒：结果，或者 `{"error": …}`。
    pub fn request(&self, method: &str, params: &Value) -> Value {
        let id = format!("core-{}", self.next.fetch_add(1, Ordering::SeqCst) + 1);
        let (tell, answer) = channel();
        self.seen.waiting.lock().unwrap().insert(id.clone(), tell);
        write(
            &self.writer,
            &json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}),
        );
        answer
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap_or_else(|error| json!({"error": error}))
    }
}

impl Drop for HeldCore {
    fn drop(&mut self) {
        self.writer.lock().unwrap().take();
    }
}

/// 读扩展写来的：握手、登记照答，答案交给等着的，别的调用各起一个线程答。
fn read_all(
    seen: &Arc<Seen>,
    writer: &Arc<Mutex<Option<PipeWriter>>>,
    hello: &Value,
    reader: impl BufRead,
) {
    for line in reader.lines() {
        let Ok(line) = line else { return };
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        seen.received.lock().unwrap().push(message.clone());
        let id = message["id"].clone();
        let Some(method) = message["method"].as_str().map(str::to_string) else {
            let tell = seen
                .waiting
                .lock()
                .unwrap()
                .remove(id.as_str().unwrap_or_default());
            if let Some(tell) = tell {
                let answer = match message.get("error") {
                    Some(error) => Err(error.clone()),
                    None => Ok(message["result"].clone()),
                };
                let _ = tell.send(answer);
            }
            continue;
        };
        let fixed = match method.as_str() {
            "hello" => Some(Ok(hello.clone())),
            "provide" | "package.methods" => Some(Ok(json!({}))),
            _ => None,
        };
        if let Some(answer) = fixed {
            write(writer, &reply(&id, answer));
            continue;
        }
        let answer = seen.answers.lock().unwrap().get(&method).cloned();
        let writer = Arc::clone(writer);
        let params = message["params"].clone();
        std::thread::spawn(move || {
            let answer = match answer {
                Some(answer) => answer(&params),
                None => Err(
                    json!({"code": -32601, "message": "not answered by HeldCore",
                                   "data": {"reason": "unknown_method"}}),
                ),
            };
            write(&writer, &reply(&id, answer));
        });
    }
}

fn reply(id: &Value, answer: Result<Value, Value>) -> Value {
    match answer {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(error) => json!({"jsonrpc": "2.0", "id": id, "error": error}),
    }
}

#[derive(Default)]
struct Gate {
    /// 放开了的键；`all` 是全部放开。
    open: HashSet<String>,
    all: bool,
    /// 正扣着的个数、最多同时扣着几个、一共进来几个。
    inside: usize,
    most: usize,
    entered: usize,
}

/// 扣住回答：答法里调 [`Hold::wait`]，等测试 [`Hold::release`] 这个键（或者 [`Hold::release_all`]），最多等 `limit`。
/// 记着正扣着几个、最多同时扣着几个。
#[derive(Default)]
pub struct Hold {
    gate: Mutex<Gate>,
    wake: Condvar,
}

impl Hold {
    /// 扣住，直到 `key` 放开或者全部放开，最多 `limit`。
    pub fn wait(&self, key: &str, limit: Duration) {
        let deadline = Instant::now() + limit;
        let mut gate = self.gate.lock().unwrap();
        gate.inside += 1;
        gate.entered += 1;
        gate.most = gate.most.max(gate.inside);
        self.wake.notify_all();
        while !gate.all && !gate.open.contains(key) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            gate = self.wake.wait_timeout(gate, left).unwrap().0;
        }
        gate.inside -= 1;
        self.wake.notify_all();
    }

    /// 放开 `key`。
    pub fn release(&self, key: &str) {
        self.gate.lock().unwrap().open.insert(key.to_string());
        self.wake.notify_all();
    }

    /// 全部放开（之后来的也不扣）。
    pub fn release_all(&self) {
        self.gate.lock().unwrap().all = true;
        self.wake.notify_all();
    }

    /// 正扣着几个。
    pub fn inside(&self) -> usize {
        self.gate.lock().unwrap().inside
    }

    /// 最多同时扣着几个。
    pub fn most(&self) -> usize {
        self.gate.lock().unwrap().most
    }

    /// 一共进来过几个。
    pub fn entered(&self) -> usize {
        self.gate.lock().unwrap().entered
    }

    /// 等到正扣着的有 `n` 个，最多 `limit`；等不到的测试失败。
    pub fn wait_inside(&self, n: usize, limit: Duration) {
        let deadline = Instant::now() + limit;
        let mut gate = self.gate.lock().unwrap();
        while gate.inside != n {
            let left = deadline.saturating_duration_since(Instant::now());
            assert!(
                !left.is_zero(),
                "waited for {n} held, {} inside",
                gate.inside
            );
            gate = self.wake.wait_timeout(gate, left).unwrap().0;
        }
    }
}
