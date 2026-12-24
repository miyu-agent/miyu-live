# 假的 OBS WebSocket 服务（施工 LV-80），协议 5.x 里直播包用得到的几句：Hello（要密码）、Identify、GetCurrentProgramScene、
# GetSourceScreenshot。只听本机，不依赖别的库。顺带写一份 OBS 样子的配置文件，直播包从里面读端口和密码（都是假的）。
#   python3 -I fake_obs.py <端口> <配置目录> <日志>
# 配置写在 <配置目录>/obs-studio/plugin_config/obs-websocket/config.json：起直播包以前把 XDG_CONFIG_HOME 设成 <配置目录>。
# 画面每 5 秒换一张（三张 16×9 的灰图轮着来），所以隔开的两轮看到的不一样。日志一行一条请求。
import base64, hashlib, json, os, socketserver, struct, sys, time

PORT, CONFIG, LOG = int(sys.argv[1]), sys.argv[2], sys.argv[3]
PASSWORD = "FAKE-OBS-PASSWORD"
SALT, CHALLENGE = "c2FsdA==", "Y2hhbGxlbmdl"
# 三张 16×9 的灰图，深浅不一样。
JPEGS = [
    ("/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAA0JCgsKCA0LCgsODg0PEyAVExISEyccHhcgLikxMC4pLSwzOko+MzZGNywtQFdBRkxOUlNSMj5aYVpQYEpRUk"
     "//wAALCAAJABABAREA/8QAFQABAQAAAAAAAAAAAAAAAAAAAAb/xAAUEAEAAAAAAAAAAAAAAAAAAAAA/9oACAEBAAA/AJUB/9k="),
    ("/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAA0JCgsKCA0LCgsODg0PEyAVExISEyccHhcgLikxMC4pLSwzOko+MzZGNywtQFdBRkxOUlNSMj5aYVpQYEpRUk"
     "//wAALCAAJABABAREA/8QAFQABAQAAAAAAAAAAAAAAAAAAAAP/xAAUEAEAAAAAAAAAAAAAAAAAAAAA/9oACAEBAAA/AJAP/9k="),
    ("/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAA0JCgsKCA0LCgsODg0PEyAVExISEyccHhcgLikxMC4pLSwzOko+MzZGNywtQFdBRkxOUlNSMj5aYVpQYEpRUk"
     "//wAALCAAJABABAREA/8QAFQABAQAAAAAAAAAAAAAAAAAAAAb/xAAUEAEAAAAAAAAAAAAAAAAAAAAA/9oACAEBAAA/AKAB/9k="),
]


def proof(password):
    h = lambda text: base64.b64encode(hashlib.sha256(text.encode()).digest()).decode()
    return h(h(password + SALT) + CHALLENGE)


class Handler(socketserver.StreamRequestHandler):
    def send(self, message, op=1):
        data = message if isinstance(message, bytes) else json.dumps(message, ensure_ascii=False).encode()
        size = len(data)
        head = bytes([0x80 | op]) + (bytes([size]) if size < 126 else b"\x7e" + struct.pack(">H", size) if size < 65536
                                     else b"\x7f" + struct.pack(">Q", size))
        self.wfile.write(head + data)
        self.wfile.flush()

    def recv(self):
        """收一条文字；对方关了是 None。"""
        while True:
            head = self.rfile.read(2)
            if len(head) < 2:
                return None
            size = head[1] & 0x7F
            if size == 126:
                size = struct.unpack(">H", self.rfile.read(2))[0]
            elif size == 127:
                size = struct.unpack(">Q", self.rfile.read(8))[0]
            mask = self.rfile.read(4) if head[1] & 0x80 else b"\0" * 4
            data = bytes(byte ^ mask[i % 4] for i, byte in enumerate(self.rfile.read(size)))
            op = head[0] & 0x0F
            if op == 8:
                return None
            if op == 1:
                return json.loads(data)

    def handle(self):
        key = ""
        while (line := self.rfile.readline().strip()):
            name, _, value = line.decode().partition(":")
            if name.lower() == "sec-websocket-key":
                key = value.strip()
        accept = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
        self.wfile.write(("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                          f"Sec-WebSocket-Accept: {accept}\r\n\r\n").encode())
        self.send({"op": 0, "d": {"obsWebSocketVersion": "5.6.3", "rpcVersion": 1,
                                  "authentication": {"challenge": CHALLENGE, "salt": SALT}}})
        hello = self.recv()
        if not hello or hello["d"].get("authentication") != proof(PASSWORD):
            self.send(struct.pack(">H", 4009) + b"Authentication failed.", op=8)
            return
        self.send({"op": 2, "d": {"negotiatedRpcVersion": 1}})
        while (message := self.recv()):
            asked = message["d"]
            data = asked.get("requestData") or {}
            with open(LOG, "a", encoding="utf-8") as log:
                log.write(json.dumps({"at": time.time(), "type": asked["requestType"], "data": data}, ensure_ascii=False) + "\n")
            if asked["requestType"] == "GetCurrentProgramScene":
                answer = {"sceneName": "样本场景", "currentProgramSceneName": "样本场景"}
            else:
                answer = {"imageData": "data:image/jpg;base64," + JPEGS[int(time.time() / 5) % len(JPEGS)]}
            self.send({"op": 7, "d": {"requestType": asked["requestType"], "requestId": asked["requestId"],
                                      "requestStatus": {"result": True, "code": 100}, "responseData": answer}})


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True


folder = os.path.join(CONFIG, "obs-studio", "plugin_config", "obs-websocket")
os.makedirs(folder, exist_ok=True)
with open(os.path.join(folder, "config.json"), "w", encoding="utf-8") as config:
    json.dump({"alerts_enabled": False, "auth_required": True, "first_load": False, "server_enabled": True,
               "server_password": PASSWORD, "server_port": PORT}, config)
Server(("127.0.0.1", PORT), Handler).serve_forever()
