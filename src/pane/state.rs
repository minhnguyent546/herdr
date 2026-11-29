use crate::detect::{Agent, AgentState};
use crate::terminal::TerminalId;

/// Viewport state for a pane.
///
/// Terminal identity, cwd, labels, and agent metadata live in TerminalState.
pub struct PaneState {
    pub attached_terminal_id: TerminalId,
    /// Whether the user has seen this pane since its last state change to Idle.
    /// False = "Done" (agent finished while user was in another workspace).
    pub seen: bool,
    /// Whether unmodified right-click gestures should be forwarded to the pane application.
    pub right_click_passthrough: bool,
    /// Unix time in seconds when the user snoozed this pane, if snoozed.
    /// Cleared by an explicit wake, when the agent becomes blocked, and when
    /// the snoozed agent session ends or does not come back after a restore.
    pub snoozed_at: Option<u64>,
    /// Agent that an unread or snoozed restored pane is resuming. Until that
    /// agent is detected again, the startup gap (no agent, unknown state)
    /// keeps the pane's read and snooze state.
    pub resuming_agent: Option<Agent>,
}

impl PaneState {
    pub fn new(attached_terminal_id: TerminalId) -> Self {
        Self {
            attached_terminal_id,
            seen: true,
            right_click_passthrough: false,
            snoozed_at: None,
            resuming_agent: None,
        }
    }

    pub fn is_snoozed(&self) -> bool {
        self.snoozed_at.is_some()
    }

    /// Read state for attention: a snoozed pane never raises its tab or
    /// workspace to Done.
    pub fn attention_seen(&self) -> bool {
        self.seen || self.is_snoozed()
    }
}

/// Whether a pane presents as snoozed. Live work still shows through: a
/// snoozed pane reads as working or blocked while its agent runs and returns to
/// snoozed when it settles.
pub fn shows_snoozed(state: AgentState, snoozed: bool) -> bool {
    snoozed && matches!(state, AgentState::Idle | AgentState::Unknown)
}

pub fn unix_now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snoozed_presentation_yields_to_live_agent_work() {
        assert!(shows_snoozed(AgentState::Idle, true));
        assert!(shows_snoozed(AgentState::Unknown, true));
        assert!(!shows_snoozed(AgentState::Working, true));
        assert!(!shows_snoozed(AgentState::Blocked, true));
        assert!(!shows_snoozed(AgentState::Idle, false));
    }
}
