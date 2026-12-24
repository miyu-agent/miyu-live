//! 给人看的字（命令行打印的、`on` 不成时的原因），中英日三种语言，照调用的那个连接的语言挑（`Core::language`）。
//! `{0}`、`{1}` 换成参数。这些字不进模型的上下文。

/// 一句话的三种语言：中文、英文、日文。
type Three = [&'static str; 3];

/// 有哪几句。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Say {
    /// `on` 没有直播间号。
    NoRoom,
    /// 对话引擎没有装、没有就绪。
    NoEngine,
    /// 对话引擎被别的包占着。
    Busy,
    /// 对话引擎太旧，不支持禁词。
    TooOldForBanned,
    /// 对话引擎太旧，不支持「回答之间的间隔」。
    TooOldForRest,
    /// 禁词太多：{0} 个，上限 {1}。
    BannedTooMany,
    /// 第 {0} 个禁词超过 {1} 个字。
    BannedTooLong,
    /// 核心或者引擎拒了：{0} 调用，{1} 原因码，{2} 说明。
    Refused,
    /// 连不上直播间：{0}。
    Connect,
    /// 开了：{0} 直播间，{1} 会话。
    On,
    /// 关了：{0} 直播间。
    Off,
    /// 本来就关着。
    AlreadyOff,
    /// 关着。
    StatusOff,
    /// 连接：连着还没认证。
    LinkConnecting,
    /// 连接：连上了。
    LinkConnected,
    /// 连接：断了，{0} 秒后重连，{1} 原因。
    LinkRetrying,
    /// 连接：回放完了。
    LinkEnded,
    /// 登录了：{0}。
    LoggedIn,
    /// 登录了，不知道昵称。
    LoggedInUnknown,
    /// 没有登录。
    Anonymous,
    /// 凭据失效，改成匿名。
    Rejected,
    /// 交给引擎 {0} 条（记进会话、告诉引擎都成了的，`tally.written`），记不进会话 {1} 条，告诉引擎失败 {2} 条，排满丢掉 {3} 条
    /// （施工 LV-61 丁：原来第一格写「记进会话」，可是记进了会话、没交给引擎的不算在里面）。
    Tally,
    /// 流量：连接交来的，弹幕、礼物、醒目留言、上舰、进场、关注、分享、别的（{0}～{7}）。
    TrafficIn,
    /// 流量：给 AI 看的行，付费、点名、普通（{0}～{2}）；摘要，刷屏、小礼物（{3}、{4}）；带禁词没念的句子（{5}）；交给
    /// 引擎以后等太久、没轮到回答的（{6}，施工 LV-71）。
    TrafficOut,
    /// 流量：筛子丢掉的，禁词、表情、空的、刷屏合并、候选池满、等太久（{0}～{5}）。
    TrafficDropped,
    /// 流量：判断了几次（{0}）、其中要接几次（{1}）、等判断太久没用上几条（{2}，施工 LV-41 丙）、引擎排满没交出去几条
    /// （{3}）（施工 LV-35 戊）。
    TrafficJudged,
    /// 流量（都接的时候）：引擎排满没交出去几条（{0}）。
    TrafficBusy,
    /// 沙盒开着。
    SandboxOn,
    /// 沙盒关着。
    SandboxOff,
    /// 开着时改沙盒没改成（施工 LV-28 乙）：{0} 原因码；直播会话的沙盒还开着。
    SandboxStillOn,
    /// 同上，直播会话的沙盒还关着。
    SandboxStillOff,
    /// 设置里选的对话模型不可用，直播会话已经改成跟随默认（施工 LV-65）。
    ModelGone,
    /// 接弹幕：由模型判断（施工 LV-35 戊）。
    ReplyModel,
    /// 接弹幕：都接。
    ReplyAll,
    /// 判断要不要接弹幕用的原文或者出厂参数坏了：{0} 是哪里坏了（施工 LV-31 丙第 1 条，`on` 拒绝）。
    JudgeBroken,
    /// AI 的字幕文件：{0}。
    AiFile,
    /// 听到的字幕文件：{0}。
    HeardFile,
    /// 字幕网页：{0}。
    SubtitlePage,
    /// 后台日志：{0}。
    LogFile,
    /// 扫码：请扫，{0} 秒内有效，图在 {1}。
    ScanThis,
    /// 还没扫。
    Waiting,
    /// 扫了，没确认。
    Scanned,
    /// 登录成功：{0}。
    LoginDone,
    /// 已经登录：{0}。
    AlreadyLoggedIn,
    /// 登录出错：{0} 原因码，{1} 说明。
    LoginFailed,
    /// 退出登录了。
    LoggedOut,
    /// 凭据文件读不出、格式不对，当作没有登录。
    CredentialsUnreadable,
    /// 直播关着、设置里没有直播间号（施工 LV-40 甲）。
    AutoNoRoom,
    /// 直播还没自己连上：{0} 原因（已有的那几句），{1} 秒后再试（施工 LV-40 甲）。
    AutoRetrying,
    /// 直播被 `miyu live off` 停住了（施工 LV-40 甲）。
    AutoPaused,
    /// `off` 的回话后面那一句：设置里的直播间号还在（施工 LV-40 甲）。
    OffKeepsRoom,
    /// 直播间会话的标题：{0} 房间号（施工 LV-40 补）。
    RoomTitle,
    /// 现在生效的每分钟处理的弹幕：{0} 条（施工 LV-41 乙）。
    Budget,
    /// 判断用的模型：{0}（施工 LV-49 乙）；思考程度：{1}（施工 LV-50）。
    JudgeModel,
    /// 思考程度没设：跟随模型的设置（施工 LV-50）。
    JudgeEffortFollow,
    /// 判断用的模型没选：跟随 Miyu 的设置。
    JudgeModelFollow,
    /// 选的判断用的模型用不了：{0} 模型，{1} 核心回的码。
    JudgeModelGone,
    /// 在不在播（施工 LV-64，下同；{0} 是没在播时没交给 AI 的弹幕和礼物）：在播。
    AirLive,
    /// 读不到在不在播，当成在播。
    AirUnknown,
    /// 没在播，等开播：只连着。
    AirWaiting,
    /// 还没连上过，不知道在不在播。
    AirChecking,
    /// 人用 `miyu live on --now` 开的。
    AirForced,
    /// 不带 `--now` 的 `on` 的回话：直播间现在没在播，开播以后自动开始，想马上开用 `--now`（施工 LV-64 复核）。
    OnWaiting,
    /// 同上，还不知道在不在播。
    OnChecking,
}

// 一张表：一句一行，拆开反而难找。
#[allow(clippy::too_many_lines)]
fn three(say: Say) -> Three {
    match say {
        Say::NoRoom => [
            "直播间号没有填：运行 miyu live on <直播间号>，或者在设置里填写直播间号。",
            "No room number: run miyu live on <room>, or set the room in the settings.",
            "配信ルームの番号がありません。miyu live on <番号> を実行するか、設定で番号を入力してください。",
        ],
        Say::NoEngine => [
            "对话引擎的包没有装或者没有就绪（总线上没有可用的 conversation）。",
            "The conversation engine package is not installed or not ready (no conversation on the bus).",
            "会話エンジンのパッケージが未インストールか、まだ準備できていません（バスに conversation がありません）。",
        ],
        Say::Busy => [
            "对话引擎正被别的软件包占用。",
            "The conversation engine is in use by another package.",
            "会話エンジンは別のパッケージが使用中です。",
        ],
        Say::TooOldForBanned => [
            "对话引擎的版本太旧，不支持禁词：请更新对话引擎的包。",
            "The conversation engine is too old to support banned words: update the engine package.",
            "会話エンジンが古く、禁止ワードに対応していません。エンジンのパッケージを更新してください。",
        ],
        Say::TooOldForRest => [
            "对话引擎的版本太旧，不能照直播包的要求开场景：请更新对话引擎的包。",
            "The conversation engine is too old to open the scene the way the live package needs: update the engine package.",
            "会話エンジンが古く、ライブ配信パッケージが必要とする形でシーンを開けません。エンジンのパッケージを更新してください。",
        ],
        Say::BannedTooMany => [
            "禁词有 {0} 个，超过了能交给对话引擎的上限 {1} 个，请删掉一些。",
            "There are {0} banned words, more than the {1} the conversation engine accepts; remove some.",
            "禁止ワードが {0} 個あり、会話エンジンに渡せる上限 {1} 個を超えています。いくつか削除してください。",
        ],
        Say::BannedTooLong => [
            "第 {0} 个禁词超过 {1} 个字，对话引擎不收，请改短。",
            "Banned word number {0} is longer than {1} characters, which the conversation engine does not accept; shorten it.",
            "{0} 番目の禁止ワードが {1} 文字を超えており、会話エンジンが受け付けません。短くしてください。",
        ],
        Say::Refused => [
            "{0} 被拒绝：{1}（{2}）",
            "{0} was refused: {1} ({2})",
            "{0} が拒否されました：{1}（{2}）",
        ],
        Say::Connect => [
            "连不上直播间：{0}",
            "Cannot connect to the room: {0}",
            "配信ルームに接続できません：{0}",
        ],
        Say::On => [
            "直播开着：直播间 {0}，会话 {1}",
            "Live is on: room {0}, session {1}",
            "ライブ中：ルーム {0}、セッション {1}",
        ],
        Say::Off => [
            "直播关了：直播间 {0}（会话留着）",
            "Live is off: room {0} (the session is kept)",
            "ライブを終了しました：ルーム {0}（セッションは残ります）",
        ],
        Say::AlreadyOff => [
            "直播本来就关着。",
            "Live was already off.",
            "ライブはもともとオフです。",
        ],
        Say::StatusOff => ["直播：关着", "Live: off", "ライブ：オフ"],
        Say::LinkConnecting => ["连接：正在连", "Connection: connecting", "接続：接続中"],
        Say::LinkConnected => ["连接：连上了", "Connection: connected", "接続：接続済み"],
        Say::LinkRetrying => [
            "连接：断了，{0} 秒后重连（{1}）",
            "Connection: lost, retrying in {0} s ({1})",
            "接続：切断、{0} 秒後に再接続（{1}）",
        ],
        Say::LinkEnded => [
            "连接：回放完了",
            "Connection: the replay has ended",
            "接続：再生が終わりました",
        ],
        Say::LoggedIn => ["登录了：{0}", "Logged in: {0}", "ログイン中：{0}"],
        Say::LoggedInUnknown => [
            "登录了（还不知道昵称）",
            "Logged in (nickname not known yet)",
            "ログイン中（ニックネーム未取得）",
        ],
        Say::Anonymous => [
            "没有登录，看不到观众的名字",
            "Not logged in: viewers' names are hidden",
            "未ログインのため、視聴者の名前は見えません",
        ],
        Say::Rejected => [
            "登录凭据失效了，照匿名接着连，看不到观众的名字",
            "The login was rejected; connected anonymously, so viewers' names are hidden",
            "ログイン情報が無効になったため匿名で接続しています。視聴者の名前は見えません",
        ],
        Say::Tally => [
            "交给引擎 {0} 条；记不进会话 {1} 条；告诉引擎失败 {2} 条；排满丢掉 {3} 条",
            "Lines handed to the engine: {0}; not recorded: {1}; engine not told: {2}; dropped from a full queue: {3}",
            "エンジンに渡した行 {0} 件、記録失敗 {1} 件、エンジンへの通知失敗 {2} 件、キュー超過で破棄 {3} 件",
        ],
        Say::TrafficIn => [
            "连接交来：弹幕 {0}、礼物 {1}、醒目留言 {2}、上舰 {3}、进场 {4}、关注 {5}、分享 {6}、别的 {7}",
            "From the room: chat {0}, gifts {1}, paid messages {2}, memberships {3}, entries {4}, follows {5}, shares {6}, other {7}",
            "ルームから：コメント {0}、ギフト {1}、スーパーチャット {2}、メンバーシップ {3}、入室 {4}、フォロー {5}、シェア {6}、その他 {7}",
        ],
        Say::TrafficOut => [
            "给 AI 看的行：付费 {0}、点名 {1}、普通 {2}；摘要：刷屏 {3}、小礼物 {4}；没念的句子 {5}；等太久没轮到回答的 {6} 条",
            "Lines shown to the AI: paid {0}, named {1}, plain {2}; summaries: repeated {3}, small gifts {4}; sentences not spoken {5}; lines not answered because they waited too long {6}",
            "AI に見せた行：有料 {0}、名指し {1}、通常 {2}／まとめ：連投 {3}、小さなギフト {4}／読み上げなかった文 {5}／順番が来ず時間切れで答えなかった行 {6}",
        ],
        Say::TrafficDropped => [
            "筛子丢掉：禁词 {0}、表情 {1}、空的 {2}、刷屏合并 {3}、候选池满 {4}、等太久 {5}",
            "Dropped by the filter: banned {0}, emotes {1}, empty {2}, repeated {3}, pool full {4}, waited too long {5}",
            "フィルターで除外：禁止ワード {0}、スタンプ {1}、空 {2}、連投 {3}、候補が満杯 {4}、待ち時間切れ {5}",
        ],
        Say::TrafficJudged => [
            "判断 {0} 次，其中要接 {1} 次；等判断太久没用上 {2} 条；引擎排满没交出去 {3} 条",
            "Judged {0} times, {1} of them to answer; dropped after waiting too long for the judge: {2}; not handed over because the engine was full: {3}",
            "判断 {0} 回、そのうち応じる {1} 回／判断待ちが長すぎて使わなかった {2} 件／エンジンが満杯で渡せなかった {3} 件",
        ],
        Say::TrafficBusy => [
            "引擎排满没交出去 {0} 条",
            "Not handed over because the engine was full: {0}",
            "エンジンが満杯で渡せなかった {0} 件",
        ],
        Say::SandboxOn => [
            "沙盒：开着。主人对着麦克风直接对 AI 说的那一轮可以用全部功能；观众引起的轮和 AI 主动开口的轮只能在会话的工作目录里读写、执行",
            "Sandbox: on. A turn the owner starts by speaking to the AI at the microphone can use everything; turns started by viewers or by the AI itself can only read, write and run things in the session's working folder",
            "サンドボックス：オン。オーナーがマイクで AI に直接話しかけたターンはすべての機能を使えます。視聴者や AI 自身が始めたターンはセッションの作業フォルダ内でのみ読み書き・実行できます",
        ],
        Say::SandboxOff => [
            "沙盒：关着。每一轮都按会话的权限级别运行，观众的一条弹幕引起的轮也能在这台电脑上读写文件、执行命令",
            "Sandbox: off. Every turn runs at the session's permission level; a turn started by one viewer's chat message can also read and write files and run commands on this computer",
            "サンドボックス：オフ。すべてのターンがセッションの権限レベルで動きます。視聴者のコメント 1 件で始まったターンも、このコンピューターでファイルの読み書きやコマンドの実行ができます",
        ],
        Say::SandboxStillOn => [
            "沙盒没有改成：{0}。现在这场直播里沙盒还是开着。",
            "The sandbox was not changed: {0}. In this live session the sandbox is still on.",
            "サンドボックスを変更できませんでした：{0}。このライブでは、サンドボックスはまだオンです。",
        ],
        Say::SandboxStillOff => [
            "沙盒没有改成：{0}。现在这场直播里沙盒还是关着。",
            "The sandbox was not changed: {0}. In this live session the sandbox is still off.",
            "サンドボックスを変更できませんでした：{0}。このライブでは、サンドボックスはまだオフです。",
        ],
        Say::ModelGone => [
            "选定的对话模型不可用，已改用默认的对话模型",
            "The chosen chat model is not available; the default chat model is used instead",
            "選択した会話モデルが使えないため、既定の会話モデルを使っています",
        ],
        Say::ReplyModel => [
            "接弹幕：由模型判断",
            "Answering chat: the model decides",
            "コメントへの応答：モデルが判断",
        ],
        Say::ReplyAll => [
            "接弹幕：都接",
            "Answering chat: answer all",
            "コメントへの応答：すべて応じる",
        ],
        Say::JudgeBroken => [
            "判断要不要接弹幕用的原文或者出厂参数坏了（{0}），这是直播包打包的问题：请重新安装直播包。",
            "The texts or factory parameters for deciding whether to answer chat are broken ({0}); the live package was packaged wrongly: reinstall it.",
            "コメントに応じるかを判断するための原文または初期パラメーターが壊れています（{0}）。ライブ配信パッケージの梱包の問題です。再インストールしてください。",
        ],
        Say::AiFile => ["AI 的字幕：{0}", "AI subtitle: {0}", "AI の字幕：{0}"],
        Say::HeardFile => [
            "听到的字幕：{0}",
            "Heard subtitle: {0}",
            "聞き取った字幕：{0}",
        ],
        Say::SubtitlePage => [
            "字幕网页（给 OBS 的浏览器来源用）：{0}",
            "Subtitle page (for OBS's Browser source): {0}",
            "字幕ページ（OBS のブラウザソース用）：{0}",
        ],
        Say::LogFile => ["后台日志：{0}", "Event log: {0}", "イベントログ：{0}"],
        Say::ScanThis => [
            "请用直播平台的手机客户端扫这个二维码（{0} 秒内有效；图片在 {1}）：",
            "Scan this QR code with the platform's phone app (valid for {0} s; image at {1}):",
            "配信プラットフォームのスマホアプリでこの QR コードを読み取ってください（{0} 秒有効、画像は {1}）：",
        ],
        Say::Waiting => [
            "等你扫码……",
            "Waiting for the scan…",
            "読み取りを待っています…",
        ],
        Say::Scanned => [
            "已扫码，请在手机上确认。",
            "Scanned; confirm on the phone.",
            "読み取りました。スマホで確認してください。",
        ],
        Say::LoginDone => ["登录成功：{0}", "Logged in: {0}", "ログインしました：{0}"],
        Say::AlreadyLoggedIn => [
            "已经登录：{0}",
            "Already logged in: {0}",
            "ログイン済み：{0}",
        ],
        Say::LoginFailed => [
            "登录出错：{0}（{1}）",
            "Login failed: {0} ({1})",
            "ログインに失敗しました：{0}（{1}）",
        ],
        Say::CredentialsUnreadable => [
            "登录凭据文件读不出或者格式不对，当作没有登录；可以运行 miyu live login 重新登录。",
            "The login file cannot be read or is malformed, so you are treated as logged out; run miyu live login to log in again.",
            "ログイン情報のファイルが読めないか形式が正しくないため、未ログインとして扱います。miyu live login で再ログインできます。",
        ],
        Say::LoggedOut => ["退出登录了。", "Logged out.", "ログアウトしました。"],
        // 自己开（施工 LV-40 甲）。
        Say::AutoNoRoom => [
            "直播：关着（没有设置直播间号，在设置里填上就会自动连上）",
            "Live: off (no room number is set; fill one in in the settings and it connects by itself)",
            "ライブ：オフ（配信ルームの番号が設定されていません。設定で入力すると自動で接続します）",
        ],
        Say::AutoRetrying => [
            "直播：还没连上（{0}），{1} 秒后再试",
            "Live: not connected yet ({0}); trying again in {1} s",
            "ライブ：まだ接続していません（{0}）。{1} 秒後に再試行します",
        ],
        Say::AutoPaused => [
            "直播：停着（用 miyu live off 停的，miyu live on 恢复）",
            "Live: stopped (by miyu live off; run miyu live on to resume)",
            "ライブ：停止中（miyu live off で停止しました。miyu live on で再開します）",
        ],
        Say::OffKeepsRoom => [
            "设置里的直播间号还在，运行 miyu live on 恢复。",
            "The room number in the settings is kept; run miyu live on to resume.",
            "設定の配信ルーム番号は残っています。miyu live on で再開できます。",
        ],
        // 直播间会话的标题（施工 LV-40 补）。
        Say::RoomTitle => ["直播间 {0}", "Live room {0}", "配信ルーム {0}"],
        // 判断用的模型（施工 LV-49 乙）。
        Say::JudgeModel => [
            "判断用的模型：{0}；思考程度：{1}",
            "Model for deciding: {0}; thinking effort: {1}",
            "判断に使うモデル：{0}／思考の程度：{1}",
        ],
        Say::JudgeEffortFollow => [
            "跟随模型的设置",
            "following the model's setting",
            "モデルの設定に従う",
        ],
        Say::JudgeModelFollow => [
            "跟随 Miyu 的设置",
            "following the Miyu settings",
            "Miyu の設定に従う",
        ],
        Say::JudgeModelGone => [
            "判断用的模型 {0} 用不了（{1}），这时的弹幕照判不了处理；请在设置里另选一个",
            "The model for deciding, {0}, is not available ({1}); chat is treated as undecided until you pick another in the settings",
            "判断に使うモデル {0} が使えません（{1}）。設定で別のモデルを選ぶまで、コメントは判断できなかったものとして扱います",
        ],
        // 在不在播（施工 LV-64）。
        Say::AirLive => [
            "直播间：在播，AI 在直播里说话（没在播时没交给 AI 的弹幕和礼物 {0} 条）",
            "Room: live, the AI talks in the stream (chat and gifts not handed to the AI while not live: {0})",
            "配信ルーム：配信中。AI は配信で話します（配信していない間に AI に渡さなかったコメントとギフト：{0} 件）",
        ],
        Say::AirUnknown => [
            "直播间：读不到在不在播，当成在播，AI 在直播里说话（没在播时没交给 AI 的弹幕和礼物 {0} 条）",
            "Room: cannot tell whether it is live, so it is treated as live and the AI talks in the stream (chat and gifts not handed to the AI while not live: {0})",
            "配信ルーム：配信中かどうか分からないため、配信中として扱います。AI は配信で話します（配信していない間に AI に渡さなかったコメントとギフト：{0} 件）",
        ],
        Say::AirWaiting => [
            "直播间：没在播，等开播。现在只连着直播间，AI 不说话，平常的语音对话照常；开播以后自动开始（没在播时没交给 AI 的弹幕和礼物 {0} 条）",
            "Room: not live, waiting for the stream to start. Only connected to the room: the AI does not talk and your usual voice conversation works as normal; it starts by itself when the stream starts (chat and gifts not handed to the AI while not live: {0})",
            "配信ルーム：配信していません。開始を待っています。いまはルームに接続しているだけで、AI は話さず、普段の音声会話はそのまま使えます。配信が始まると自動で始まります（配信していない間に AI に渡さなかったコメントとギフト：{0} 件）",
        ],
        Say::AirChecking => [
            "直播间：还不知道在不在播，连上以后再看；这之前 AI 不说话（没在播时没交给 AI 的弹幕和礼物 {0} 条）",
            "Room: not known yet whether it is live; this is checked once connected, and until then the AI does not talk (chat and gifts not handed to the AI while not live: {0})",
            "配信ルーム：配信中かどうかはまだ分かりません。接続してから確認し、それまで AI は話しません（配信していない間に AI に渡さなかったコメントとギフト：{0} 件）",
        ],
        Say::AirForced => [
            "直播间：用 miyu live on --now 手动开的，不管在不在播，AI 都在直播里说话，直到 miyu live off（没在播时没交给 AI 的弹幕和礼物 {0} 条）",
            "Room: started by hand with miyu live on --now, so the AI talks in the stream whether or not it is live, until miyu live off (chat and gifts not handed to the AI while not live: {0})",
            "配信ルーム：miyu live on --now で手動で開始しました。配信中かどうかに関係なく、miyu live off まで AI は配信で話します（配信していない間に AI に渡さなかったコメントとギフト：{0} 件）",
        ],
        Say::OnWaiting => [
            "直播间现在没在播：只连着，开播以后自动开始。想不等开播马上开始，运行 miyu live on --now。",
            "The room is not live now: it stays connected and starts by itself when the stream starts. To start now without waiting, run miyu live on --now.",
            "配信ルームはいま配信していません。接続したまま、配信が始まると自動で始まります。待たずにすぐ始めるには miyu live on --now を実行してください。",
        ],
        Say::OnChecking => [
            "还不知道直播间现在在不在播：连上以后照在不在播算，没在播就等开播。想不等开播马上开始，运行 miyu live on --now。",
            "It is not known yet whether the room is live: once connected, it follows whether the room is live and waits for the stream if it is not. To start now without waiting, run miyu live on --now.",
            "配信ルームが配信中かどうかはまだ分かりません。接続後は配信中かどうかに従い、配信していなければ開始を待ちます。待たずにすぐ始めるには miyu live on --now を実行してください。",
        ],
        // 预算（施工 LV-41 乙）。
        Say::Budget => [
            "每分钟处理的弹幕：{0} 条",
            "Chat handled per minute: {0}",
            "1 分間に処理するコメント：{0} 件",
        ],
    }
}

/// 照语言（`zh`、`en`、`ja`，别的照英文）挑一句，`{0}`、`{1}`…… 换成 `args`。
#[must_use]
pub fn say(language: &str, what: Say, args: &[&str]) -> String {
    pick(language, three(what), args)
}

/// 从中文、英文、日文三句里照语言挑一句，填上 `args`（同 [`say`]）。
#[must_use]
pub fn pick(language: &str, [zh, en, ja]: [&str; 3], args: &[&str]) -> String {
    let mut text = match language {
        "zh" => zh,
        "ja" => ja,
        _ => en,
    }
    .to_string();
    for (n, arg) in args.iter().enumerate() {
        text = text.replace(&format!("{{{n}}}"), arg);
    }
    text
}

#[cfg(test)]
mod tests;
