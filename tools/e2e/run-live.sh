#!/usr/bin/env bash
# 直播包对真核心的端到端（施工 LV-10 第三节庚、验收第 2 条），照语音仓库 tools/e2e/run-talk.sh 搭：独立的数据根（调用的
# 一方设好 MIYU_HOME，并且是空的）、假的对话服务（fake_chat_live.py，照请求的内容回）、假的合成服务（语音仓库的
# fake_tts_sine.py）。装四个包：voice-input、say、voice-assistant（清单、编好的程序、page/ 都从语音仓库的工作树拿；施工
# LV-56：对话引擎并进了语音助手，试用包 voice-trial 删了）、live（这个仓库）。直播间是手写的假数据（feed/basic.jsonl，
# MIYU_LIVE_TEST_FEED，不发任何网络请求）；语音助手的麦克风是拼好的 wav
# （MIYU_TALK_TEST_MIC），放出来的声音经 ALSA 的 file 插件写进管道、照实时的速度读掉（null 设备，不出声）。
#   run-live.sh
# 要的环境变量：MIYU_LIVE_E2E（暂存目录，绝对路径）、MIYU_HOME（空的数据根）、VOICE_WT（语音仓库的工作树，要有 LV-55 的
# 提交和编好的程序）、TALK_AUDIO（LV-1 的 16 kHz 单声道录音，男的是主播）、TALK_ASR（SenseVoice 模型目录）、
# TALK_VAD（silero_vad.onnx）、TALK_SPK（wespeaker_zh_cnceleb_resnet34.onnx）、TALK_KWS（解开的
# sherpa-onnx-kws-zipformer-wenetspeech-3.3M-2024-01-01 目录：唤醒词的模型，语音助手起来要它）。可选：MIYU_BIN（默认 PATH 里的 miyu）、
# PROFILE（debug）、VOICE_BIN（语音那三个程序在哪个目录，默认 $VOICE_WT/target/$PROFILE）、CHAT_PORT、TTS_PORT、OBS_PORT。
# 直播画面（施工 LV-80）：假的 OBS（fake_obs.py）写一份假的配置，直播包照 XDG_CONFIG_HOME 找到它；不碰这台机器上真的 OBS。
# 时间线（直播间的事件从包连上直播间起算：填上直播间号的那一下包就自己连，施工 LV-40）：连上时房间信息说没在播（施工
# LV-64：只连着，不交场景；紧接着的 miyu live on 碰到已经开着的同一个直播间不重连，回话里说现在没在播），5 秒一条开播以前
# 的弹幕（不该进会话），10 秒开播（这时才交场景；不用 miyu live on --now，那是人手动开、不看在不在播）；20、22、24 秒三条弹幕，30 秒 5 元的礼物（合并窗口 5 秒，35 秒出），40 秒主播
# 自己的弹幕；麦克风在语音助手起来以后 75 秒是主播的一句话（65 秒打开「对它说」）；110 秒 miyu live off；150 秒再来一条弹幕
# （不该进会话）；165 秒收尾。切场景时引擎用的是「让它停」，之后 30 秒不因为普通弹幕开始一轮（LV-9 第六节），所以普通弹幕
# 那一轮最早在开播（连上以后 10 秒）以后 30 秒。
set -u
S=${MIYU_LIVE_E2E:?set MIYU_LIVE_E2E to an absolute scratch folder}
: "${MIYU_HOME:?set MIYU_HOME to an empty data root}"
W=${VOICE_WT:?set VOICE_WT to the voice worktree}
M=${MIYU_BIN:-miyu}
L=$(cd "$(dirname "$0")/../.." && pwd)
P=${PROFILE:-debug}
VB=${VOICE_BIN:-$W/target/$P}
case "$S" in /*) ;; *) echo "MIYU_LIVE_E2E must be absolute" >&2; exit 2;; esac
[ -z "$(ls -A "$MIYU_HOME" 2>/dev/null)" ] || { echo "MIYU_HOME is not empty: $MIYU_HOME" >&2; exit 2; }
SRC=${TALK_AUDIO:?}; ASR=${TALK_ASR:?}; VAD=${TALK_VAD:?}; SPK=${TALK_SPK:?}; KWS=${TALK_KWS:?}
CHAT=${CHAT_PORT:-18981}; TTS=${TTS_PORT:-18982}; OBS=${OBS_PORT:-18983}
D=$S/basic
rm -rf -- "$D"; mkdir -p "$D/pkg"
PIDS=()
say() { echo "[$(date +%H:%M:%S.%3N)] $*"; }
stop_all() {
  $M core stop >/dev/null 2>&1
  for pid in "${PIDS[@]}"; do kill "$pid" 2>/dev/null; done
  wait 2>/dev/null
}
trap stop_all EXIT
for port in $CHAT $TTS $OBS; do
  python3 -I -c "import socket,sys; s=socket.socket(); s.bind(('127.0.0.1', int(sys.argv[1])))" $port || { say "port $port is taken"; exit 1; }
done

# 麦克风：前面 75 秒安静（装包、登记、直播间的弹幕和礼物那几轮），再是主播的一句，后面安静。
python3 -I $W/tools/e2e/talk_mic.py $D/mic.wav silence:75 "$SRC@99.11-102.26" silence:120 > $D/mic.json || exit 1
python3 -I $W/tools/e2e/talk_mic.py $D/enroll.wav "$SRC@21.798-24.98" "$SRC@25.67-29.428" "$SRC@38.118-40.66" > /dev/null || exit 1

# 放出来的声音照语音仓库 run-talk.sh 的办法：经 plug 转成 16 位整数，ALSA 的 file 插件写进管道（null 设备，不出声），
# record_paced.py 照实时的速度读（这样播一句要真的花那么久，「说完」的时刻才对）。
mkfifo $D/out.fifo
printf 'pcm.!default {\n    type plug\n    slave { pcm "rec"; format S16_LE }\n}\npcm.rec {\n    type file\n    slave.pcm { type null }\n    file "%s"\n    format wav\n}\n' $D/out.fifo > $D/alsa.conf
export ALSA_CONFIG_PATH=$D/alsa.conf MIYU_TALK_TEST_MIC=$D/mic.wav
export MIYU_LIVE_TEST_FEED=$L/tools/e2e/feed/basic.jsonl MIYU_LIVE_TEST_SPEED=1 LANG=zh_CN.UTF-8
python3 -I $W/tools/e2e/record_paced.py $D/out.fifo $D > $D/record.log 2>&1 & PIDS+=($!)
python3 -I $L/tools/e2e/fake_chat_live.py $CHAT $D/chat.log & PIDS+=($!)
python3 -I $W/tools/e2e/fake_tts_sine.py $TTS $D/tts.log & PIDS+=($!)
# 家目录也换掉：直播包另外会看家目录下面 Flatpak 那一份 OBS 的配置。
export XDG_CONFIG_HOME=$D/config HOME=$D/home
mkdir -p "$HOME"
python3 -I $L/tools/e2e/fake_obs.py $OBS $D/config $D/obs.log > $D/obs.err 2>&1 & PIDS+=($!)
for _ in $(seq 50); do [ -s $D/config/obs-studio/plugin_config/obs-websocket/config.json ] && break; sleep 0.1; done
$M core > $D/core.log 2>&1 & PIDS+=($!)
for _ in $(seq 100); do $M core status >/dev/null 2>&1 && break; sleep 0.2; done
say "core: $($M core status --format json)"
c() { $M config set "$@" >/dev/null 2>>$D/config.err || say "config set $1 failed"; }
c providers.fake.base_url http://127.0.0.1:$CHAT/v1; c providers.fake.driver openai-chat; c models.chat fake/fake-model

place() { mkdir -p "$1"; cp --reflink=auto "${@:2}" "$1/"; touch "$1/.done"; }
place $MIYU_HOME/var/cache/voice-input/sense-voice-int8-2024-07-17 $ASR/model.int8.onnx $ASR/tokens.txt
place $MIYU_HOME/var/cache/voice-assistant/silero-vad "$VAD"
place $MIYU_HOME/var/cache/voice-assistant/wespeaker-zh-cnceleb-resnet34 "$SPK"
# 唤醒词的模型（语音仓库 LV-55：语音助手起来要它）。
place $MIYU_HOME/var/cache/voice-assistant/kws-zipformer-wenetspeech-3.3M-2024-01-01 $KWS/encoder-epoch-12-avg-2-chunk-16-left-64.int8.onnx $KWS/decoder-epoch-12-avg-2-chunk-16-left-64.int8.onnx $KWS/joiner-epoch-12-avg-2-chunk-16-left-64.int8.onnx $KWS/tokens.txt
for id in voice-input say voice-assistant; do
  mkdir -p $D/pkg/$id/bin; cp $W/package/$id/package.toml $D/pkg/$id/; cp $VB/miyu-$id $D/pkg/$id/bin/
  # 包自带的页面（语音助手的「认识的人」）。
  [ -d $W/package/$id/page ] && cp -r $W/package/$id/page $D/pkg/$id/
done
mkdir -p $D/pkg/live/bin; cp $L/package/live/package.toml $D/pkg/live/; cp $L/target/$P/miyu-live $D/pkg/live/bin/
for id in voice-input say; do $M pkg install --yes $D/pkg/$id 2>&1 | tail -1; done
c say.engine openai; c say.openai.base_url http://127.0.0.1:$TTS/v1; c say.openai.model fake-tts
$M pkg install --yes $D/pkg/voice-assistant 2>&1 | tail -1
# 场景开着时语音助手本来就一直在听；照语音仓库 run-talk.sh 设成「一直在听」。
c voice-assistant.listening always
$M pkg install --yes $D/pkg/live 2>&1 | tail -1
# 假的禁词（施工 LV-15）：假模型回主播那一轮的三句里，中间一句带它。施工 LV-40 以后包开着、填了直播间号就自己连，开的
# 那一刻读配置，所以禁词先设；直播间号挪到下面记下 ON 的那一刻再填。
c live.chat.banned '["样本禁词"]'
# 施工 LV-48 戊：沙盒默认关了（LV-41 己），字幕默认照宽度断行（LV-44 戊）；这一份判定照的是沙盒开着开播、字幕一句一行，
# 所以填房间号以前把沙盒设成开、字幕的宽度设成 0（不断行），判定不动。
c live.session.sandbox true
c live.subtitle.width 0
for _ in $(seq 100); do $M listen status 2>/dev/null | grep -q "running: true" && break; sleep 0.2; done
# 施工 LV-16：装好包、还没开播、没有凭据的时候，status 也说登录了没有。
$M live status > $D/status-before-on.txt 2>&1
T0=$(date +%s.%N)
# 施工 LV-58 庚：并进语音助手的引擎（语音仓库 LV-55）只把标了主人的人认成主人（live:owner），登记时写 --owner。
say "enroll: $($M listen enroll 样本主播 --owner --wav $D/enroll.wav 2>&1)"
ON=$(date +%s.%N)
# 施工 LV-40：填上直播间号，包自己连上。施工 LV-64：连上时没在播，status 说等开播；之后的 miyu live on 等它连完、读到
# 在不在播，交回同一个直播间和会话，回话里说没在播（存成 on.txt）；10 秒开播以后 status 说在播。
c live.room 90001
$M live on > $D/on.txt 2>&1; say "live on: $(cat $D/on.txt)"
waitfor() { for _ in $(seq 150); do $M live status 2>/dev/null | grep -q "^$1" && return 0; sleep 0.2; done; say "no \"$1\" in live status"; }
waitfor "直播间：没在播"
$M live status > $D/status-waiting.txt 2>&1
waitfor "直播间：在播"
say "live: $(grep '^直播间：' $D/status-waiting.txt) -> on air"
echo "$ON" > $D/on_at
# 施工 LV-35：live.reply.judge 不设，check_live.py 核对这一份里「接弹幕：」是默认的由模型判断。
$M live status > $D/status-on.txt 2>&1; cat $D/status-on.txt
AI=$(grep -o '/[^ ]*subtitle-ai.txt' $D/status-on.txt | head -1)
python3 -I $L/tools/e2e/watch_file.py "$AI" $D/subtitle-ai.tsv & PIDS+=($!)
# 切场景时「对它说」被关掉；它开着 15 秒没人说话又会自己关（LV-9 的坑），主播在麦克风 75 秒处开口，所以 T0 加 65 秒再开。
# 施工 LV-58 庚：并进语音助手的引擎打开「对它说」时放开始对话的提示音（两段短音），录下来的声音里有它；记下打开的时刻，
# check_live.py 照它认出这两段。
at() { sleep "$(python3 -I -c "import sys, time; print(max(0.0, float(sys.argv[1]) + float(sys.argv[2]) - time.time()))" "$1" "$2")"; }
at $T0 65
date +%s.%N > $D/listen_on_at
say "listen on: $($M listen on 2>&1)"
# 施工 LV-28 乙：直播开着时改沙盒的开关，马上生效（核心的 session.configure），再改回来。
at $ON 104
say "sandbox off: $($M config set live.session.sandbox false 2>&1 | tail -1)"
at $ON 105.5
$M live status > $D/status-sandbox-off.txt 2>&1
say "sandbox on: $($M config set live.session.sandbox true 2>&1 | tail -1)"
at $ON 107
$M live status > $D/status-sandbox-on.txt 2>&1
at $ON 109
$M live status > $D/status-before-off.txt 2>&1
at $ON 110
OFF=$(date +%s.%N)
say "live off: $($M live off 2>&1)"
echo "$OFF" > $D/off_at
at $ON 165
$M live status > $D/status-end.txt 2>&1
say "the mic was fed from no later than $T0; live on at $ON; live off at $OFF"
python3 -I $W/tools/e2e/talk_measure.py $D/frames.tsv > $D/measure.json 2>&1
echo "--- check"
python3 -I $L/tools/e2e/check_live.py $MIYU_HOME $D $ON $OFF
echo "--- live stderr"; tail -5 $MIYU_HOME/var/log/live/stderr 2>/dev/null
echo "--- voice assistant journal: scene and judged lines"; grep -a -E '"kind":"(scene|write|start)"|Judged|Banned|Withheld' $MIYU_HOME/var/lib/voice-assistant/talk.log 2>/dev/null | cut -c1-300 | tail -30
echo "--- notifications in the core logs: $(cat $D/core.log $MIYU_HOME/var/log/core.log 2>/dev/null | grep -c -i -E 'notice\.post|notify')"
