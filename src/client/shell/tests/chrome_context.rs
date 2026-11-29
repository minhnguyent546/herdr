use super::*;

#[test]
fn tab_overflow_controls_scroll_the_client_owned_tab_bar() {
    let mut snapshot = snapshot();
    snapshot.tabs.extend((2..=8).map(|number| ClientShellTab {
        tab_id: format!("tab_{number}"),
        workspace_id: "ws_1".into(),
        number,
        label: number.to_string(),
        custom_label: false,
        zoomed: false,
        focused: false,
        agent_status: AgentStatus::Idle,
    }));
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot));
    state.set_pane_surface(surface());
    state.compose(80, 20).expect("overflow tab bar");

    assert!(state.hits.tab_scroll_right.width > 0);
    let scroll_right = state.hits.tab_scroll_right;
    let outcome =
        state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: scroll_right.x + 1,
            row: scroll_right.y,
            modifiers: KeyModifiers::empty(),
        })]);
    assert!(outcome.repaint);
    assert_eq!(state.tab_scroll, 1);

    let mut update = state.snapshot.as_deref().expect("snapshot").clone();
    update.focused_tab_id = Some("tab_8".into());
    for tab in &mut update.tabs {
        tab.focused = tab.tab_id == "tab_8";
    }
    state.set_snapshot(Box::new(update));
    state.compose(80, 20).expect("focused overflow tab");
    assert!(state.hits.tabs.iter().any(|(_, tab_id)| tab_id == "tab_8"));

    state.compose(300, 20).expect("tabs without overflow");
    assert_eq!(state.tab_scroll, 0);
    assert_eq!(state.hits.tabs.len(), 8);
    state.compose(80, 20).expect("focused tab after narrowing");
    assert!(state.hits.tabs.iter().any(|(_, tab_id)| tab_id == "tab_8"));
}

#[test]
fn focused_last_overflow_tab_shows_its_full_label() {
    let mut projected = snapshot();
    let labels = [
        "1",
        "Laiza Portfolio Site",
        "linkedin posts",
        "update cv",
        "nvim",
        "brother",
        "day organiser",
        "nvim test",
    ];
    projected.tabs = labels
        .iter()
        .enumerate()
        .map(|(index, label)| ClientShellTab {
            tab_id: format!("tab_{}", index + 1),
            workspace_id: "ws_1".into(),
            number: index + 1,
            label: (*label).into(),
            custom_label: index > 0,
            zoomed: false,
            focused: index == 7,
            agent_status: AgentStatus::Idle,
        })
        .collect();
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    for number in [8, 7, 8] {
        let tab_id = format!("tab_{number}");
        projected.focused_tab_id = Some(tab_id.clone());
        projected.workspaces[0].active_tab_id = tab_id.clone();
        projected.panes[0].tab_id = tab_id.clone();
        for tab in &mut projected.tabs {
            tab.focused = tab.tab_id == tab_id;
        }
        state.set_snapshot(Box::new(projected.clone()));
        state.set_pane_surface(surface());
        let frame = state
            .compose(133, 20)
            .expect("reporter's overflowing strip");
        assert_eq!(
            state.hits.new_tab.right() - state.hits.tab_scroll_left.x,
            107
        );
        let rect = state
            .hits
            .tabs
            .iter()
            .find(|(_, id)| id == &tab_id)
            .expect("focused tab")
            .0;
        let text = (rect.x..rect.right())
            .map(|x| {
                frame.cells[(rect.y * frame.width + x) as usize]
                    .symbol
                    .as_str()
            })
            .collect::<String>();
        assert!(
            text.contains(labels[number - 1]),
            "focused tab rendered as {text:?}, rect={rect:?}"
        );
    }

    // Manual scrolling must be able to reveal the rest of a partially drawn last tab.
    let end_scroll = state.tab_scroll;
    let left = state.hits.tab_scroll_left;
    state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: left.x + 1,
        row: left.y,
        modifiers: KeyModifiers::empty(),
    })]);
    let frame = state.compose(133, 20).expect("manual scroll left");
    assert_eq!(state.tab_scroll, end_scroll - 1);
    let right = state.hits.tab_scroll_right;
    assert_eq!(
        frame.cells[(right.y * frame.width + right.x + 1) as usize].fg,
        crate::protocol::color_to_u32(state.config.palette.overlay1),
        "right arrow stays enabled while the final tab is clipped"
    );
    state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: right.x + 1,
        row: right.y,
        modifiers: KeyModifiers::empty(),
    })]);
    let frame = state.compose(133, 20).expect("manual scroll right");
    assert_eq!(state.tab_scroll, end_scroll);
    assert!(frame_rows(&frame)[0].contains("nvim test"));
    assert_eq!(
        frame.cells[(right.y * frame.width + right.x + 1) as usize].fg,
        crate::protocol::color_to_u32(state.config.palette.overlay0),
        "right arrow dims at the useful scroll limit"
    );
}

#[test]
fn focused_workspace_change_reveals_new_workspace_in_full_sidebar() {
    let mut initial = snapshot();
    let template = initial.workspaces[0].clone();
    initial.workspaces = (1..=12)
        .map(|number| ClientShellWorkspace {
            workspace_id: format!("ws_{number}"),
            number,
            label: format!("space-{number}"),
            branch: None,
            focused: number == 1,
            ..template.clone()
        })
        .collect();

    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(initial));
    state.set_pane_surface(surface());
    state.compose(106, 20).expect("full sidebar");
    assert!(state.hits.workspace_max_scroll > 0);
    assert!(state
        .hits
        .workspaces
        .iter()
        .all(|hit| hit.workspace_id != "ws_12"));

    let mut update = state.snapshot.as_deref().expect("snapshot").clone();
    update.revision = 2;
    update.focused_workspace_id = Some("ws_12".into());
    for workspace in &mut update.workspaces {
        workspace.focused = workspace.workspace_id == "ws_12";
    }
    let mut updated_surface = surface();
    updated_surface.projection_revision = 2;
    state.set_snapshot(Box::new(update));
    state.set_pane_surface(updated_surface);
    state.compose(106, 2).expect("zero-height workspace body");
    assert!(state.reveal_focused_workspace);
    state.compose(106, 20).expect("updated full sidebar");

    assert!(state
        .hits
        .workspaces
        .iter()
        .any(|hit| hit.workspace_id == "ws_12"));
}

#[test]
fn client_owned_sidebar_dividers_resize_live() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    state.compose(106, 30).expect("expanded sidebar");
    assert!(state.hits.machines.is_empty());
    let workspace_body = state.hits.workspace_body;
    let needless_scroll =
        state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: workspace_body.x,
            row: workspace_body.y,
            modifiers: KeyModifiers::empty(),
        })]);
    assert_eq!(state.hits.workspace_max_scroll, 0);
    assert_eq!(state.workspace_scroll, 0);
    assert!(!needless_scroll.repaint);
    let width_divider = state.hits.sidebar_divider;
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: width_divider.x,
        row: width_divider.y + 2,
        modifiers: KeyModifiers::empty(),
    })]);
    let resize =
        state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 31,
            row: width_divider.y + 2,
            modifiers: KeyModifiers::empty(),
        })]);
    assert_eq!(state.sidebar_width, 32);
    assert!(state.sidebar_width_manual);
    assert!(resize.repaint);
    assert!(resize.resize);
    let waiting_frame = state.compose(106, 30).expect("waiting for resized surface");
    let waiting_text: String = waiting_frame
        .cells
        .iter()
        .map(|cell| cell.symbol.as_str())
        .collect();
    assert!(
        waiting_text.contains(" spaces"),
        "local sidebar must keep spaces while resizing: {waiting_text}"
    );
    assert!(!waiting_text.contains(" machines"));
    assert!(!waiting_text.contains("Select a connected machine"));
    assert!(!waiting_text.contains("LIVE"));
    assert!(waiting_frame.cursor.is_none());
    assert!(state.pane_surface.is_none());
    assert!(state.hits.panes.is_empty());
    assert!(state.hits.pane_splits.is_empty());
    assert!(state.hits.machines.is_empty());
    assert_eq!(state.hits.sidebar_divider.x, 31);
    assert_eq!(state.hits.workspaces[0].workspace_id, "ws_1");

    let next_resize =
        state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 32,
            row: width_divider.y + 2,
            modifiers: KeyModifiers::empty(),
        })]);
    assert!(next_resize.resize);
    state.compose(106, 30).expect("continued resize");
    assert_eq!(state.hits.sidebar_divider.x, 32);
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Up(MouseButton::Left),
        column: 32,
        row: width_divider.y + 2,
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(state.chrome_drag.is_none());

    state.set_pane_surface(surface());
    let recovered_frame = state.compose(106, 30).expect("resized sidebar");
    let recovered_text: String = recovered_frame
        .cells
        .iter()
        .map(|cell| cell.symbol.as_str())
        .collect();
    assert!(recovered_text.contains(" spaces"));
    assert!(recovered_text.contains("LIVE"));
    assert!(!state.hits.panes.is_empty());
    let section_divider = state.hits.sidebar_section_divider;
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: section_divider.x + 2,
        row: section_divider.y,
        modifiers: KeyModifiers::empty(),
    })]);
    let split = state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        column: section_divider.x + 2,
        row: 20,
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(state.sidebar_section_split > 0.6);
    assert!(split.repaint);
    assert!(!split.resize);
}

#[test]
fn context_menus_capture_stable_targets_and_route_actions() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    state.compose(106, 20).expect("composed frame");

    let workspace = state.hits.workspaces[0].rect;
    let open_workspace_menu =
        state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            column: workspace.x + 2,
            row: workspace.y,
            modifiers: KeyModifiers::empty(),
        })]);
    assert!(open_workspace_menu.actions.is_empty());
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Workspace { ref workspace_id, .. },
            ..
        })) if workspace_id == "ws_1"
    ));
    let workspace_items = match state.overlay.as_ref() {
        Some(ClientShellOverlay::ContextMenu(menu)) => menu.items(),
        _ => panic!("workspace context menu"),
    };
    assert!(workspace_items
        .iter()
        .any(|item| item.action == ClientContextMenuAction::NewWorktree));
    state.compose(106, 20).expect("workspace context menu");
    let rename = state.hits.context_menu_rows[0].0;
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: rename.x + 1,
        row: rename.y,
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            target: ClientRenameTarget::Workspace { ref workspace_id },
            ..
        })) if workspace_id == "ws_1"
    ));

    state.overlay = None;
    state.compose(106, 20).expect("composed frame");
    let pane = state.hits.panes[0].rect;
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Right),
        column: pane.x + 1,
        row: pane.y,
        modifiers: KeyModifiers::empty(),
    })]);
    state.compose(106, 20).expect("pane context menu");
    let split_index = match state.overlay.as_ref() {
        Some(ClientShellOverlay::ContextMenu(menu)) => menu
            .items()
            .iter()
            .position(|item| item.action == ClientContextMenuAction::SplitRight)
            .expect("split right item"),
        _ => panic!("pane context menu"),
    };
    let split = state.hits.context_menu_rows[split_index].0;
    let outcome =
        state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: split.x + 1,
            row: split.y,
            modifiers: KeyModifiers::empty(),
        })]);
    let [ClientShellAction::Endpoint { request, .. }] = &outcome.actions[..] else {
        panic!("pane split context action should use endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::PaneSplit(params)
            if params.target_pane_id.as_deref() == Some("pane_1")
                && params.direction == crate::api::schema::SplitDirection::Right
    ));
}

#[test]
fn global_menu_opens_from_sidebar_and_routes_client_actions() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    state.compose(106, 30).expect("shell frame");
    let launcher = state.hits.global_launcher;
    assert_ne!(launcher, Rect::default());

    let open = state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: launcher.x,
        row: launcher.y,
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(open.repaint);
    let menu = state.compose(106, 30).expect("global menu");
    let text = menu
        .cells
        .chunks(menu.width as usize)
        .map(|row| {
            row.iter()
                .map(|cell| cell.symbol.as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("settings"));
    assert!(text.contains("keybinds"));
    assert!(text.contains("reload config"));
    assert!(text.contains("detach"));

    let keybinds = state.hits.global_menu_rows[1].0;
    let help = state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: keybinds.x,
        row: keybinds.y,
        modifiers: KeyModifiers::empty(),
    })]);
    assert!(help.actions.is_empty());
    assert!(matches!(state.overlay, Some(ClientShellOverlay::Help(_))));

    state.overlay = Some(ClientShellOverlay::GlobalMenu(ClientGlobalMenuOverlay {
        highlighted: 3,
    }));
    let detach = state.handle_input_bytes(b"\r");
    assert!(detach.detach);
    assert!(state.overlay.is_none());
}

#[test]
fn new_tab_overlay_owns_text_cursor_and_submits_public_api_request() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    let mut open = ClientShellInput::default();
    state.record_binding(
        crate::input::KeybindMatch::Action(crate::input::KeybindAction::NewTab),
        &mut open,
    );
    assert!(open.actions.is_empty());
    let frame = state.compose(106, 20).expect("new tab overlay");
    let text = frame
        .cells
        .chunks(frame.width as usize)
        .map(|row| {
            row.iter()
                .map(|cell| cell.symbol.as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("new tab"));
    assert!(text.contains("save"));
    let restored = frame.to_ratatui_buffer().expect("overlay frame");
    assert!(!restored
        .cell((26, 7))
        .expect("overlay title cell")
        .modifier
        .contains(Modifier::DIM));
    assert!(frame.cursor.as_ref().is_some_and(|cursor| cursor.visible));

    assert!(state.handle_input_bytes(b"logs").actions.is_empty());
    let create = state.handle_input_bytes(b"\r");
    let [ClientShellAction::Endpoint { request, .. }] = &create.actions[..] else {
        panic!("new tab save should use endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::TabCreate(params)
            if params.workspace_id.as_deref() == Some("ws_1")
                && params.label.as_deref() == Some("logs")
    ));
    assert!(state.overlay.is_none());
}

#[test]
fn close_confirmation_error_becomes_client_owned_overlay_and_stable_workspace_close() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.set_snapshot(Box::new(snapshot()));
    state.set_pane_surface(surface());
    let mut close = ClientShellInput::default();
    // Exercise the server error fallback directly: last-pane keybindings now
    // confirm locally before issuing a request.
    state.push_endpoint_method(
        crate::api::schema::Method::PaneClose(crate::api::schema::PaneTarget {
            pane_id: "pane_1".into(),
        }),
        &mut close,
    );
    let [ClientShellAction::Endpoint { request, .. }] = &close.actions[..] else {
        panic!("pane close should use endpoint API");
    };
    let request_id = request.id.clone();
    assert!(
        state
            .handle_endpoint_result(
                "boot-1",
                &request_id,
                Err(ClientShellEndpointError {
                    code: Some("confirmation_required".into()),
                    message: "confirmation required".into(),
                }),
            )
            .0
    );
    let frame = state.compose(106, 20).expect("confirmation overlay");
    let text = frame
        .cells
        .chunks(frame.width as usize)
        .map(|row| {
            row.iter()
                .map(|cell| cell.symbol.as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("Close workspace?"));
    assert!(text.contains("1 pane"));

    let confirm = state.handle_input_bytes(b"\r");
    let [ClientShellAction::Endpoint { request, .. }] = &confirm.actions[..] else {
        panic!("confirmation should use endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::WorkspaceClose(params)
            if params.workspace_id == "ws_1" && !params.close_group
    ));
}

fn sidebar_agent(pane_id: &str, agent_status: AgentStatus, focused: bool) -> ClientShellAgent {
    ClientShellAgent {
        pane_id: pane_id.into(),
        workspace_id: "ws_1".into(),
        tab_id: "tab_1".into(),
        name: Some(pane_id.into()),
        display_agent: None,
        agent: None,
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status,
        state_change_seq: 1,
        state_labels: Vec::new(),
        tokens: Vec::new(),
        focused,
    }
}

/// `pane_1` is focused; `pane_2` is a background agent shown as `status`.
fn state_with_background_agent(status: AgentStatus) -> ClientShellState {
    state_with_background_agent_in(status, "tab_1")
}

fn state_with_background_agent_in(status: AgentStatus, tab_id: &str) -> ClientShellState {
    let with_background = |status, state_change_seq| {
        let mut snapshot = snapshot();
        if !snapshot.tabs.iter().any(|tab| tab.tab_id == tab_id) {
            let mut tab = snapshot.tabs[0].clone();
            tab.tab_id = tab_id.into();
            tab.focused = false;
            tab.number = 2;
            tab.label = "2".into();
            snapshot.tabs.push(tab);
        }
        snapshot.panes.push(ClientShellPane {
            pane_id: "pane_2".into(),
            workspace_id: "ws_1".into(),
            tab_id: tab_id.into(),
            label: None,
            cwd: Some("/repo".into()),
            foreground_cwd: Some("/repo".into()),
            focused: false,
            right_click_passthrough: false,
        });
        let mut background = sidebar_agent("pane_2", status, false);
        background.state_change_seq = state_change_seq;
        background.tab_id = tab_id.into();
        snapshot.agents = vec![sidebar_agent("pane_1", AgentStatus::Idle, true), background];
        Box::new(snapshot)
    };
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    if status == AgentStatus::Done {
        // Without the server's read state, the client shows Done only for a
        // completion it watched happen.
        state.set_snapshot(with_background(AgentStatus::Working, 1));
    }
    state.set_snapshot(with_background(status, 2));
    state.set_pane_surface(surface());
    state
}

fn right_click_agent_row(
    state: &mut ClientShellState,
    pane_id: &str,
) -> Vec<ClientContextMenuItem> {
    state.compose(106, 30).expect("shell frame");
    let row = state
        .hits
        .agents
        .iter()
        .find(|(_, id)| id == pane_id)
        .map(|(rect, _)| *rect)
        .expect("sidebar agent row");
    state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Right),
        column: row.x + 1,
        row: row.y,
        modifiers: KeyModifiers::empty(),
    })]);
    match state.overlay.as_ref() {
        Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target:
                ClientContextMenuTarget::Pane {
                    pane_id: target, ..
                },
            ..
        })) if target == pane_id => match state.overlay.as_ref() {
            Some(ClientShellOverlay::ContextMenu(menu)) => menu.items(),
            _ => unreachable!(),
        },
        _ => panic!("agent row right-click should open that pane's menu"),
    }
}

fn offers_mark_unread(items: &[ClientContextMenuItem]) -> bool {
    items
        .iter()
        .any(|item| item.action == ClientContextMenuAction::MarkUnread)
}

#[test]
fn agent_row_menu_marks_a_read_background_agent_unread() {
    let mut state = state_with_background_agent(AgentStatus::Idle);

    let items = right_click_agent_row(&mut state, "pane_2");
    let index = items
        .iter()
        .position(|item| item.action == ClientContextMenuAction::MarkUnread)
        .expect("mark unread item");
    assert_eq!(items[index].label, "Mark as unread");
    state.compose(106, 30).expect("pane context menu");
    let item = state.hits.context_menu_rows[index].0;
    let outcome = state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: item.x + 1,
        row: item.y,
        modifiers: KeyModifiers::empty(),
    })]);

    let [ClientShellAction::Endpoint { request, .. }] = &outcome.actions[..] else {
        panic!("mark unread should use the endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::PaneMarkUnread(target) if target.pane_id == "pane_2"
    ));
}

#[test]
fn agent_row_menu_hides_mark_unread_when_it_cannot_apply() {
    let mut focused = state_with_background_agent(AgentStatus::Idle);
    assert!(!offers_mark_unread(&right_click_agent_row(
        &mut focused,
        "pane_1"
    )));

    let mut already_unread = state_with_background_agent(AgentStatus::Done);
    assert!(!offers_mark_unread(&right_click_agent_row(
        &mut already_unread,
        "pane_2"
    )));

    let mut stock_server = state_with_background_agent(AgentStatus::Idle);
    stock_server.set_endpoint_methods(Some(vec!["pane.focus".into(), "pane.rename".into()]));
    assert!(!offers_mark_unread(&right_click_agent_row(
        &mut stock_server,
        "pane_2"
    )));
}

#[test]
fn agent_row_menu_offers_swap_only_within_the_focused_tab() {
    let offers_swap = |items: &[ClientContextMenuItem]| {
        items
            .iter()
            .any(|item| item.action == ClientContextMenuAction::SwapWithFocusedPane)
    };

    let mut same_tab = state_with_background_agent_in(AgentStatus::Idle, "tab_1");
    assert!(offers_swap(&right_click_agent_row(&mut same_tab, "pane_2")));

    let mut other_tab = state_with_background_agent_in(AgentStatus::Idle, "tab_2");
    let items = right_click_agent_row(&mut other_tab, "pane_2");
    assert!(!offers_swap(&items));
    assert!(offers_mark_unread(&items));
}

/// Re-sends the current snapshot with the server's attention companion,
/// listing `snoozed` panes, as a snooze-aware server does.
fn deliver_snoozed(state: &mut ClientShellState, snoozed: &[(&str, u64)]) {
    let endpoint_id = state.active_endpoint_id.clone();
    // Same revision and generation, so the fixture's pane surface stays current.
    let snapshot = state.snapshot.as_deref().expect("snapshot").clone();
    let endpoint = state
        .endpoints
        .iter_mut()
        .find(|endpoint| endpoint.endpoint_id == endpoint_id)
        .expect("active endpoint");
    endpoint.agent_presentation.receive_pane_attention(
        None,
        crate::protocol::endpoint::EndpointPaneAttention {
            boot_id: snapshot.boot_id.clone(),
            revision: snapshot.revision,
            snoozed_at: snoozed
                .iter()
                .map(|(pane_id, at)| ((*pane_id).to_owned(), *at))
                .collect(),
        },
    );
    state.set_snapshot(Box::new(snapshot));
}

/// Composes the shell and returns the agent rows top to bottom with their text.
fn rendered_agent_rows(
    state: &mut ClientShellState,
) -> Vec<(String, String, Option<ratatui::style::Color>)> {
    let frame = state.compose(106, 30).expect("shell frame");
    let buffer = frame.to_ratatui_buffer().expect("shell buffer");
    state
        .hits
        .agents
        .clone()
        .into_iter()
        .map(|(rect, pane_id)| {
            let cells = (rect.y..rect.bottom())
                .flat_map(|y| (rect.x..rect.right()).map(move |x| (x, y)))
                .map(|position| &buffer[position]);
            let text = cells.clone().map(|cell| cell.symbol()).collect::<String>();
            let glyph_color = cells
                .into_iter()
                .find(|cell| cell.symbol() == "◌")
                .map(|cell| cell.fg);
            (pane_id, text, glyph_color)
        })
        .collect()
}

#[test]
fn snoozed_agent_row_shows_its_age_and_sinks_below_awake_agents() {
    let mut state = state_with_background_agent(AgentStatus::Idle);
    state.config.agent_panel_sort = crate::config::AgentPanelSortConfig::Priority;
    // State text is opt-in; the default rows show only the glyph.
    state.config.agents.rows = vec![vec![
        crate::config::AgentSidebarToken::StateIcon,
        crate::config::AgentSidebarToken::StateText,
    ]];
    let order = |rows: &[(String, String, Option<ratatui::style::Color>)]| {
        rows.iter()
            .map(|(pane_id, ..)| pane_id.clone())
            .collect::<Vec<_>>()
    };
    // Awake idle agents sort newest first; pane_2 changed state last.
    let awake = rendered_agent_rows(&mut state);
    assert_eq!(order(&awake), ["pane_2", "pane_1"]);
    assert!(awake.iter().all(|(_, text, _)| !text.contains("snoozed")));

    let three_hours_ago = crate::pane::unix_now_secs() - 3 * 3_600 - 60;
    deliver_snoozed(&mut state, &[("pane_2", three_hours_ago)]);

    let rows = rendered_agent_rows(&mut state);
    assert_eq!(order(&rows), ["pane_1", "pane_2"]);
    let (_, text, glyph_color) = &rows[1];
    assert!(text.contains("◌") && text.contains("snoozed 3h"), "{text}");
    assert_eq!(*glyph_color, Some(state.config.palette.mauve));
    assert!(!rows[0].1.contains("snoozed"), "{}", rows[0].1);
}

#[test]
fn snoozed_agent_row_shows_live_work_instead() {
    let mut state = state_with_background_agent(AgentStatus::Working);
    deliver_snoozed(&mut state, &[("pane_2", crate::pane::unix_now_secs())]);

    let rows = rendered_agent_rows(&mut state);
    let (_, text, glyph_color) = rows
        .iter()
        .find(|(pane_id, ..)| pane_id == "pane_2")
        .expect("pane_2 row");
    assert!(!text.contains("snoozed") && glyph_color.is_none(), "{text}");
}

#[test]
fn snoozed_label_counts_whole_hours_then_days() {
    let label = super::super::snoozed_label;
    let at = 1_000_000;
    assert_eq!(label(at, at + 59 * 60), "snoozed");
    assert_eq!(label(at, at + 3 * 3_600 + 5), "snoozed 3h");
    assert_eq!(label(at, at + 6 * 86_400 + 7_000), "snoozed 6d");
    assert_eq!(label(at, at - 10), "snoozed", "a clock behind the server");
}

/// Text of `rect` in `buffer`, and the color of its snoozed glyph if present.
fn text_and_snoozed_glyph(
    buffer: &ratatui::buffer::Buffer,
    rect: Rect,
) -> (String, Option<ratatui::style::Color>) {
    let cells = (rect.y..rect.bottom())
        .flat_map(|y| (rect.x..rect.right()).map(move |x| (x, y)))
        .map(|position| &buffer[position])
        .collect::<Vec<_>>();
    let text = cells.iter().map(|cell| cell.symbol()).collect::<String>();
    let glyph = cells
        .iter()
        .find(|cell| cell.symbol() == "◌")
        .map(|cell| cell.fg);
    (text, glyph)
}

fn navigator_row_for_pane_2(
    state: &mut ClientShellState,
) -> (String, Option<ratatui::style::Color>) {
    let frame = state.compose(106, 30).expect("navigator frame");
    let buffer = frame.to_ratatui_buffer().expect("navigator buffer");
    let rect = state
        .hits
        .navigator_rows
        .iter()
        .find_map(|(rect, target)| {
            matches!(target, ClientNavigatorTarget::Pane { pane_id, .. } if pane_id == "pane_2")
                .then_some(*rect)
        })
        .expect("pane_2 navigator row");
    text_and_snoozed_glyph(&buffer, rect)
}

/// The navigator shows agent status only for panes with a known agent kind.
fn state_with_background_claude(status: AgentStatus) -> ClientShellState {
    let mut state = state_with_background_agent(status);
    let mut snapshot = state.snapshot.as_deref().expect("snapshot").clone();
    for agent in &mut snapshot.agents {
        agent.agent = Some("claude".into());
    }
    state.set_snapshot(Box::new(snapshot));
    state
}

#[test]
fn navigator_marks_a_snoozed_agent_at_rest_only() {
    let mut state = state_with_background_claude(AgentStatus::Idle);
    state.open_navigator_overlay();
    let (awake, glyph) = navigator_row_for_pane_2(&mut state);
    assert!(!awake.contains("snoozed") && glyph.is_none(), "{awake}");

    deliver_snoozed(&mut state, &[("pane_2", crate::pane::unix_now_secs())]);
    let (snoozed, glyph) = navigator_row_for_pane_2(&mut state);
    assert!(snoozed.contains("snoozed"), "{snoozed}");
    assert_eq!(glyph, Some(state.config.palette.mauve));

    let mut state = state_with_background_claude(AgentStatus::Working);
    deliver_snoozed(&mut state, &[("pane_2", crate::pane::unix_now_secs())]);
    state.open_navigator_overlay();
    let (working, glyph) = navigator_row_for_pane_2(&mut state);
    assert!(
        working.contains("working") && !working.contains("snoozed") && glyph.is_none(),
        "{working}"
    );
}

#[test]
fn mobile_switcher_marks_a_snoozed_agent_with_its_age() {
    let mut state = state_with_background_agent(AgentStatus::Idle);
    deliver_snoozed(
        &mut state,
        &[("pane_2", crate::pane::unix_now_secs() - 3 * 3_600 - 60)],
    );
    state.compose(44, 20).expect("mobile header");
    let switch = state.hits.mobile_switch;
    state.handle_raw_events(vec![RawInputEvent::Mouse(crossterm::event::MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: switch.x,
        row: switch.y,
        modifiers: KeyModifiers::empty(),
    })]);
    let frame = state.compose(44, 20).expect("mobile switcher");
    let buffer = frame.to_ratatui_buffer().expect("mobile buffer");
    let row = |pane: &str| {
        let rect = state
            .hits
            .mobile_targets
            .iter()
            .find_map(|(rect, target)| {
                matches!(target, ClientMobileTarget::Agent { pane_id, .. } if pane_id == pane)
                    .then_some(*rect)
            })
            .expect("agent row");
        text_and_snoozed_glyph(&buffer, rect)
    };

    let (snoozed, glyph) = row("pane_2");
    assert!(snoozed.contains("snoozed 3h"), "{snoozed}");
    assert_eq!(glyph, Some(state.config.palette.mauve));
    let (awake, glyph) = row("pane_1");
    assert!(!awake.contains("snoozed") && glyph.is_none(), "{awake}");
}

fn menu_action(items: &[ClientContextMenuItem], action: ClientContextMenuAction) -> bool {
    items.iter().any(|item| item.action == action)
}

#[test]
fn agent_row_menu_snoozes_an_awake_agent_and_wakes_a_snoozed_one() {
    let mut awake = state_with_background_agent(AgentStatus::Idle);
    let items = right_click_agent_row(&mut awake, "pane_2");
    assert!(menu_action(&items, ClientContextMenuAction::Snooze));
    assert!(!menu_action(&items, ClientContextMenuAction::Wake));
    assert!(menu_action(&items, ClientContextMenuAction::MarkUnread));
    let index = items
        .iter()
        .position(|item| item.action == ClientContextMenuAction::Snooze)
        .unwrap();
    assert_eq!(items[index].label, "Snooze");
    awake.compose(106, 30).expect("pane context menu");
    let item = awake.hits.context_menu_rows[index].0;
    let outcome = awake.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: item.x + 1,
        row: item.y,
        modifiers: KeyModifiers::empty(),
    })]);
    let [ClientShellAction::Endpoint { request, .. }] = &outcome.actions[..] else {
        panic!("snooze should use the endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::PaneSnooze(target) if target.pane_id == "pane_2"
    ));

    let mut snoozed = state_with_background_agent(AgentStatus::Idle);
    deliver_snoozed(&mut snoozed, &[("pane_2", 1)]);
    let items = right_click_agent_row(&mut snoozed, "pane_2");
    assert!(menu_action(&items, ClientContextMenuAction::Wake));
    assert!(!menu_action(&items, ClientContextMenuAction::Snooze));
    assert!(
        !menu_action(&items, ClientContextMenuAction::MarkUnread),
        "a snoozed pane would not show as unread"
    );
    let index = items
        .iter()
        .position(|item| item.action == ClientContextMenuAction::Wake)
        .unwrap();
    snoozed.compose(106, 30).expect("pane context menu");
    let item = snoozed.hits.context_menu_rows[index].0;
    let outcome = snoozed.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: item.x + 1,
        row: item.y,
        modifiers: KeyModifiers::empty(),
    })]);
    let [ClientShellAction::Endpoint { request, .. }] = &outcome.actions[..] else {
        panic!("wake should use the endpoint API");
    };
    assert!(matches!(
        &request.method,
        crate::api::schema::Method::PaneWake(target) if target.pane_id == "pane_2"
    ));
}

#[test]
fn agent_row_menu_hides_snooze_when_it_cannot_apply() {
    let mut blocked = state_with_background_agent(AgentStatus::Blocked);
    let items = right_click_agent_row(&mut blocked, "pane_2");
    assert!(!menu_action(&items, ClientContextMenuAction::Snooze));

    let mut stock_server = state_with_background_agent(AgentStatus::Idle);
    stock_server.set_endpoint_methods(Some(vec!["pane.focus".into(), "pane.rename".into()]));
    deliver_snoozed(&mut stock_server, &[("pane_2", 1)]);
    let items = right_click_agent_row(&mut stock_server, "pane_2");
    assert!(!menu_action(&items, ClientContextMenuAction::Snooze));
    assert!(!menu_action(&items, ClientContextMenuAction::Wake));
}

#[test]
fn pane_border_unread_marker_matches_the_sidebar_done_indicator() {
    let palette = crate::app::state::Palette::catppuccin();
    for style in [
        crate::config::StatusIndicatorStyle::Dots,
        crate::config::StatusIndicatorStyle::Symbols,
    ] {
        let (glyph, marker_style) = crate::ui::unread_marker(style, &palette);
        assert_eq!(glyph, super::super::status_icon(AgentStatus::Done, style));
        assert_eq!(
            marker_style.fg,
            Some(super::super::status_color(AgentStatus::Done, &palette))
        );
    }
}
