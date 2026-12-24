# LV-80 AI 动笔以前，把 OBS 正在推的画面放进会话

## 为什么

见语音仓库 LV-79。项目主人（2026-12-24）：「回答问题的时候必须先看当前画面，不然感觉会已读乱回，信息也会滞后。」用的模型本来就能看图（真实记录：一张 2000×1125 的约 1080 token，1280 宽的约 800）。

画面从 OBS 拿，不截桌面：观众看到什么 AI 就看到什么，没有推出去的东西 AI 也看不到。

## 改什么

### 甲、向 OBS 要画面（新的 crate `crates/live-obs`，不认识直播和核心）

OBS 自带的 WebSocket 服务（协议 5.x）：连接、握手（要密码的照协议的 SHA-256 加盐应答），`GetCurrentProgramScene` 拿当前场景，`GetSourceScreenshot`（`jpg`，宽 1280，质量 80；数由主会话量完再定，写成常量）拿一张。

- 连接留着重用，断了下一次要的时候再连；连不上的 30 秒里不再试。一次从头到尾最多 1 秒。
- 地址、密码从 OBS 自己的配置读（Linux `~/.config/obs-studio/plugin_config/obs-websocket/config.json`，macOS、Windows 各自的位置，Flatpak 的一并试），用户什么都不用填；服务没开（`server_enabled` 是假、连不上）就当没有画面。密码只在内存里，不写日志、报错、状态。
- 传输隔在接口后面，测试里换成假的；带凭据的结构体调试输出不打印值。

### 乙、`stage.look`

清单 `[export]` 加方法 `stage.look`（只许对话引擎调，照 `stage.event` 现在怎么限的）；交场景时带 `look: true`。收到以后：

1. 向 OBS 要一张；拿不到的回 `{}`。
2. 和上一张放进会话的比（缩小成很小的灰度图逐格比，门槛写成常量）：几乎没变、而且上一张放进去还不到 60 秒的，回 `{}`，不再放。上下文被压缩、清空以后（收到 `cleared`）一定重新放一张。
3. `blob.put` 传上去，`session.send` 记成一行旁听（`venue.ambient: true`，`as.external` 是 `live:screen`，名字 `screen`），附件是这张图，字是 `(picture of the stream at 20:31:07)`（那一刻的时间）。回 `{"seq": …}`。

先核对：旁听的行带的图片，核心在下一次请求里是真的把图给模型，还是只写个「有一张图」（`venues.md`、`internal/blueprint/venues.md`、核心代码，只读）；场所会话造的时候 `images` 是不是开着；旧会话是 `images: false` 造的能不能改。模型看不到图的停下来写明，不要往下做。

### 丙、设置和状态

- 「直播会话」一节加一个开关 `session.screen`「让 AI 看直播画面」，默认**开**，马上生效；说明写清楚：需要在 OBS 里打开 WebSocket 服务（菜单 工具 → WebSocket 服务器设置），AI 看到的是 OBS 正在推的画面，图片会发给你配置的模型。
- `status` 一句：看得到（上一张几秒以前）、OBS 的 WebSocket 没有打开（怎么开）、关着。
- README 中英文照实写一小节。

### 丁、说明

`INTRO` 里「Nothing else from the stream reaches you: not the picture …」那一句和画面有了以后的事实不符，由主会话在 LV-77（第九版）里一起改，这一步不碰 `words.rs`。

## 验收

1. `live-obs`：假的 WebSocket 对端：握手有密码、没密码、密码错；拿到图；中途断线再连；超时；密码不出现在任何输出里。
2. `stage.look`：拿到的记成一行带图、回序号；几乎一样的回 `{}`；60 秒以后、`cleared` 以后重新放；OBS 没开回 `{}` 并且 1 秒以内回。
3. 开关关着：交场景不带 `look`，`stage.look` 回 `{}`。
4. 改坏证明：一样的也放；密码进日志（测试查得出）。
5. 许可证清单更新；门禁同 LV-61。端到端：假 OBS 加进 `tools/e2e/`，查每一轮以前会话里有一张图。

## 没验的要写明

真 OBS（项目主人机器上的 33.0.3，WebSocket 服务现在没有打开）、真模型看图答得对不对，由主会话量。

## 结果（帮手，2026-12-24）

没有提交、没有推送、没有 `git add`。编译和测试都经实验目录的 `cargo-live.sh`，设了 `CARGO_NET_OFFLINE=true`。没有起 `miyu`、直播包、语音助手，没有联网，没有调模型；没有连真的 OBS，没有读它的配置文件（测试用的都是临时目录里的假配置）。只看过装好的 OBS 程序自带的语言文件，用来写对菜单和勾选框的名字。没有碰 `words.rs`、`words/tests.rs`、`intro.rs`、`docs/prompt-ledger.md`。

### 先核对的（核心 v2026.12.6，只读代码，没有真跑）

- **看得到**：旁听的行进了 `session.respond` 的 `to`，图块原样接在那一行后面，由驱动交给模型（`miyu-assemble` 的 `render/opening.rs` → `group.rs` 的 `line`）。没进 `to` 的只在群聊近况里剩一行字，没有图。
- **`images`**：场所会话的 `images: false` 只管 AI 能不能往外显示图片，不挡进来的图，旧会话不用改。
- **画面总是触发条**：核心把 `to` 按序号排，最后一条当触发条，画面是开轮前才记的，总在最后。所以工具看到的「是谁要的」就是画面那一行的身份。主会话据此定了 `owner` 那一格。

### 和施工单不一样的约定（主会话 2026-12-24 定的）

- 参数多一格可选的 `owner`：引擎只在这一轮全是主人说的时候带 `true`，画面记成 `live:owner`；没带的一律记 `live:screen`，另带 `trusted: true`。
- 回应是 `{"seq"}`、`{"same": true}` 或者 `{}`：没变的和拿不到的分得开。

### 做法

- **`crates/live-obs`**（新的）：找配置、连接、握手、要图，不认识直播和核心。连接留着重用；断了当场重连一次；连不上的 30 秒里不再试，但是配置变了（人刚打开服务、改了密码）马上再试。
- **`screen.rs`、`service/look.rs`**（新的）：`stage.look`。先向 OBS 要一张 64 宽的 PNG，换成灰度逐格比；变了才要 1280 宽、质量 80 的 JPEG。缩小由 OBS 做，这一头不用解 JPEG。
- **一定重新放的**：满 60 秒、收到 `cleared`、换了会话。另加两种施工单没写的：
  - 上一张放进去以后没有开成一轮（引擎收回了、让它停了）。那一行没进 `to`，模型没看到过图。靠引擎推来的 `round` 的 `started` 认。
  - 拖过了引擎等的 1.5 秒，引擎已经不要那一张了。
- **只给正交着场景的那个会话**。别的会话来问、没交场景、设置里关着，都回 `{}`，不碰 OBS。
- **开着时打开开关**：场景是没带 `look` 交的，引擎不会来问，所以重交一次场景，正在说的那一句会停下。关掉不用重交。
- **谁能调**：和 `stage.event` 一样，不看是谁调的，总线上的软件包都能调。

### 验收

| 条 | 结果 | 测试 |
|---|---|---|
| 1. `live-obs` | 过 | 16 条：有密码、没密码、密码错、中途断线、到时限、连不上歇 30 秒、密码不出现在任何输出里。密码的应答和协议文档的例子、另外用 Python 算的一组都对得上 |
| 2. `stage.look` | 过 | `screen::tests` 9 条、`service::tests::look` 3 条 |
| 3. 开关关着 | 过 | `the_switch_decides_and_applies_at_once` |
| 没带 `owner` 一定不是主人 | 过 | `screen::tests::only_the_engines_word_makes_it_the_owners_line` |
| 4. 改坏证明 | 过 | 见下 |
| 5. 许可证、门禁 | 过 | 清单已更新；`fmt`、`clippy`（本机、Windows 目标）、`doc`、`test`、`xtask licenses` 都是 rc=0；整仓 488 条测试通过，其中 `miyu-live` 338 条（原来 326）、`live-obs` 16 条；没有超过 500 行的 `.rs` |
| 5. 端到端 | **没有跑** | 写了 `tools/e2e/fake_obs.py`，`run-live.sh`、`check_live.py` 加了对应的几步和判定；要等语音仓库的 LV-79 |
| 发布版 | 编好 | 2026-12-24 19:10:23，`target/release/miyu-live`，9868120 字节 |

改坏证明，一处一处改，改回以后 `cmp` 一样：

- 一样的也放：3 条红，有 `an_unchanged_picture_is_not_put_again`。
- 密码打印出来：`live-obs` 2 条红，有 `the_password_is_not_printed`。
- 密码进日志：`without_a_picture_nothing_is_recorded` 红。
- 一律记成主人：`only_the_engines_word_makes_it_the_owners_line` 红。
- 收到 `cleared` 不重新放：2 条红。

假的 OBS 服务是另外用 Python 写的，`live-obs` 的真连接对它跑通过：拿到图、密码错、服务关了，各一次。

### 登记簿要加的一行

`docs/prompt-ledger.md` 归主会话改，这一步没有动。给模型看的新的一句在 `screen.rs` 的 `text`：

- 原文：`(picture of the stream at 20:31:07)`，时间是本机时区的时、分、秒。
- 什么时候进上下文：每次放一张画面，这一句和图一起；没变的不放。
- 为什么：说明这张图是什么、什么时候的；AI 回答得晚时知道画面是哪一刻的。

### 要主会话用真 OBS 量的

`crates/live-obs/examples/shot.rs` 是量的工具，密码不打印：

```sh
cargo run -p live-obs --example shot -- <存到哪个文件.jpg> [几张] [宽] [质量]
```

它照标准位置找 OBS 的配置，要小图和大图各几张，印出字节数和毫秒数。先要在 OBS 里打开 WebSocket 服务器。

### 没验的、拿不准的

- **真 OBS**：协议照记得的写。拿不准的字段名有两处，都留了退路或者会说出来：场景名先看 `sceneName`，没有再看 `currentProgramSceneName`；截图的格式写 `jpg`，OBS 不认的话会回状态码，记进后台日志。
- **真模型看图答得对不对**，没有量。
- **没有量过的数**：宽 1280、质量 80、小图 64 宽、一格差 12、变了不到千分之五算没变、60 秒。改一行字这样的小变化可能算「没变」，最多晚 60 秒看到。
- **上下文长得更快**：1280 宽的一张约 800 token，每一轮都换画面的话，压缩（线是 57900）会更频繁。
- **判断接不接弹幕的模型**也会在群聊记录里看到画面那一行字（没有图）。
- **看到没改的**：`stage::tests::air::a_live_start_within_ten_seconds_keeps_the_scene` 在机器很忙的时候红过一次。原因是「下播」的通知正好在交场景的那一瞬间到：场景还没算交了，10 秒的等待没有记上，交完马上就关。程序也有这个小窗口（LV-64 的代码，这一步没有动），临时加两处延迟能稳定重现。
- 新加的依赖：`jiff`（写本机时间，核心也用它）。`sha2`、`base64`、`png` 依赖树里本来就有。
