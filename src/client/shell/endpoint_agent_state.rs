use std::collections::{HashMap, HashSet};

use crate::api::schema::AgentStatus;
use crate::protocol::{ClientShellAgent, ClientShellSnapshot, PaneSurfaceFrame};

#[derive(Clone, Debug, Default)]
pub(super) struct EndpointAgentPresentation {
    boot_id: Option<String>,
    acknowledged: HashMap<String, u64>,
    completed: HashMap<String, u64>,
    working: HashSet<String>,
    pending_completions: Option<(
        Option<u64>,
        crate::protocol::endpoint::EndpointAgentCompletions,
    )>,
    pending_attention: Option<(
        Option<u64>,
        crate::protocol::endpoint::EndpointPaneAttention,
    )>,
    /// Unread panes reported by the server for the current snapshot. `None`
    /// means the server does not share read state, so this client derives it.
    server_unread: Option<HashSet<String>>,
    /// Snoozed panes reported by the server for the current snapshot, with the
    /// Unix time each was snoozed.
    snoozed_at: std::collections::BTreeMap<String, u64>,
}

impl EndpointAgentPresentation {
    pub(super) fn receive_completions(
        &mut self,
        generation: Option<u64>,
        completions: crate::protocol::endpoint::EndpointAgentCompletions,
    ) {
        if self
            .pending_completions
            .as_ref()
            .is_some_and(|(current_generation, current)| {
                *current_generation == generation
                    && current.boot_id == completions.boot_id
                    && current.revision >= completions.revision
            })
        {
            return;
        }
        self.pending_completions = Some((generation, completions));
    }

    pub(super) fn receive_pane_attention(
        &mut self,
        generation: Option<u64>,
        attention: crate::protocol::endpoint::EndpointPaneAttention,
    ) {
        if self
            .pending_attention
            .as_ref()
            .is_some_and(|(current_generation, current)| {
                *current_generation == generation
                    && current.boot_id == attention.boot_id
                    && current.revision >= attention.revision
            })
        {
            return;
        }
        self.pending_attention = Some((generation, attention));
    }

    #[cfg(test)]
    pub(super) fn project_snapshot(&mut self, snapshot: &mut ClientShellSnapshot) {
        self.project_snapshot_for_generation(snapshot, None);
    }

    pub(super) fn project_snapshot_for_generation(
        &mut self,
        snapshot: &mut ClientShellSnapshot,
        generation: Option<u64>,
    ) {
        if self.boot_id.as_deref() != Some(snapshot.boot_id.as_str()) {
            self.boot_id = Some(snapshot.boot_id.clone());
            self.acknowledged.clear();
            self.completed.clear();
            self.working.clear();
            self.acknowledged.extend(
                snapshot
                    .agents
                    .iter()
                    .map(|agent| (agent.pane_id.clone(), agent.state_change_seq)),
            );
        }
        let pane_ids: HashSet<&str> = snapshot
            .agents
            .iter()
            .map(|agent| agent.pane_id.as_str())
            .collect();
        self.acknowledged
            .retain(|pane_id, _| pane_ids.contains(pane_id.as_str()));
        self.completed
            .retain(|pane_id, _| pane_ids.contains(pane_id.as_str()));
        self.working
            .retain(|pane_id| pane_ids.contains(pane_id.as_str()));
        let completions = self
            .pending_completions
            .take()
            .filter(|(received_generation, projection)| {
                *received_generation == generation
                    && projection.boot_id == snapshot.boot_id
                    && projection.revision == snapshot.revision
            })
            .map(|(_, projection)| projection.completions);
        // Kept rather than taken so re-projecting the same revision stays
        // server-authoritative.
        let server_attention =
            self.pending_attention
                .as_ref()
                .is_some_and(|(received_generation, attention)| {
                    *received_generation == generation
                        && attention.boot_id == snapshot.boot_id
                        && attention.revision == snapshot.revision
                });
        self.snoozed_at = self
            .pending_attention
            .as_ref()
            .filter(|_| server_attention)
            .map(|(_, attention)| attention.snoozed_at.clone())
            .unwrap_or_default();
        self.server_unread = server_attention.then(|| {
            snapshot
                .agents
                .iter()
                .filter(|agent| agent.agent_status == AgentStatus::Done)
                .map(|agent| agent.pane_id.clone())
                .collect()
        });
        if server_attention {
            // Mirror server reads locally so a later snapshot without the
            // companion cannot resurrect Done for panes already read.
            for agent in snapshot
                .agents
                .iter()
                .filter(|agent| agent.agent_status != AgentStatus::Done)
            {
                let acknowledged = self.acknowledged.entry(agent.pane_id.clone()).or_default();
                *acknowledged = (*acknowledged).max(agent.state_change_seq);
            }
        }
        for agent in &mut snapshot.agents {
            match agent.agent_status {
                AgentStatus::Working => {
                    self.working.insert(agent.pane_id.clone());
                    self.completed.remove(&agent.pane_id);
                }
                AgentStatus::Blocked => {
                    self.completed.remove(&agent.pane_id);
                }
                AgentStatus::Idle | AgentStatus::Done => {
                    let observed_work = self.working.remove(&agent.pane_id);
                    let completed = completions.as_ref().map_or_else(
                        || {
                            observed_work
                                || self.completed.get(&agent.pane_id)
                                    == Some(&agent.state_change_seq)
                        },
                        |completions| {
                            completions.get(&agent.pane_id) == Some(&agent.state_change_seq)
                        },
                    );
                    if completed {
                        self.completed
                            .insert(agent.pane_id.clone(), agent.state_change_seq);
                    } else {
                        self.completed.remove(&agent.pane_id);
                    }
                }
                _ => {
                    self.working.remove(&agent.pane_id);
                    self.completed.remove(&agent.pane_id);
                }
            }
            agent.agent_status = self.projected_status(agent);
        }
        project_aggregate_status(snapshot);
    }

    pub(super) fn acknowledge_surface(
        &mut self,
        snapshot: &mut ClientShellSnapshot,
        surface: &PaneSurfaceFrame,
        outer_focused: Option<bool>,
    ) -> bool {
        if self.server_unread.is_some()
            || outer_focused == Some(false)
            || self.boot_id.as_deref() != Some(surface.boot_id.as_str())
            || snapshot.boot_id != surface.boot_id
            || snapshot.revision != surface.projection_revision
        {
            return false;
        }

        let mut changed = false;
        for pane in &surface.panes {
            let Some(agent) = snapshot
                .agents
                .iter()
                .find(|agent| agent.pane_id == pane.pane_id)
            else {
                continue;
            };
            let acknowledged = self.acknowledged.entry(agent.pane_id.clone()).or_default();
            if *acknowledged < agent.state_change_seq {
                *acknowledged = agent.state_change_seq;
                changed = true;
            }
        }
        if changed {
            for agent in &mut snapshot.agents {
                agent.agent_status = self.projected_status(agent);
            }
            project_aggregate_status(snapshot);
        }
        changed
    }

    pub(super) fn snoozed(&self) -> &std::collections::BTreeMap<String, u64> {
        &self.snoozed_at
    }

    pub(super) fn seen(&self, agent: &ClientShellAgent) -> bool {
        if let Some(unread) = &self.server_unread {
            return !unread.contains(&agent.pane_id);
        }
        self.completed.get(&agent.pane_id).is_none_or(|completion| {
            self.acknowledged
                .get(&agent.pane_id)
                .is_some_and(|sequence| sequence >= completion)
        })
    }

    fn projected_status(&self, agent: &ClientShellAgent) -> AgentStatus {
        match agent.agent_status {
            AgentStatus::Idle | AgentStatus::Done => {
                if self.seen(agent) {
                    AgentStatus::Idle
                } else {
                    AgentStatus::Done
                }
            }
            status => status,
        }
    }
}

fn project_aggregate_status(snapshot: &mut ClientShellSnapshot) {
    for tab in &mut snapshot.tabs {
        if let Some(status) = snapshot
            .agents
            .iter()
            .filter(|agent| agent.tab_id == tab.tab_id)
            .map(|agent| agent.agent_status)
            .max_by_key(|status| super::status_priority(*status))
        {
            tab.agent_status = status;
        }
    }
    for workspace in &mut snapshot.workspaces {
        if let Some(status) = snapshot
            .agents
            .iter()
            .filter(|agent| agent.workspace_id == workspace.workspace_id)
            .map(|agent| agent.agent_status)
            .max_by_key(|status| super::status_priority(*status))
        {
            workspace.agent_status = status;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{
        endpoint::EndpointAgentCompletions, FrameData, PaneSurfacePane, SurfaceRect,
    };

    fn agent(status: AgentStatus, sequence: u64) -> ClientShellAgent {
        ClientShellAgent {
            pane_id: "agent-pane".into(),
            workspace_id: "workspace".into(),
            tab_id: "tab".into(),
            name: None,
            display_agent: None,
            agent: None,
            title: None,
            terminal_title: None,
            terminal_title_stripped: None,
            agent_status: status,
            state_change_seq: sequence,
            state_labels: Vec::new(),
            tokens: Vec::new(),
            focused: true,
        }
    }

    fn snapshot(status: AgentStatus, sequence: u64, revision: u64) -> ClientShellSnapshot {
        let mut snapshot = crate::client::shell::tests::snapshot();
        snapshot.boot_id = "endpoint-boot".into();
        snapshot.revision = revision;
        snapshot.agents = vec![agent(status, sequence)];
        snapshot
    }

    fn surface(revision: u64) -> PaneSurfaceFrame {
        let rect = SurfaceRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        };
        PaneSurfaceFrame {
            boot_id: "endpoint-boot".into(),
            projection_revision: revision,
            surface_revision: 1,
            frame: FrameData {
                cells: Vec::new(),
                width: 0,
                height: 0,
                cursor: None,
                hyperlinks: Vec::new(),
                graphics: Vec::new(),
            },
            panes: vec![PaneSurfacePane {
                pane_id: "agent-pane".into(),
                content_revision: 1,
                rect,
                inner_rect: rect,
                scrollbar_rect: None,
                scroll: None,
                focused: true,
                mouse_reporting: false,
                sgr_pixel_mouse: false,
                alternate_screen_active: false,
                pixel_width: 0,
                pixel_height: 0,
            }],
            splits: Vec::new(),
            popup: None,
            graphics: Default::default(),
        }
    }

    #[test]
    fn first_snapshot_establishes_an_idle_baseline_without_server_seen_authority() {
        let mut presentation = EndpointAgentPresentation::default();
        let mut snapshot = snapshot(AgentStatus::Done, 4, 1);

        presentation.project_snapshot(&mut snapshot);

        assert_eq!(snapshot.agents[0].agent_status, AgentStatus::Idle);
    }

    fn assert_idle_sequence(states: &[(AgentStatus, u64)]) {
        let mut presentation = EndpointAgentPresentation::default();
        let mut projected = AgentStatus::Unknown;
        for (revision, &(status, seq)) in states.iter().enumerate() {
            let mut snapshot = snapshot(status, seq, revision as u64 + 1);
            presentation.project_snapshot(&mut snapshot);
            projected = snapshot.agents[0].agent_status;
        }
        assert_eq!(projected, AgentStatus::Idle, "{states:?}");
    }

    fn completions(boot: &str, revision: u64, seq: Option<u64>) -> EndpointAgentCompletions {
        EndpointAgentCompletions {
            boot_id: boot.into(),
            revision,
            completions: seq
                .map(|seq| ("agent-pane".into(), seq))
                .into_iter()
                .collect(),
        }
    }

    #[test]
    fn completion_guard_initial_unknown_to_idle_does_not_project_done() {
        assert_idle_sequence(&[(AgentStatus::Unknown, 0), (AgentStatus::Idle, 1)]);
    }

    #[test]
    fn completion_guard_new_idle_agent_is_not_completed_work() {
        let mut presentation = EndpointAgentPresentation::default();
        let mut baseline = snapshot(AgentStatus::Idle, 0, 1);
        baseline.agents.clear();
        presentation.project_snapshot(&mut baseline);
        let mut ready = snapshot(AgentStatus::Idle, 1, 2);

        presentation.project_snapshot(&mut ready);

        assert_eq!(ready.agents[0].agent_status, AgentStatus::Idle);
    }

    #[test]
    fn completion_guard_session_rebind_does_not_project_done() {
        assert_idle_sequence(&[
            (AgentStatus::Idle, 4),
            (AgentStatus::Unknown, 5),
            (AgentStatus::Idle, 6),
        ]);
    }

    #[test]
    fn completion_guard_startup_blocker_does_not_project_done() {
        assert_idle_sequence(&[
            (AgentStatus::Unknown, 0),
            (AgentStatus::Blocked, 1),
            (AgentStatus::Idle, 2),
        ]);
    }

    #[test]
    fn completion_guard_distinguishes_coalesced_work_from_rebind() {
        for completion in [None, Some(6)] {
            let mut presentation = EndpointAgentPresentation::default();
            let mut baseline = snapshot(AgentStatus::Idle, 4, 1);
            presentation.project_snapshot(&mut baseline);
            presentation.receive_completions(None, completions(&baseline.boot_id, 2, completion));
            let mut settled = snapshot(AgentStatus::Idle, 6, 2);

            presentation.project_snapshot(&mut settled);

            let expected = if completion.is_some() {
                AgentStatus::Done
            } else {
                AgentStatus::Idle
            };
            assert_eq!(settled.agents[0].agent_status, expected);
            presentation.project_snapshot(&mut settled);
            assert_eq!(settled.agents[0].agent_status, expected);
        }
    }

    #[test]
    fn completion_guard_server_suppression_overrides_client_observed_work() {
        let mut presentation = EndpointAgentPresentation::default();
        let mut baseline = snapshot(AgentStatus::Working, 1, 1);
        presentation.project_snapshot(&mut baseline);
        presentation.receive_completions(None, completions(&baseline.boot_id, 2, None));
        let mut settled = snapshot(AgentStatus::Idle, 2, 2);

        presentation.project_snapshot(&mut settled);

        assert_eq!(settled.agents[0].agent_status, AgentStatus::Idle);
    }

    #[test]
    fn completion_guard_companion_is_scoped_to_boot_revision_and_connection() {
        for (boot, revision, generation, seq) in [
            ("old-boot", 2, Some(1), 6),
            ("endpoint-boot", 1, Some(1), 6),
            ("endpoint-boot", 2, Some(0), 6),
            ("endpoint-boot", 2, Some(1), 5),
        ] {
            let mut presentation = EndpointAgentPresentation::default();
            let mut baseline = snapshot(AgentStatus::Idle, 4, 1);
            presentation.project_snapshot_for_generation(&mut baseline, Some(1));
            presentation.receive_completions(generation, completions(boot, revision, Some(seq)));
            let mut settled = snapshot(AgentStatus::Idle, 6, 2);

            presentation.project_snapshot_for_generation(&mut settled, Some(1));

            assert_eq!(settled.agents[0].agent_status, AgentStatus::Idle);
        }
    }

    #[test]
    fn completion_guard_new_boot_baselines_existing_completions() {
        let mut presentation = EndpointAgentPresentation::default();
        let mut old = snapshot(AgentStatus::Working, 1, 1);
        old.boot_id = "old-boot".into();
        presentation.project_snapshot(&mut old);
        presentation.receive_completions(None, completions("endpoint-boot", 1, Some(6)));
        let mut restored = snapshot(AgentStatus::Idle, 6, 1);

        presentation.project_snapshot(&mut restored);

        assert_eq!(restored.agents[0].agent_status, AgentStatus::Idle);
    }

    #[test]
    fn unpresented_working_completion_projects_done() {
        let mut presentation = EndpointAgentPresentation::default();
        let mut initial = snapshot(AgentStatus::Working, 4, 1);
        presentation.project_snapshot(&mut initial);
        let mut completed = snapshot(AgentStatus::Idle, 5, 2);

        presentation.project_snapshot(&mut completed);

        assert_eq!(completed.agents[0].agent_status, AgentStatus::Done);
    }

    #[test]
    fn coherent_presented_surface_acknowledges_completion() {
        let mut presentation = EndpointAgentPresentation::default();
        let mut initial = snapshot(AgentStatus::Working, 4, 1);
        presentation.project_snapshot(&mut initial);
        let mut completed = snapshot(AgentStatus::Idle, 5, 2);
        presentation.project_snapshot(&mut completed);

        assert!(presentation.acknowledge_surface(&mut completed, &surface(2), Some(true)));
        assert_eq!(completed.agents[0].agent_status, AgentStatus::Idle);
    }

    #[test]
    fn clients_acknowledge_the_same_endpoint_completion_independently() {
        let mut viewing_client = EndpointAgentPresentation::default();
        let mut background_client = EndpointAgentPresentation::default();
        let mut initial_for_viewer = snapshot(AgentStatus::Working, 4, 1);
        let mut initial_for_background = initial_for_viewer.clone();
        viewing_client.project_snapshot(&mut initial_for_viewer);
        background_client.project_snapshot(&mut initial_for_background);
        let mut completed_for_viewer = snapshot(AgentStatus::Idle, 5, 2);
        let mut completed_for_background = completed_for_viewer.clone();
        viewing_client.project_snapshot(&mut completed_for_viewer);
        background_client.project_snapshot(&mut completed_for_background);

        assert!(viewing_client.acknowledge_surface(
            &mut completed_for_viewer,
            &surface(2),
            Some(true)
        ));

        assert_eq!(
            completed_for_viewer.agents[0].agent_status,
            AgentStatus::Idle
        );
        assert_eq!(
            completed_for_background.agents[0].agent_status,
            AgentStatus::Done
        );
    }

    fn attention(boot: &str, revision: u64) -> crate::protocol::endpoint::EndpointPaneAttention {
        crate::protocol::endpoint::EndpointPaneAttention {
            boot_id: boot.into(),
            revision,
            snoozed_at: Default::default(),
        }
    }

    fn project_with_attention(
        presentation: &mut EndpointAgentPresentation,
        status: AgentStatus,
        sequence: u64,
        revision: u64,
    ) -> ClientShellSnapshot {
        let mut snapshot = snapshot(status, sequence, revision);
        presentation.receive_pane_attention(Some(1), attention(&snapshot.boot_id, revision));
        presentation.project_snapshot_for_generation(&mut snapshot, Some(1));
        snapshot
    }

    #[test]
    fn server_attention_keeps_unread_done_on_first_snapshot() {
        let mut presentation = EndpointAgentPresentation::default();

        let snapshot = project_with_attention(&mut presentation, AgentStatus::Done, 4, 1);

        assert_eq!(snapshot.agents[0].agent_status, AgentStatus::Done);
        assert!(!presentation.seen(&snapshot.agents[0]));
    }

    #[test]
    fn server_attention_reports_read_completion_as_idle() {
        let mut presentation = EndpointAgentPresentation::default();
        project_with_attention(&mut presentation, AgentStatus::Working, 4, 1);

        let snapshot = project_with_attention(&mut presentation, AgentStatus::Idle, 5, 2);

        assert_eq!(snapshot.agents[0].agent_status, AgentStatus::Idle);
    }

    #[test]
    fn server_attention_disables_client_surface_acknowledgement() {
        let mut presentation = EndpointAgentPresentation::default();
        project_with_attention(&mut presentation, AgentStatus::Working, 4, 1);
        let mut completed = project_with_attention(&mut presentation, AgentStatus::Done, 5, 2);

        assert!(!presentation.acknowledge_surface(&mut completed, &surface(2), Some(true)));
        assert_eq!(completed.agents[0].agent_status, AgentStatus::Done);
    }

    #[test]
    fn reprojecting_the_same_revision_stays_server_authoritative() {
        let mut presentation = EndpointAgentPresentation::default();
        // A first snapshot that is unread on the server. The client-local
        // baseline would show it Idle, so only server authority keeps Done.
        project_with_attention(&mut presentation, AgentStatus::Done, 4, 1);

        let mut again = snapshot(AgentStatus::Done, 4, 1);
        presentation.project_snapshot_for_generation(&mut again, Some(1));

        assert_eq!(again.agents[0].agent_status, AgentStatus::Done);
        assert!(!presentation.acknowledge_surface(&mut again, &surface(1), Some(true)));
    }

    #[test]
    fn older_pane_attention_does_not_replace_a_newer_one() {
        let mut presentation = EndpointAgentPresentation::default();
        let mut current = snapshot(AgentStatus::Done, 4, 3);
        presentation.receive_pane_attention(Some(1), attention(&current.boot_id, 3));
        presentation.receive_pane_attention(Some(1), attention(&current.boot_id, 2));

        presentation.project_snapshot_for_generation(&mut current, Some(1));

        assert_eq!(current.agents[0].agent_status, AgentStatus::Done);
    }

    #[test]
    fn snapshot_without_companion_does_not_resurrect_a_server_read_completion() {
        let mut presentation = EndpointAgentPresentation::default();
        project_with_attention(&mut presentation, AgentStatus::Working, 4, 1);
        project_with_attention(&mut presentation, AgentStatus::Idle, 5, 2);

        let mut fallback = snapshot(AgentStatus::Idle, 5, 3);
        presentation.project_snapshot_for_generation(&mut fallback, Some(1));

        assert_eq!(fallback.agents[0].agent_status, AgentStatus::Idle);
    }

    #[test]
    fn server_attention_is_scoped_to_boot_revision_and_connection() {
        for (boot, revision, generation) in [
            ("old-boot", 1, Some(1)),
            ("endpoint-boot", 2, Some(1)),
            ("endpoint-boot", 1, Some(0)),
        ] {
            let mut presentation = EndpointAgentPresentation::default();
            presentation.receive_pane_attention(generation, attention(boot, revision));
            let mut snapshot = snapshot(AgentStatus::Done, 4, 1);

            presentation.project_snapshot_for_generation(&mut snapshot, Some(1));

            assert_eq!(
                snapshot.agents[0].agent_status,
                AgentStatus::Idle,
                "local baseline applies for {boot} rev {revision} gen {generation:?}"
            );
        }
    }

    #[test]
    fn snoozed_panes_come_only_from_the_matching_attention() {
        let snoozed_attention = |boot: &str, revision| {
            let mut attention = attention(boot, revision);
            attention.snoozed_at.insert("pane-1".into(), 7);
            attention
        };
        let mut presentation = EndpointAgentPresentation::default();
        let mut current = snapshot(AgentStatus::Idle, 4, 1);
        presentation.receive_pane_attention(Some(1), snoozed_attention(&current.boot_id, 1));
        presentation.project_snapshot_for_generation(&mut current, Some(1));
        assert_eq!(presentation.snoozed().get("pane-1"), Some(&7));

        let mut without_companion = snapshot(AgentStatus::Idle, 4, 2);
        presentation.project_snapshot_for_generation(&mut without_companion, Some(1));
        assert!(presentation.snoozed().is_empty());

        for (boot, revision, generation) in [
            ("old-boot", 1, Some(1)),
            ("endpoint-boot", 2, Some(1)),
            ("endpoint-boot", 1, Some(0)),
        ] {
            let mut presentation = EndpointAgentPresentation::default();
            presentation.receive_pane_attention(generation, snoozed_attention(boot, revision));
            let mut snapshot = snapshot(AgentStatus::Idle, 4, 1);
            presentation.project_snapshot_for_generation(&mut snapshot, Some(1));
            assert!(
                presentation.snoozed().is_empty(),
                "ignored for {boot} rev {revision} gen {generation:?}"
            );
        }
    }

    #[test]
    fn stale_or_unfocused_surface_does_not_acknowledge_completion() {
        let mut presentation = EndpointAgentPresentation::default();
        let mut initial = snapshot(AgentStatus::Working, 4, 1);
        presentation.project_snapshot(&mut initial);
        let mut completed = snapshot(AgentStatus::Idle, 5, 2);
        presentation.project_snapshot(&mut completed);

        assert!(!presentation.acknowledge_surface(&mut completed, &surface(1), Some(true)));
        assert!(!presentation.acknowledge_surface(&mut completed, &surface(2), Some(false)));
        assert_eq!(completed.agents[0].agent_status, AgentStatus::Done);
    }
}
