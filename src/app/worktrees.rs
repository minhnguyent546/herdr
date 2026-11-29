use super::App;

impl App {
    pub(crate) fn should_shutdown_workspace_terminal_runtimes_for_worktree_remove(
        force: bool,
    ) -> bool {
        force || cfg!(windows)
    }

    pub(crate) fn close_removed_linked_worktree_workspace(&mut self, ws_idx: usize) {
        let removed_workspace_was_active = self.state.active == Some(ws_idx);
        let parent_key = self
            .state
            .workspaces
            .get(ws_idx)
            .and_then(|workspace| workspace.worktree_space())
            .filter(|space| space.is_linked_worktree)
            .map(|space| space.key.clone());

        self.state.selected = ws_idx;
        let previous_focus = self.state.current_pane_focus_target();
        let close_indices = self.state.workspace_close_indices(ws_idx);
        if !self.state.remove_workspaces(close_indices) {
            return;
        }

        // Acknowledge only the final focus target, never the workspace that
        // removal promoted on the way to the parent checkout.
        let parent_idx = parent_key
            .filter(|_| removed_workspace_was_active)
            .and_then(|parent_key| {
                self.state.workspaces.iter().position(|workspace| {
                    workspace
                        .worktree_space()
                        .is_some_and(|space| !space.is_linked_worktree && space.key == parent_key)
                })
            });
        match parent_idx {
            Some(parent_idx) => self.state.switch_workspace(parent_idx),
            None => {
                self.state.finish_pane_focus_transition_from(previous_focus);
            }
        }
    }

    pub(crate) fn shutdown_workspace_terminal_runtimes_for_worktree_remove(
        &mut self,
        ws_idx: usize,
    ) -> Vec<crate::layout::PaneId> {
        let mut shutdown_panes = Vec::new();
        for pane_id in self.state.pane_ids_for_workspace(ws_idx) {
            let Some(terminal_id) = self.state.terminal_id_for_pane(ws_idx, pane_id) else {
                continue;
            };
            if self.terminal_runtimes.get(&terminal_id).is_none() {
                continue;
            }
            tracing::debug!(
                workspace_index = ws_idx,
                terminal_id = %terminal_id,
                "shutting down terminal runtime before worktree removal"
            );
            *self
                .pending_worktree_remove_runtime_exits
                .entry(pane_id)
                .or_default() += 1;
            shutdown_panes.push(pane_id);
            self.shutdown_terminal_runtime(terminal_id);
        }
        shutdown_panes
    }
}

#[cfg(test)]
mod tests {
    use super::App;

    #[test]
    fn worktree_remove_runtime_shutdown_policy_preserves_windows_safe_remove() {
        assert_eq!(
            App::should_shutdown_workspace_terminal_runtimes_for_worktree_remove(false),
            cfg!(windows)
        );
        assert!(App::should_shutdown_workspace_terminal_runtimes_for_worktree_remove(true));
    }

    fn membership(checkout: &str, linked: bool) -> crate::workspace::WorktreeSpaceMembership {
        crate::workspace::WorktreeSpaceMembership {
            key: "repo-key".into(),
            label: "herdr".into(),
            repo_root: "/repo/herdr".into(),
            checkout_path: checkout.into(),
            is_linked_worktree: linked,
        }
    }

    #[test]
    fn removing_active_linked_worktree_reads_only_the_parent_checkout() {
        let (_api_tx, api_rx) = tokio::sync::mpsc::unbounded_channel();
        let mut app = App::new(
            &crate::config::Config::default(),
            crate::app::AppPolicy::TEST,
            None,
            api_rx,
            crate::api::EventHub::default(),
        );
        let mut parent = crate::workspace::Workspace::test_new("main");
        parent.worktree_space = Some(membership("/repo/herdr", false));
        let unrelated = crate::workspace::Workspace::test_new("unrelated");
        let mut linked = crate::workspace::Workspace::test_new("issue");
        linked.worktree_space = Some(membership("/repo/herdr-issue", true));
        app.state.workspaces = vec![parent, unrelated, linked];
        app.state.ensure_test_terminals();
        app.state.active = Some(2);
        app.state.selected = 2;
        let parent_pane = app.state.workspaces[0].tabs[0].root_pane;
        let unrelated_pane = app.state.workspaces[1].tabs[0].root_pane;
        for (ws_idx, pane_id) in [(0, parent_pane), (1, unrelated_pane)] {
            app.state.workspaces[ws_idx]
                .pane_state_mut(pane_id)
                .unwrap()
                .seen = false;
        }

        app.close_removed_linked_worktree_workspace(2);

        assert_eq!(app.state.active, Some(0));
        assert!(app.state.workspaces[0].tabs[0].panes[&parent_pane].seen);
        assert!(
            !app.state.workspaces[1].tabs[0].panes[&unrelated_pane].seen,
            "removal passed over this workspace without showing it"
        );
        app.state.assert_invariants_for_test();
    }
}
