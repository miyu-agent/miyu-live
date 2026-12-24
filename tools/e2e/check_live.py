# 端到端的证据和判断（施工 LV-10 验收第 2 条）：从数据根的会话日志、字幕的变化记录里取，逐条印出来，每一项印「通过」
# 或者「不通过」和依据。
#   python3 -I check_live.py <数据根> <这一场的暂存目录> <miyu live on 的 Unix 秒> <miyu live off 的 Unix 秒>
import datetime, glob, json, sys

home, d, on, off = sys.argv[1], sys.argv[2], float(sys.argv[3]), float(sys.argv[4])
VENUE = "live:90001"


def at(event):
    return datetime.datetime.fromisoformat(event["at"].replace("Z", "+00:00")).timestamp()


def text(body):
    return "".join(block.get("text", "") for block in body.get("blocks", []))


events = []
for path in sorted(glob.glob(home + "/root/sessions/*/0*.jsonl")):
    lines = [json.loads(line) for line in open(path, encoding="utf-8")]
    if any(e["kind"] == "message.user" and (e.get("by") or {}).get("venue") == VENUE for e in lines):
        events = lines
        live_session = path.replace("\\", "/").split("/")[-2]
        break
if not events:
    print("不通过：没有找到 live:90001 的会话")
    sys.exit(1)

users, turns, answers = [], [], []
for e in events:
    k, b = e["kind"], e.get("body", {})
    if k == "message.user":
        users.append((e["seq"], at(e), (e.get("by") or {}).get("id"), (b.get("venue") or {}).get("name"), text(b)))
        print(f"{at(e):.3f} seq={e['seq']} user by={json.dumps(e.get('by'), ensure_ascii=False)} venue={json.dumps(b.get('venue'), ensure_ascii=False)} text={text(b)}")
    elif k == "turn.started":
        turns.append((e["seq"], b.get("triggers"), b.get("trigger"), b.get("tail"), at(e)))
        print(f"{at(e):.3f} seq={e['seq']} turn.started triggers={b.get('triggers')} trigger={b.get('trigger')} tail={b.get('tail')}")
    elif k == "message.assistant":
        answers.append((e["seq"], text(b)))
        print(f"{at(e):.3f} seq={e['seq']} assistant: {text(b)[:120]}")
    elif k == "context.injected":
        print(f"{at(e):.3f} seq={e['seq']} note({b.get('kind')}): {str(b.get('text'))[:80]}")


def expect(name, ok, why):
    print(("通过：" if ok else "不通过：") + name + "；" + why)


want = [("live:u1001", "样本观众甲", "主播晚上好"), ("live:u1002", "样本观众乙", "今天播什么呀？"),
        ("live:u1003", "样本观众丙", "来了来了"), ("live:u1004", "样本观众丁", "(gift: 小花花 x5, 5 yuan)"),
        ("live:owner", "样本主播", "欢迎大家来玩")]
for who, name, words in want:
    hit = [u for u in users if u[2] == who and u[3] == name and u[4] == words]
    expect(f"会话里有 {who} {name}「{words}」", len(hit) == 1, f"找到 {len(hit)} 行")
chats = [u for u in users if u[2] in ("live:u1001", "live:u1002", "live:u1003")]
text_turns = [t for t in turns if set(t[1] or []) & {c[0] for c in chats}]
if text_turns:
    t = text_turns[0]
    print(f"普通弹幕的那一轮：seq {t[0]}，在 miyu live on 以后 {t[4] - on:.1f} 秒开始，离第一条弹幕记进会话 {t[4] - chats[0][1]:.1f} 秒")
expect("普通弹幕开了一轮，当前情况是文字来了的那一句", bool(text_turns) and "Text messages arrived" in str(text_turns[0][3]),
       f"tail={text_turns[0][3] if text_turns else None}")
gift = next((u for u in users if u[4].startswith("(gift:")), None)
if gift:
    started = [t for t in turns if gift[0] in (t[1] or [])]
    expect("礼物那一行开了一轮", bool(started), f"turn.started 带 {gift[0]} 的有 {len(started)} 个；tail={started[0][3] if started else None}；在 on 以后 {started[0][4] - on:.1f} 秒" if started else "没有")
    later = [a for a in answers if a[0] > gift[0]]
    expect("礼物那一轮的回答说到送礼人的名字", any("样本观众丁" in a[1] for a in later[:3]), f"之后的回答：{[a[1] for a in later[:3]]}")
# 施工 LV-80：主播开口的那一轮，画面也记成主人，不算他说的。
voice = [u for u in users if u[2] == "live:owner" and u[4] != "欢迎大家来玩" and not u[4].startswith("(picture of the stream at ")]
expect("主播对着麦克风说的一句记成 live:owner", bool(voice), f"{[(v[0], v[3], v[4]) for v in voice]}")
if voice:
    vt = [t for t in turns if voice[0][0] in (t[1] or [])]
    va = [a for a in answers if a[0] > voice[0][0]]
    expect("主播那一句 AI 回答了", bool(vt) and bool(va), f"turn {vt[0][:4] if vt else None}；回答 {[a[1] for a in va[:1]]}")
after_off = [u for u in users if u[1] > off]
expect("miyu live off 以后没有新的行", not after_off, f"{[u[4] for u in after_off]}")
expect("关掉以后来的弹幕不在会话里", not any(u[4] == "关掉以后来的弹幕" for u in users), "")

changes = [line.rstrip("\n").split("\t", 1) for line in open(d + "/subtitle-ai.tsv", encoding="utf-8")]
changes = [(float(t), json.loads(v)) for t, v in changes]
print("字幕的变化：", [(round(t, 1), v) for t, v in changes])
shown = [i for i, (_, v) in enumerate(changes) if v]
cleared = [(changes[i][0], changes[i + 1][0]) for i in shown if i + 1 < len(changes) and changes[i + 1][1] == ""]
expect("AI 说话时字幕有字、说完以后清空", bool(shown) and bool(cleared), f"有字 {len(shown)} 次，清空 {len(cleared)} 次")

# 施工 LV-28 乙：直播开着时把沙盒关掉、再打开，status 马上跟着变，会话里各记一条 session.policy_changed。
def sandbox_of(name):
    lines = [l for l in open(d + "/" + name, encoding="utf-8").read().splitlines() if l.startswith("沙盒")]
    return lines[0][:8] if lines else "(没有这一行)"


changed = [(e.get("body") or {}) for e in events if e["kind"] == "session.policy_changed" and "sandbox" in (e.get("body") or {})]
expect("开着时关掉沙盒，status 马上说关着", sandbox_of("status-sandbox-off.txt").startswith("沙盒：关着"), sandbox_of("status-sandbox-off.txt"))
expect("再打开，status 马上说开着", sandbox_of("status-sandbox-on.txt").startswith("沙盒：开着"), sandbox_of("status-sandbox-on.txt"))
expect("会话里记了两条沙盒的 session.policy_changed（先关后开）", [c.get("sandbox") for c in changed] == [False, True],
       json.dumps(changed, ensure_ascii=False)[:300])

# 施工 LV-13：沙盒开着（`session.created` 里没有 "sandbox": false）、不自动起标题、`status` 的流量和假直播间对得上。
created = [e for e in events if e["kind"] == "session.created"]
expect("session.created 里没有 \"sandbox\": false", bool(created) and all((c.get("body") or {}).get("sandbox") is not False for c in created),
       json.dumps([c.get("body") for c in created], ensure_ascii=False)[:300])
# 起标题的请求：核心日志里每一次是「<会话> title request」。只看直播的会话；语音助手自己的会话（voice:local）不归这个包管。
title_lines = [l for l in open(home + "/var/log/core.log", encoding="utf-8") if " title request " in l]
live_titles = [l for l in title_lines if live_session in l]
side = sum(1 for l in open(d + "/chat.log", encoding="utf-8") if json.loads(l).get("side"))
expect("直播的会话没有起标题的请求", not live_titles,
       f"核心日志里起标题 {len(title_lines)} 次，直播会话 {len(live_titles)} 次；假模型收到不带工具的请求 {side} 个")
status = open(d + "/status-before-off.txt", encoding="utf-8").read()
print("off 以前的 status：")
print(status)
want_in = "连接交来：弹幕 5、礼物 1、醒目留言 0、上舰 0、进场 0、关注 0、分享 0、别的 3"
lines_out = sum(1 for u in users if u[2] and u[2].startswith("live:u") or (u[2] == "live:owner" and u[4] == "欢迎大家来玩"))
want_out = "给 AI 看的行：付费 1、点名 0、普通 4；摘要：刷屏 0、小礼物 0"
want_drop = "筛子丢掉：禁词 0、表情 0、空的 0、刷屏合并 0、候选池满 0、等太久 0"
expect("status 的流量和假直播间对得上", all(w in status for w in (want_in, want_out, want_drop)),
       f"假直播间到 off 以前：弹幕 5（开播以前 1 条、开播以后 3 位观众、1 条主播）、礼物 1、别的 3（人数一条、连上一条、开播一条）；"
       f"开播以前的那一条不进筛子，给 AI 看的行照旧；会话里直播包记的行 {lines_out}")
sandbox_line = [l for l in status.splitlines() if l.startswith("沙盒：")]
expect("status 写了沙盒开着", bool(sandbox_line) and sandbox_line[0].startswith("沙盒：开着"), str(sandbox_line))

# 施工 LV-15：主播那一轮三句，中间一句带假禁词。合成只收到两句、录音里只有两句（整场录音的句数等于合成的请求数）、
# 字幕里从来没有那一句、`events.jsonl` 里一条 `withheld`、`status` 里「没念的句子 1」。
WORD = "样本禁词"
tts = [json.loads(l) for l in open(d + "/tts.log", encoding="utf-8")]
said = [json.loads(l) for l in open(d + "/measure.json", encoding="utf-8") if '"start"' in l]
print("合成的请求：", [t["body"]["input"] for t in tts])
# 施工 LV-58 庚：并进语音助手的引擎打开「对它说」时放开始对话的提示音。打开的那一刻起 1.5 秒内、短于 300 毫秒的段（最多
# 两段）是提示音，不算句子；别的每一段都要是合成的一句，并且照先后和合成请求的频率对得上（假的合成服务第 n 个请求是
# 400 + 100 × (n mod 5) 赫兹，tts.log 里记着）。
listen_on = float(open(d + "/listen_on_at", encoding="utf-8").read())
tones = [s for s in said if listen_on <= s["start"] <= listen_on + 1.5 and s["ms"] < 300]
spoken = [s for s in said if s not in tones]
print("录音里的句子：", len(said), "；其中提示音", [(round(s["start"] - listen_on, 2), s["ms"], s["hz"]) for s in tones])
expect("合成没有收到带禁词的那一句", not any(WORD in t["body"]["input"] for t in tts), "")
voice_round = [t["body"]["input"] for t in tts if t["body"]["input"] in ("好的，我们开始。", "这一句里有样本禁词。", "大家坐稳了。")]
expect("主播那一轮只念了两句", voice_round == ["好的，我们开始。", "大家坐稳了。"], str(voice_round))
expect("录音里的句数（去掉打开「对它说」的提示音）等于合成的请求数，频率逐句对得上",
       len(tones) <= 2 and len(spoken) == len(tts) and all(abs(s["hz"] - t["freq"]) <= 30 for s, t in zip(spoken, tts)),
       f"录音 {len(spoken)} 句（另有提示音 {len(tones)} 段），合成 {len(tts)} 个请求；录音的频率 {[s['hz'] for s in spoken]}，"
       f"请求的频率 {[t['freq'] for t in tts]}")
expect("subtitle-ai.txt 里从来没有那一句", not any(WORD in (v or "") for _, v in changes), "")
log_path = home + "/var/lib/live/events.jsonl"
withheld = [l for l in open(log_path, encoding="utf-8") if '"kind":"withheld"' in l]
expect("events.jsonl 里有一条 withheld", len(withheld) == 1, withheld[0].strip()[:200] if withheld else "没有")
expect("status 里「没念的句子」是 1", "没念的句子 1" in status, "")

# 施工 LV-16：装好包、还没开播、没有凭据的时候，`miyu live status` 说没有登录。
before_on = open(d + "/status-before-on.txt", encoding="utf-8").read()
print("on 以前的 status：")
print(before_on)
expect("还没开播、没有凭据时 status 说没有登录", "直播：关着" in before_on and "没有登录，看不到观众的名字" in before_on, "")

# 施工 LV-64：连上时假直播间说没在播，miyu live on（不带 --now）的回话说没在播、开播以后自动开始，status 说等开播；开播以前的那一条弹幕不在会话里；10 秒开播以后交了场景（events.jsonl
# 里一条 air，on 是 true、air 是 live）；off 以前的 status 说在播、没在播时没交给 AI 的 1 条。
on_reply = open(d + "/on.txt", encoding="utf-8").read()
expect("没在播时 miyu live on 的回话说没在播、可以用 --now", "直播间现在没在播：只连着，开播以后自动开始。" in on_reply and "--now" in on_reply,
       on_reply.strip()[:300])
waiting = open(d + "/status-waiting.txt", encoding="utf-8").read()
air_line = [l for l in waiting.splitlines() if l.startswith("直播间：")]
expect("连上时没在播，status 说等开播", bool(air_line) and air_line[0].startswith("直播间：没在播，等开播"), str(air_line))
expect("开播以前的弹幕不在会话里", not any(u[4] == "开播以前的弹幕" for u in users), "")
airs = [json.loads(l) for l in open(log_path, encoding="utf-8") if '"kind":"air"' in l]
expect("events.jsonl 里开播交了场景（一条 air，在播）", [(a.get("on"), a.get("air")) for a in airs] == [(True, "live")],
       json.dumps(airs, ensure_ascii=False)[:300])
before_off_air = [l for l in status.splitlines() if l.startswith("直播间：")]
expect("off 以前的 status 说在播、没在播时没交给 AI 的 1 条",
       before_off_air == ["直播间：在播，AI 在直播里说话（没在播时没交给 AI 的弹幕和礼物 1 条）"], str(before_off_air))

# 施工 LV-35 戊：开播以后 `miyu live status` 里有「接弹幕：」那一句，是默认的由模型判断（脚本没有设 live.reply.judge）。
on_status = open(d + "/status-on.txt", encoding="utf-8").read()
reply_line = [l for l in on_status.splitlines() if l.startswith("接弹幕：")]
expect("开播以后 status 里接弹幕是由模型判断", reply_line == ["接弹幕：由模型判断"], str(reply_line))

# 施工 LV-80：每一轮开始以前会话里有一张画面（记成旁听、带图，在这一轮的 triggers 里）；画面没变的那一轮不另放，60 秒以内有上一张
# 就行。观众的弹幕开的轮，画面一定不能记成主人；主播自己开口的那一轮记成主人。假的 OBS 收到了要小图、要大图的请求，它的密码不在
# 直播包的日志、状态里。
pictures = {}
for e in events:
    b = e.get("body") or {}
    if e["kind"] == "message.user" and text(b).startswith("(picture of the stream at "):
        pictures[e["seq"]] = (at(e), (e.get("by") or {}).get("id"), any(x.get("type") == "image" for x in b.get("blocks", [])))
print("画面：", {seq: (round(t - on, 1), who, image) for seq, (t, who, image) in pictures.items()})
expect("画面都带着图", bool(pictures) and all(image for _, _, image in pictures.values()), f"{len(pictures)} 张")
live_turns = [t for t in turns if t[1]]
blind = [t[0] for t in live_turns
         if not set(t[1]) & set(pictures) and not any(0 <= t[4] - seen <= 60 for seen, _, _ in pictures.values())]
expect("每一轮开始以前会话里有画面", bool(live_turns) and not blind, f"{len(live_turns)} 轮，没有画面的 {blind}")
viewers = {u[0] for u in users if u[2] and u[2].startswith("live:u")}
wrong = [t[0] for t in live_turns if set(t[1]) & viewers
         and any(pictures[seq][1] == "live:owner" for seq in set(t[1]) & set(pictures))]
expect("观众的弹幕开的轮，画面没有记成主人", not wrong, str(wrong))
asked = [json.loads(l) for l in open(d + "/obs.log", encoding="utf-8")]
kinds = {(a["type"], a["data"].get("imageFormat"), a["data"].get("imageWidth")) for a in asked}
expect("向假的 OBS 要过小图和 1280 宽的大图", {("GetSourceScreenshot", "png", 64), ("GetSourceScreenshot", "jpg", 1280)} <= kinds, str(sorted(map(str, kinds))))
leaked = [n for n, path in (("events.jsonl", log_path), ("status", d + "/status-before-off.txt")) if "FAKE-OBS-PASSWORD" in open(path, encoding="utf-8").read()]
expect("OBS 的密码不在日志、状态里", not leaked, str(leaked))
expect("off 以前的 status 说 AI 看得到画面", "直播画面：AI 看得到" in status, "")
