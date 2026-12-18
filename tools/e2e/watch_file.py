# 每 0.2 秒读一次一个文本文件，内容变了就记一行「Unix 秒 <TAB> 内容（JSON 字符串）」（施工 LV-10 验收第 2 条：字幕
# 在 AI 说话时有字、说完以后清空）。一直跑到被停掉。
#   python3 -I watch_file.py <文件> <输出.tsv>
import json, sys, time

path, out = sys.argv[1], sys.argv[2]
last = None
with open(out, "a") as log:
    while True:
        try:
            with open(path, encoding="utf-8") as f:
                now = f.read()
        except OSError:
            now = None
        if now != last:
            log.write(f"{time.time():.3f}\t{json.dumps(now, ensure_ascii=False)}\n")
            log.flush()
            last = now
        time.sleep(0.2)
