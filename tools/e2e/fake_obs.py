# 假的 OBS WebSocket 服务（施工 LV-80），协议 5.x 里直播包用得到的几句：Hello（要密码）、Identify、GetCurrentProgramScene、
# GetSourceScreenshot。只听本机，不依赖别的库。顺带写一份 OBS 样子的配置文件，直播包从里面读端口和密码（都是假的）。
#   python3 -I fake_obs.py <端口> <配置目录> <日志>
# 配置写在 <配置目录>/obs-studio/plugin_config/obs-websocket/config.json：起直播包以前把 XDG_CONFIG_HOME 设成 <配置目录>。
# 小图（png）每 5 秒换一个灰度，所以隔开的两轮看到的画面不一样；大图（jpg）总是同一张 16×9 的。日志一行一条请求。
import base64, hashlib, json, os, socketserver, struct, sys, time, zlib

PORT, CONFIG, LOG = int(sys.argv[1]), sys.argv[2], sys.argv[3]
PASSWORD = "FAKE-OBS-PASSWORD"
SALT, CHALLENGE = "c2FsdA==", "Y2hhbGxlbmdl"
JPEG = ("/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDABALDA4MChAODQ4SERATGCgaGBYWGDEjJR0oOjM9PDkzODdASFxOQERXRTc4UG1RV19iZ2hnPk1xeXBkeFxlZ2P/"
        "2wBDARESEhgVGC8aGi9jQjhCY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2NjY2P/wAARCAAJABADASIAAhEBAxEB"
        "/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2Jy"
        "ggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLD"
        "xMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3"
        "AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRomJygpKjU2Nzg5OkNERUZHSElKU1RVVldYWVpjZGVmZ2hpanN0dXZ3eHl6"
        "goOEhYaHiImKkpOUlZaXmJmaoqOkpaanqKmqsrO0tba3uLm6wsPExcbHyMnK0tPU1dbX2Nna4uPk5ebn6Onq8vP09fb3+Pn6/9oADAMBAAIRAxEAPwCGiiiu"
        "w5z/2Q==")


def proof(password):
    h = lambda text: base64.b64encode(hashlib.sha256(text.encode()).digest()).decode()
    return h(h(password + SALT) + CHALLENGE)


def png(width, height, gray):
    part = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = (b"\0" + bytes([gray]) * width) * height
    return (b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 0, 0, 0, 0))
            + part(b"IDAT", zlib.compress(rows)) + part(b"IEND", b""))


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
            elif data.get("imageFormat") == "png":
                width = data["imageWidth"]
                image = png(width, width * 9 // 16, 40 + int(time.time() / 5) % 5 * 40)
                answer = {"imageData": "data:image/png;base64," + base64.b64encode(image).decode()}
            else:
                answer = {"imageData": "data:image/jpg;base64," + JPEG}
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
