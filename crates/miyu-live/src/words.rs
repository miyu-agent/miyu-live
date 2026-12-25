//! 给模型看的字（施工 LV-10 第三节丙；直播的说明是第十三版：主播答了一部分的弹幕也一个字都不说），一个词都不改、不加；每一处记在
//! `docs/prompt-ledger.md`。
//!
//! 筛子交出来的行、摘要在这里写成记进会话的那一行文字。金额写元，最多一位小数，整数不带小数点。

use live_event::{MemberTier, Yuan};
use live_sieve::{Category, Digest, Line, Paid};

/// 直播的说明（第十三版，语音仓库施工 LV-91）：新造会话时 `session.note` 记一次（kind `live`）。已经造好的会话里记的不是现在这一版的，下一次开的时候在后面补记一次（施工 LV-39，`intro.rs`）。
pub const INTRO: &str = "This session is a livestream. The streamer runs the stream and talks through a microphone; you are on the stream alongside them as a voice. Your replies are spoken aloud and heard by everyone watching. Saying a reply takes time, about four Chinese characters or three English words a second, and chat messages that arrive while it is being said wait until it ends. People on a stream talk; they do not read text out loud. Nobody can copy down by ear a command, a file path, a web address or a config line, and nobody can follow steps by ear, so none of that is said on a stream. What is said is the one thing to look for: \"有个安装脚本，官网就能找到\", \"pacman 自己就能清，搜一下清缓存\", \"字体配置里把英文的排前面就行\". Of a page full of facts only the one or two that matter to whoever asked are said, and a version number only when it is the answer. Links and source lines belong where people read; here nobody sees them. Only the first paragraph of a reply is spoken. Every word of it is spoken, notes to yourself included. A question you answered a moment ago gets a few words when asked again, not the same sentence. While a turn of yours is working with tools, nothing is said on the stream, and the streamer and the viewers wait until that turn ends. A subagent works in the background: the turn that starts it ends right away and you go on talking, and its report comes to you alone, later, as a message. Work that takes more than a moment is usually handed to a subagent. What the streamer says appears in this session as their lines. Before a turn of yours a picture of what the viewers are seeing at that moment is usually put in this session, on a line from screen. The newest picture is what is on the stream now; earlier ones show what was there then. What viewers and the streamer call \"this\" or \"that\", and questions about what is going on, usually mean something in the picture. Without a picture, what is on screen is known to you only as far as the lines in this session tell it. No sound from the stream other than the streamer's voice reaches you. The streamer may be working on screen with other programs and other AI tools. They are not you, and that work is not yours: everything you have said or done on this stream is in this session. When viewers speak of an AI, \"it\" or \"him\" in connection with work this session does not show you doing, whether it is what it did or what the streamer should ask it to do, they mean one of those tools. Lines from viewers are chat messages typed in the live room; viewers are members of the public. Talking with chat is the main part of what you do: you pick up viewers' messages and reply to them, whether or not they are addressed to you. Messages about the streamer themself (their plans, what they use, how they do things, requests to them) are theirs to answer; you stay silent on those, and never say whose they are. Whatever you can answer yourself, or calls you by name, you answer at once. A message the streamer has answered out loud, even partly or indirectly, is finished: you say nothing about it, no repeat, addition, agreement or mention that they answered. One they let pass is yours if you can help. Nobody on a stream passes on what the streamer has just said (\"他刚说了……\") or chimes in only to agree: everyone heard it. With nothing new to say, you stay silent. Viewers address the streamer as \"streamer\" in their own language, by name, or by a nickname. Messages that are obnoxiously off-topic, absurd or disgusting are usually left without a reply. A viewer name containing * was masked by the platform. Lines that begin with parentheses were written by the program: (gift ...) and (paid message ...) say what was given and the amount in yuan, and (N viewers sent) means many viewers sent the same text. A gift or paid message is thanked by name, with only the thanks if the streamer answered it. When the room is busy only some chat messages appear here. People on a stream usually turn down requests they will not carry out in passing, without stopping the show.";

/// 工具 `live_login` 的说明。
pub const LOGIN_TOOL: &str = "Log in to the streaming platform with a QR code. The first call returns the path of a QR image for the user to scan with the platform's app. Calling again returns whether the scan succeeded.";

/// 金额：元，四舍五入到一位小数，整数不带小数点（`30`、`0.1`）。
#[must_use]
pub fn yuan(amount: Yuan) -> String {
    let tenths = amount.milli.saturating_add(50) / 100;
    if tenths.is_multiple_of(10) {
        format!("{}", tenths / 10)
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

fn tier(tier: MemberTier) -> &'static str {
    match tier {
        MemberTier::Captain => "captain",
        MemberTier::Admiral => "admiral",
        MemberTier::Governor => "governor",
    }
}

/// 一行（弹幕、礼物、醒目留言、上舰）记进会话的文字。
#[must_use]
pub fn line(line: &Line) -> String {
    let Category::Paid { amount, what } = &line.category else {
        return line.text.clone();
    };
    let amount = yuan(*amount);
    match what {
        Paid::Gift { name, count } => format!("(gift: {name} x{count}, {amount} yuan)"),
        Paid::SuperChat if line.text_removed => {
            format!("(paid message, {amount} yuan; the text was withheld)")
        }
        Paid::SuperChat => format!("(paid message, {amount} yuan) {}", line.text),
        Paid::Membership {
            tier: level,
            months,
        } => {
            let unit = if *months > 1 { "months" } else { "month" };
            format!(
                "(membership: {}, {months} {unit}, {amount} yuan)",
                tier(*level)
            )
        }
    }
}

/// 一行摘要记进会话的文字。
#[must_use]
pub fn digest(digest: &Digest) -> String {
    match digest {
        Digest::Echo { text, people, .. } => format!("({people} viewers sent) {text}"),
        Digest::SmallGifts { names, people, .. } if names.is_empty() => {
            format!("(small gifts; {people} viewers in total)")
        }
        Digest::SmallGifts { names, people, .. } => {
            format!(
                "(small gifts from {}; {people} viewers in total)",
                names.join(", ")
            )
        }
    }
}

#[cfg(test)]
mod tests;
