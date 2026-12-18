//! AI 最近说了的几轮（施工 LV-35 丁的最后一条，LV-41 戊）：判官的「续聊」「刚说过话」两个条件要知道 AI 上一轮回的是谁、
//! 什么时候说完的（[`crate::judge::Turn`]）。这里照引擎推来的事件（语音仓库 LV-9 第二节的 `stage.event`）能填多少填多少，
//! 不碰钟、网络、磁盘。
//!
//! - 一轮从这一轮第一句 `saying` 的时刻开始，到最后一句 `said` 的时刻说完；还没说完的，说完的时刻写开始的时刻。时刻取
//!   事件的 `at`（Unix 毫秒，和直播包的钟是同一种），没有的用收到时的时刻。
//! - 一句都没说的轮（`round` 只有开始、结束、`silent`）不算说了话，不记。
//! - 回的是谁：引擎的 `round` 事件带了 `seqs`（这一轮回的是哪几条，`conversation.write` 的 `seq`，语音仓库 LV-34 附一
//!   5.1）的，照直播包自己记着的序号到人的对照（[`Senders`]）换成发的人，同一个人只记一次；没带的（旧的引擎）、对照里
//!   找不到的不猜，是空的。
//! - `dropped`（引擎没回就丢掉的一条，`seq`、`why`）认得，这里什么都不做。
//! - 只留最近 [`TURNS_MAX`] 轮：判官的几个条件只看几十秒以内的。

use std::collections::VecDeque;

use serde_json::Value;

use crate::judge::Turn;

/// 最多留几轮。
pub const TURNS_MAX: usize = 16;
/// 序号到人的对照最多记几条。
pub const SENDERS_MAX: usize = 256;

/// 最近记进会话的几条：序号和发的人（`as.external`），照先后，最多 [`SENDERS_MAX`] 条。
#[derive(Debug, Default)]
pub struct Senders {
    recent: VecDeque<(u64, String)>,
}

impl Senders {
    /// 记下：序号 `seq` 是 `external` 发的。
    pub fn remember(&mut self, seq: u64, external: &str) {
        if self.recent.len() >= SENDERS_MAX {
            self.recent.pop_front();
        }
        self.recent.push_back((seq, external.to_string()));
    }

    /// 序号 `seq` 是谁发的；早就忘了的、没记过的是 `None`。
    #[must_use]
    pub fn get(&self, seq: u64) -> Option<&str> {
        self.recent
            .iter()
            .rev()
            .find(|(known, _)| *known == seq)
            .map(|(_, who)| who.as_str())
    }
}

/// 最近说了的几轮：轮号和那一轮的样子，照先后；另记着引擎说过的每一轮回的是谁。
#[derive(Debug, Default)]
pub struct Turns {
    rounds: VecDeque<(u64, Turn)>,
    /// 轮号和这一轮回的人（`round` 事件的 `seqs` 换来的），最多 [`TURNS_MAX`] 轮；轮开始说以前来的也先记着。
    answered: VecDeque<(u64, Vec<String>)>,
}

impl Turns {
    /// 在 `now`（Unix 毫秒）收到引擎推来的一条事件：`saying` 开始或者接着一轮，`said` 记下说完的时刻，`round` 带了
    /// `seqs` 的照 `senders` 记下回的是谁，`dropped` 认得、不做什么；别的不看。
    pub fn note(&mut self, event: &Value, now: u64, senders: &Senders) {
        let Some(kind) = event["kind"].as_str() else {
            return;
        };
        if kind == "dropped" {
            return;
        }
        let Some(round) = event["round"].as_u64() else {
            return;
        };
        let at = event["at"].as_u64().unwrap_or(now);
        match kind {
            "saying" => {
                if self.find(round).is_none() {
                    self.push(round, at);
                }
            }
            "said" => match self.find(round) {
                Some(turn) => turn.ended = turn.ended.max(at),
                None => self.push(round, at),
            },
            "round" => {
                if let Some(seqs) = event["seqs"].as_array() {
                    let mut to: Vec<String> = Vec::new();
                    for who in seqs
                        .iter()
                        .filter_map(Value::as_u64)
                        .filter_map(|seq| senders.get(seq))
                    {
                        if !to.iter().any(|known| known == who) {
                            to.push(who.to_string());
                        }
                    }
                    self.answered.retain(|(known, _)| *known != round);
                    if self.answered.len() >= TURNS_MAX {
                        self.answered.pop_front();
                    }
                    self.answered.push_back((round, to));
                }
            }
            _ => {}
        }
    }

    /// 最近的几轮，照先后；引擎说过回的是谁的那几轮带上 `to`。
    #[must_use]
    pub fn list(&self) -> Vec<Turn> {
        self.rounds
            .iter()
            .map(|(round, turn)| {
                let mut turn = turn.clone();
                if let Some((_, to)) = self.answered.iter().find(|(known, _)| known == round) {
                    turn.to.clone_from(to);
                }
                turn
            })
            .collect()
    }

    fn find(&mut self, round: u64) -> Option<&mut Turn> {
        self.rounds
            .iter_mut()
            .find(|(number, _)| *number == round)
            .map(|(_, turn)| turn)
    }

    fn push(&mut self, round: u64, at: u64) {
        if self.rounds.len() >= TURNS_MAX {
            self.rounds.pop_front();
        }
        self.rounds.push_back((
            round,
            Turn {
                began: at,
                ended: at,
                to: Vec::new(),
            },
        ));
    }
}

#[cfg(test)]
mod tests;
