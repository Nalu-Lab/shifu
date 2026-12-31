//! A question an agent ended its reply with stays on its conversation's row after a later turn covered it.
//!
//! The rule: when a turn of a conversation ended on a question to the person and something other than the person began the
//! next turn, the row says that question, marked as asked earlier, whenever the conversation waits on no approval, no menu
//! of its own and no open `shifu ask --you` question, until the person writes in that conversation, dismisses it, or a newer
//! closing question to them takes its place. What waits now is the page's to tell (sidebar.ts); all the rest is here.
//!
//! A closing question is to the person, but for two kinds of turn. One that another conversation's `shifu ask` began: that
//! conversation gets the reply. And one that any other message they did not write began, where they have never written
//! (`WaitRecord::person`): a helper that only other conversations talk to has nobody to ask. Such a message, a report or
//! work handed over, only tells something, and nobody gets the reply: a lead that asks after it asks the person.
//!
//! The record keeps it in a field of its own (`Agent::earlier`), beside the waits and never one of them: nothing that
//! waits, counts, notifies, sleeps, ends or goes to Past Tasks reads it. The hooks alone set it (`after`), so a sleep, a
//! wake, an end or a lost pane, which begin no turn, leave it.
//!
//! It is kept only where Shifu knows what happened. A turn that nothing says who began counts as the person's, and the
//! question goes, as every covered question did before. So does one that they began by answering a `shifu ask --you`
//! question. And beside an open `shifu ask --you` question a closing line is taken for the same question, which has a life
//! of its own (`ask_you`).

use crate::agent::{self, Agent, Res};
use crate::hook::{By, HookInput, is_turn, new_session};
use crate::status::{Status, WaitKind};
use serde::{Deserialize, Serialize};

/// What a conversation's last turns left behind (`Agent::earlier`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Earlier {
    /// What the turn it is in, or was in last, ends on is not asked of the person, by what began that turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    for_other: bool,
    /// The last question a turn ended on that was the person's to answer, while nothing has settled it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    question: Option<Question>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// The wait it was (`agent::Wait::id`), which no other question has.
    pub id: String,
    /// The line its turn ended on, as `Agent::waiting_for` had it.
    pub text: String,
    /// When that turn ended (Unix seconds).
    pub at: u64,
    /// Another turn has begun since. Until then the conversation waits on it, and its row says it as any wait.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    covered: bool,
}

impl Earlier {
    pub fn is_empty(&self) -> bool {
        *self == Earlier::default()
    }

    /// The question the row says was asked earlier.
    pub fn shown(&self) -> Option<&Question> {
        self.question.as_ref().filter(|question| question.covered)
    }
}

/// `before.earlier` after `event`, which made `before` into `next`.
pub(crate) fn after(before: &Agent, next: &Agent, event: &str, input: &HookInput) -> Earlier {
    if input.from_sub_agent {
        return before.earlier.clone();
    }
    let mut now = if new_session(before, event, input) { Earlier::default() } else { before.earlier.clone() };
    if matches!(event, "UserPromptSubmit" | "PreInvocation") {
        match input.begun {
            Some(By::Asker) => now.for_other = true,
            // Told in the middle of a turn, it does not say whose that turn is.
            Some(By::Program | By::Message) if before.status == Status::Running && now.for_other => {}
            Some(By::Program) => now.for_other = false,
            Some(By::Message) => now.for_other = before.wait.person == 0,
            Some(By::Person | By::Answer) | None => return Earlier::default(),
        }
        if let Some(question) = &mut now.question { question.covered = true; }
        return now;
    }
    if untold(before, next) {
        now = Earlier::default();
    }
    let wait = next.wait.current.as_ref().filter(|_| next.status == Status::NeedsReply);
    // Its turn is not the last thing the conversation did, and no prompt was told of in between.
    let passed = |question: &Question| !question.covered
        && (matches!(event, "PreToolUse" | "PostToolUse" | "PermissionRequest") || wait.is_some_and(|wait| wait.id != question.id));
    now.question = now.question.filter(|question| !passed(question));
    if let Some(wait) = wait.filter(|wait| event == "Stop" && wait.kind == WaitKind::TurnQuestion && !now.for_other)
        && now.question.as_ref().is_none_or(|question| question.id != wait.id)
    {
        now.question = next.waiting_for.clone().filter(|_| !input.ask_open)
            .map(|text| Question { id: wait.id.clone(), text, at: next.status_since, covered: false });
    }
    now
}

/// Whether the event, no prompt, is of a turn whose beginning nothing told of: the turn before it was over.
fn untold(before: &Agent, next: &Agent) -> bool {
    let over = match before.status {
        Status::Running | Status::NeedsApproval => false,
        Status::NeedsReply => before.wait.current.as_ref().is_none_or(|wait| is_turn(wait.kind)),
        Status::Starting | Status::Idle | Status::Exited => true,
    };
    over && (next.status == Status::Running || (next.status.is_waiting() && next.wait.seq != before.wait.seq))
}

/// `record` once the person dismissed question `id`; none when its row does not say that question (any more).
fn dismissed(record: &Agent, id: &str) -> Option<Agent> {
    record.earlier.shown().filter(|question| question.id == id)?;
    Some(Agent { earlier: Earlier { question: None, ..record.earlier.clone() }, ..record.clone() })
}

/// The person dismissed question `id` on the row of conversation `name`. False, with nothing written, when that is not the
/// question it says now. Read and written under the record lock, which every hook takes.
pub fn dismiss(name: &str, id: &str) -> Res<bool> {
    let _lock = agent::lock()?;
    let record = agent::load(name)?.filter(|record| record.name == name);
    let Some(settled) = record.and_then(|record| dismissed(&record, id)) else { return Ok(false) };
    agent::save(&settled).map(|()| true)
}

#[cfg(test)]
#[path = "earlier_tests.rs"]
mod tests;
