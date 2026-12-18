//! State machine notifikasi `NeedsApproval` dan `Replied` per akun agent.
//! Diadaptasi dari `muse-workspace/core/src/alert.rs`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub id: String,
    pub mine: bool,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Alert {
    Replied(String),
    NeedsApproval,
}

#[derive(Debug, Default)]
pub struct Watch {
    started: bool,
    approval: bool,
    last: Option<String>,
    candidate: Option<String>,
}

impl Watch {
    pub fn step(&mut self, working: bool, approval: bool, lines: &[Line]) -> Option<Alert> {
        let reply = lines.iter().rev().find(|l| !l.mine);
        let asked = !std::mem::replace(&mut self.approval, approval) && approval;
        let same_chat = match &self.last {
            Some(id) => lines.iter().any(|l| l.id == *id),
            None => lines.len() <= 3,
        };
        if !std::mem::replace(&mut self.started, true) || !same_chat {
            self.last = reply.map(|l| l.id.clone());
            self.candidate = None;
            return None;
        }
        if asked {
            return Some(Alert::NeedsApproval);
        }
        let reply = reply.filter(|l| !working && self.last.as_ref() != Some(&l.id));
        let Some(reply) = reply else {
            self.candidate = None;
            return None;
        };
        // Debounce satu siklus polling agar balasan streaming tidak dikirim prematur.
        if self.candidate.as_ref() != Some(&reply.id) {
            self.candidate = Some(reply.id.clone());
            return None;
        }
        self.last = self.candidate.take();
        Some(Alert::Replied(reply.text.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat(ids: &[&str]) -> Vec<Line> {
        ids.iter()
            .map(|id| Line {
                id: (*id).into(),
                mine: id.starts_with('u'),
                text: format!("isi {id}"),
            })
            .collect()
    }

    #[test]
    fn emits_needs_approval_only_on_rising_edge() {
        let mut w = Watch::default();
        assert_eq!(w.step(false, false, &chat(&["u1", "m1"])), None);
        assert_eq!(
            w.step(false, true, &chat(&["u1", "m1"])),
            Some(Alert::NeedsApproval)
        );
        assert_eq!(w.step(false, true, &chat(&["u1", "m1"])), None);
    }

    #[test]
    fn debounces_replied_until_stable() {
        let mut w = Watch::default();
        assert_eq!(w.step(false, false, &chat(&["u1", "m1"])), None);
        assert_eq!(w.step(false, false, &chat(&["u1", "m1", "m2"])), None);
        assert_eq!(
            w.step(false, false, &chat(&["u1", "m1", "m2"])),
            Some(Alert::Replied("isi m2".into()))
        );
        assert_eq!(w.step(false, false, &chat(&["u1", "m1", "m2"])), None);
    }
}
