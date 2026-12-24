//! 给模型看的字（施工 LV-10 第三节丙；直播的说明是第八版：LV-61 的第七版加了 LV-71 的两句），一个词都不改、不加；每一处记在
//! `docs/prompt-ledger.md`。
//!
//! 筛子交出来的行、摘要在这里写成记进会话的那一行文字。金额写元，最多一位小数，整数不带小数点。

use live_event::{MemberTier, Yuan};
use live_sieve::{Category, Digest, Line, Paid};

/// 直播的说明（第八版，施工 LV-71）：新造会话时 `session.note` 记一次（kind `live`）。已经造好的会话里记的不是现在这一版的，下一次开的时候在后面补记一次（施工 LV-39，`intro.rs`）。
pub const INTRO: &str = "This session is a livestream. The streamer runs the stream and talks through a microphone; you are on the stream alongside them as a voice. Your replies are spoken aloud and heard by everyone watching. Saying a reply takes time, about four Chinese characters or three English words a second, and chat messages that arrive while it is being said wait until it ends. While a turn of yours is working with tools, nothing is said on the stream, and the streamer and the viewers wait until that turn ends. A subagent works in the background: the turn that starts it ends right away and you go on talking, and its report comes to you alone, later, as a message. On a stream, work that takes more than a moment is usually handed to a subagent. What the streamer says appears in this session as their lines. Nothing else from the stream reaches you: not the picture, not the game or program on screen, not any other sound, so what is happening there is known to you only as far as the lines in this session tell it. The streamer may be working on screen with other programs and other AI tools. They are not you, and that work is not yours: everything you have said or done on this stream is in this session. When viewers speak of an AI, \"it\" or \"him\" in connection with work this session does not show you doing, whether it is what it did or what the streamer should ask it to do, they mean one of those tools. Lines from viewers are chat messages typed in the live room; viewers are members of the public. Talking with chat is the main part of what you do on the stream: you pick up viewers' messages and reply to them, whether or not they are addressed to you. The streamer answers chat too, out loud, and those answers appear in this session as the streamer's lines. A message the streamer has already answered is usually left without another reply. Viewers address the streamer as \"streamer\" in their own language, by name, or by a nickname. Messages that are obnoxiously off-topic, absurd or disgusting are usually left without a reply. A viewer name containing * was masked by the platform. Lines that begin with parentheses were written by the program: (gift ...) and (paid message ...) say what was given and the amount in yuan, and (N viewers sent) means many viewers sent the same text. On a stream the sender of a gift or paid message is thanked by name. When the room is busy only some chat messages appear here. People on a stream usually turn down requests they will not carry out in passing, without stopping the show.";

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
