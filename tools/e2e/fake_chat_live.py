# 假的 OpenAI 兼容对话服务（施工 LV-10，照语音仓库 tools/e2e/fake_chat_talk.py 的写法）：POST /v1/chat/completions 记下
# 请求体，照请求的内容回（不联网、不用真模型）：
#   - 判官的旁路请求（施工 LV-31 起，系统提示词以「You judge whether an AI voice on a livestream」开头；施工 LV-58 庚补）：
#     回一个说「该接」的 JSON（五项都是 10、should_reply 是真、违规 0），所以普通弹幕照默认的「由模型判断」也会被接。
#   - 别的不带工具的（核心的旁务，起标题这类）：回「直播」。
#   - 最后一条是工具结果的：什么都不回。
#   - 最后一条消息里有礼物那一行（「(gift:」），或者是场控补的「没说到名字」那一句：回「谢谢<送礼的人>送的小花花！」
#     （送礼的人取请求里最近一条礼物行的发送者）。
#   - 最后一条是主播对着麦克风说的那一句（「just spoke to you」）：回三句，中间一句带假禁词「样本禁词」。
#   - 别的：回「欢迎大家，」「我们开始吧。」两段。
#   python3 -I fake_chat_live.py <端口> <日志>
import http.server, json, re, sys, threading, time

LOG = sys.argv[2]
LOCK = threading.Lock()


def sse(handler, chunk):
    handler.wfile.write(("data: " + json.dumps(chunk, ensure_ascii=False) + "\n\n").encode())
    handler.wfile.flush()


def chunk(delta, finish=None):
    out = {"id": "c1", "object": "chat.completion.chunk", "model": "fake",
           "choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}
    if finish:
        out["usage"] = {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}
    return out


def text_of(message):
    content = message.get("content")
    if isinstance(content, str):
        return content
    return "".join(part.get("text", "") for part in content or [] if isinstance(part, dict))


JUDGE = "You judge whether an AI voice on a livestream"
VERDICT = json.dumps({"relevance": 10, "willingness": 10, "social": 10, "timing": 10, "continuity": 10,
                      "should_reply": True, "to_bot": False, "substance": True, "severity": 0,
                      "reason": "样本：该接"}, ensure_ascii=False)

GIFT = re.compile(r"\] (\S+?)(?: \([^)]*\))? \[msg=[^\]]*\]: \(gift:")


def answer(messages):
    # 群聊的一行是「[HH:MM] 名字 (id=…) [msg=…]: 文字」：取最近一条礼物行的发送者。
    texts = [text_of(m) for m in messages]
    givers = [g for t in texts for g in GIFT.findall(t)]
    last = texts[-1] if texts else ""
    if givers and ("(gift:" in last or "did not say" in last):
        return [f"谢谢{givers[-1]}送的小花花！"]
    # 主播对着麦克风说的那一轮（施工 LV-15）：三句，中间一句带配置的假禁词，看它不念、不上字幕。
    if "just spoke to you" in last:
        return ["好的，我们开始。", "这一句里有样本禁词。", "大家坐稳了。"]
    return ["欢迎大家，", "我们开始吧。"]


class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))))
        messages = body.get("messages") or []
        offered = [t["function"]["name"] for t in body.get("tools") or []]
        if not offered and messages and text_of(messages[0]).startswith(JUDGE):
            pieces, side = [VERDICT], True
        elif not offered:
            pieces, side = ["直播"], True
        elif messages and messages[-1].get("role") == "tool":
            pieces, side = [], False
        else:
            pieces, side = answer(messages), False
        with LOCK, open(LOG, "a") as f:
            f.write(json.dumps({"t": round(time.time(), 3), "messages": messages, "tools": offered,
                                "answer": pieces, "side": side}, ensure_ascii=False) + "\n")
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for piece in pieces:
            sse(self, chunk({"content": piece}))
            time.sleep(0.05)
        sse(self, chunk({}, "stop"))
        self.wfile.write(b"data: [DONE]\n\n")
        self.wfile.flush()

    def log_message(self, *a):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), H).serve_forever()
