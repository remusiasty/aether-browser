use crate::browser::{ClosedTabSnapshot, Tab, TabGroup};
use uuid::Uuid;

/// Reorder tabs while preserving the invariant that pinned tabs precede unpinned tabs.
pub fn reorder_tab(tabs: &mut Vec<Tab>, from_idx: usize, to_idx: usize) -> bool {
    if from_idx >= tabs.len() || to_idx >= tabs.len() || from_idx == to_idx {
        return false;
    }
    let moving_pinned = tabs[from_idx].pinned;
    let target_pinned = tabs[to_idx].pinned;
    if moving_pinned != target_pinned {
        return false;
    }
    let tab = tabs.remove(from_idx);
    tabs.insert(to_idx, tab);
    true
}

/// Move a tab (either already pinned or dragged from the regular list) onto the left or right side
/// of a target pinned tab, preserving pinned zone placement and recording `pinned_url`.
pub fn move_tab_to_pinned_slot(
    tabs: &mut Vec<Tab>,
    dragged_id: &str,
    target_id: &str,
    after: bool,
) -> bool {
    if dragged_id == target_id {
        return false;
    }
    let Some(from_idx) = tabs.iter().position(|t| t.id == dragged_id) else {
        return false;
    };
    let Some(to_idx) = tabs.iter().position(|t| t.id == target_id) else {
        return false;
    };
    if !tabs[to_idx].pinned {
        return false;
    }
    if !tabs[from_idx].pinned {
        let ws = tabs[from_idx].workspace_id.as_str();
        let pinned_in_ws = tabs
            .iter()
            .filter(|t| t.pinned && t.workspace_id == ws)
            .count();
        if pinned_in_ws >= MAX_PINNED_TABS {
            return false;
        }
    }

    let mut tab = tabs.remove(from_idx);
    if !tab.pinned {
        tab.pinned = true;
        tab.group_id = None;
        if tab.pinned_url.is_none() {
            tab.pinned_url = Some(tab.url.clone());
        }
    }
    let Some(new_target_idx) = tabs.iter().position(|t| t.id == target_id) else {
        tabs.insert(from_idx.min(tabs.len()), tab);
        return false;
    };
    let insert_idx = (if after {
        new_target_idx + 1
    } else {
        new_target_idx
    })
    .min(tabs.len());
    tabs.insert(insert_idx, tab);
    true
}

/// Maximum number of pinned icon tiles allowed per workspace (4x3 grid = 12).
pub const MAX_PINNED_TABS: usize = 12;

/// Toggle a tab's pinned status and relocate it cleanly into the pinned or unpinned zone.
pub fn toggle_pin_tab(tabs: &mut Vec<Tab>, tab_id: &str) -> Option<usize> {
    let idx = tabs.iter().position(|t| t.id == tab_id)?;
    if !tabs[idx].pinned {
        let ws = tabs[idx].workspace_id.as_str();
        let pinned_in_ws = tabs
            .iter()
            .filter(|t| t.pinned && t.workspace_id == ws)
            .count();
        if pinned_in_ws >= MAX_PINNED_TABS {
            return None;
        }
    }
    let mut tab = tabs.remove(idx);
    tab.pinned = !tab.pinned;
    if tab.pinned {
        if tab.pinned_url.is_none() {
            tab.pinned_url = Some(tab.url.clone());
        }
    } else {
        tab.pinned_url = None;
    }
    let pinned_end = tabs.iter().take_while(|t| t.pinned).count();
    tabs.insert(pinned_end, tab);
    Some(pinned_end)
}

/// Duplicate an existing tab right after the original (or end of pinned zone if pinned).
pub fn duplicate_tab(tabs: &mut Vec<Tab>, source_id: &str) -> Option<(usize, Tab)> {
    let idx = tabs.iter().position(|t| t.id == source_id)?;
    let source = &tabs[idx];
    let mut clone = Tab::new(
        format!("tab-{}", Uuid::new_v4()),
        source.url.clone(),
        source.private_mode,
    );
    clone.title = source.title.clone();
    clone.pinned = source.pinned;
    clone.pinned_url = source.pinned_url.clone();
    clone.group_id = source.group_id.clone();
    clone.workspace_id = source.workspace_id.clone();
    clone.container_id = source.container_id;
    let insert_idx = idx + 1;
    tabs.insert(insert_idx, clone.clone());
    Some((insert_idx, clone))
}

/// Create a new group and assign an optional initial tab to it.
pub fn create_tab_group(
    groups: &mut Vec<TabGroup>,
    tabs: &mut [Tab],
    title: String,
    color_hex: String,
    workspace_id: String,
    initial_tab_id: Option<&str>,
) -> TabGroup {
    let group = TabGroup {
        id: format!("grp-{}", Uuid::new_v4()),
        title,
        color_hex,
        collapsed: false,
        workspace_id,
    };
    if let Some(tab_id) = initial_tab_id
        && let Some(tab) = tabs.iter_mut().find(|t| t.id == tab_id)
    {
        tab.pinned = false;
        tab.workspace_id = group.workspace_id.clone();
        tab.group_id = Some(group.id.clone());
    }
    groups.push(group.clone());
    prune_empty_groups(groups, tabs);
    group
}

/// Remove tab groups that no longer contain any unpinned tabs in their workspace.
pub fn prune_empty_groups(groups: &mut Vec<TabGroup>, tabs: &[Tab]) {
    groups.retain(|g| {
        tabs.iter().any(|t| {
            !t.pinned
                && t.workspace_id == g.workspace_id
                && t.group_id.as_deref() == Some(g.id.as_str())
        })
    });
}

/// Drag-and-drop grouping: either place `dragged_id` into `target_id`'s existing group
/// or create a fresh group containing both tabs. Pinned tabs never merge into folders.
pub fn group_tabs_via_drop(
    groups: &mut Vec<TabGroup>,
    tabs: &mut [Tab],
    dragged_id: &str,
    target_id: &str,
) -> Option<String> {
    if dragged_id == target_id {
        return None;
    }
    let is_either_pinned = tabs
        .iter()
        .any(|t| (t.id == dragged_id || t.id == target_id) && t.pinned);
    if is_either_pinned {
        return None;
    }
    let target_group_id = tabs
        .iter()
        .find(|t| t.id == target_id)
        .and_then(|t| t.group_id.clone());
    let ws_id = tabs
        .iter()
        .find(|t| t.id == target_id)
        .map(|t| t.workspace_id.clone())
        .unwrap_or_else(|| "default".to_owned());

    let group_id = if let Some(existing) = target_group_id {
        existing
    } else {
        let count = groups.iter().filter(|g| g.workspace_id == ws_id).count() + 1;
        let palette = ["#60A5FA", "#A78BFA", "#34D399", "#FBBF24", "#F472B6"];
        let color = palette[(count - 1) % palette.len()].to_owned();
        let new_group = create_tab_group(
            groups,
            tabs,
            format!("Group {count}"),
            color,
            ws_id,
            Some(target_id),
        );
        new_group.id
    };

    if let Some(dragged) = tabs.iter_mut().find(|t| t.id == dragged_id) {
        dragged.group_id = Some(group_id.clone());
        prune_empty_groups(groups, tabs);
        return Some(group_id);
    }
    None
}

/// Close a tab, push non-private tabs onto the restore stack, and return the next active index
/// (defaulting to the most recently used tab in the same workspace when closing the active tab).
pub fn close_tab(
    tabs: &mut Vec<Tab>,
    closed_stack: &mut Vec<ClosedTabSnapshot>,
    active_index: usize,
    target_id: &str,
) -> Option<(Tab, usize)> {
    let idx = tabs.iter().position(|t| t.id == target_id)?;
    let removed = tabs.remove(idx);
    if !removed.private_mode {
        closed_stack.push(ClosedTabSnapshot::from_tab(&removed, idx));
        if closed_stack.len() > 30 {
            closed_stack.remove(0);
        }
    }
    let next_active = if tabs.is_empty() {
        0
    } else if idx == active_index {
        // Prefer unpinned tabs in the same workspace ordered by MRU so closing a normal tab
        // never jumps unexpectedly onto a pinned app tab when regular tabs remain.
        tabs.iter()
            .enumerate()
            .filter(|(_, t)| t.workspace_id == removed.workspace_id && !t.pinned)
            .max_by_key(|(_, t)| t.last_active_at)
            .or_else(|| {
                tabs.iter()
                    .enumerate()
                    .filter(|(_, t)| !t.pinned)
                    .max_by_key(|(_, t)| t.last_active_at)
            })
            .or_else(|| {
                tabs.iter()
                    .enumerate()
                    .filter(|(_, t)| t.workspace_id == removed.workspace_id)
                    .max_by_key(|(_, t)| t.last_active_at)
            })
            .or_else(|| {
                tabs.iter()
                    .enumerate()
                    .max_by_key(|(_, t)| t.last_active_at)
            })
            .map(|(i, _)| i)
            .unwrap_or(0)
    } else if active_index >= tabs.len() {
        tabs.len() - 1
    } else if idx < active_index {
        active_index - 1
    } else {
        active_index
    };
    Some((removed, next_active))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_tab(id: &str, pinned: bool) -> Tab {
        let mut t = Tab::new(id.to_owned(), format!("https://{id}.example/"), false);
        t.pinned = pinned;
        t
    }

    #[test]
    fn maintains_pinned_invariant_and_restores_closed_tabs() {
        let now = std::time::Instant::now();
        let mut a = mk_tab("a", false);
        let mut b = mk_tab("b", false);
        let mut c = mk_tab("c", false);
        c.last_active_at = now - std::time::Duration::from_secs(30);
        a.last_active_at = now - std::time::Duration::from_secs(10);
        b.last_active_at = now;
        let mut tabs = vec![a, b, c];
        let new_idx = toggle_pin_tab(&mut tabs, "c");
        assert_eq!(new_idx, Some(0));
        assert_eq!(tabs[0].id, "c");
        assert!(tabs[0].pinned);

        // Cannot drag unpinned tab into pinned slot
        assert!(!reorder_tab(&mut tabs, 2, 0));
        // Can reorder within unpinned zone
        assert!(reorder_tab(&mut tabs, 2, 1));
        assert_eq!(tabs[1].id, "b");
        assert_eq!(tabs[2].id, "a");

        let mut closed = Vec::new();
        let Some((removed, next_active)) = close_tab(&mut tabs, &mut closed, 1, "b") else {
            panic!("expected tab b to close");
        };
        assert_eq!(removed.id, "b");
        assert_eq!(next_active, 1);
        assert_eq!(closed.len(), 1);

        let mut groups = Vec::new();
        let grp = create_tab_group(
            &mut groups,
            &mut tabs,
            "Work".to_owned(),
            "#60A5FA".to_owned(),
            "default".to_owned(),
            Some("a"),
        );
        assert_eq!(groups.len(), 1);
        let _ = close_tab(&mut tabs, &mut closed, 0, &grp.id);
        let _ = close_tab(&mut tabs, &mut closed, 0, "a");
        prune_empty_groups(&mut groups, &tabs);
        assert!(groups.is_empty());

        // Pinning the last tab in a group must also prune that empty group cleanly.
        let mut t_grouped = Tab::new("g1".to_owned(), "https://example.org".to_owned(), false);
        t_grouped.group_id = Some("grp-pin".to_owned());
        let mut pin_tabs = vec![t_grouped];
        let mut pin_groups = vec![TabGroup {
            id: "grp-pin".to_owned(),
            title: "Work".to_owned(),
            color_hex: "#60A5FA".to_owned(),
            collapsed: false,
            workspace_id: "default".to_owned(),
        }];
        let _ = toggle_pin_tab(&mut pin_tabs, "g1");
        prune_empty_groups(&mut pin_groups, &pin_tabs);
        assert!(
            pin_groups.is_empty(),
            "Pinning last tab of a group must prune the empty group"
        );

        // Dragging the last tab out of one group into another must also delete the emptied group.
        let mut drag_tabs = vec![
            Tab::new("d1".to_owned(), "https://a.example".to_owned(), false),
            Tab::new("d2".to_owned(), "https://b.example".to_owned(), false),
        ];
        drag_tabs[0].group_id = Some("grp-old".to_owned());
        let mut drag_groups = vec![TabGroup {
            id: "grp-old".to_owned(),
            title: "Old".to_owned(),
            color_hex: "#60A5FA".to_owned(),
            collapsed: false,
            workspace_id: "default".to_owned(),
        }];
        let new_gid = group_tabs_via_drop(&mut drag_groups, &mut drag_tabs, "d1", "d2");
        assert!(
            new_gid.is_some(),
            "drop onto ungrouped tab creates a fresh group"
        );
        assert!(
            !drag_groups.iter().any(|g| g.id == "grp-old"),
            "Empty source group must be deleted after moving its only tab"
        );
        assert_eq!(drag_groups.len(), 1);
        assert_eq!(Some(drag_groups[0].id.as_str()), new_gid.as_deref());
    }

    #[test]
    fn reorders_pinned_tabs_within_pinned_zone_and_tracks_pinned_url() {
        let mut tabs = vec![mk_tab("a", false), mk_tab("b", false), mk_tab("c", false)];
        let _ = toggle_pin_tab(&mut tabs, "a");
        let _ = toggle_pin_tab(&mut tabs, "b");
        assert!(tabs[0].pinned && tabs[1].pinned);
        assert_eq!(tabs[0].pinned_url.as_deref(), Some("https://a.example/"));
        assert_eq!(tabs[1].pinned_url.as_deref(), Some("https://b.example/"));

        // Pinned tabs can reorder among themselves.
        assert!(reorder_tab(&mut tabs, 0, 1));
        assert_eq!(tabs[0].id, "b");
        assert_eq!(tabs[1].id, "a");

        // Unpinned tab cannot drop into pinned zone, nor pinned tab into unpinned zone.
        assert!(!reorder_tab(&mut tabs, 2, 0));
        assert!(!reorder_tab(&mut tabs, 0, 2));
    }

    #[test]
    fn closing_active_tab_selects_most_recently_used_tab_in_workspace() -> Result<(), &'static str>
    {
        let now = std::time::Instant::now();
        let mut pin = mk_tab("pin", true);
        // Even if pinned tab was activated most recently, closing an unpinned tab avoids pinned.
        pin.last_active_at = now + std::time::Duration::from_secs(10);
        let mut a = mk_tab("a", false);
        a.last_active_at = now - std::time::Duration::from_secs(30);
        let mut b = mk_tab("b", false);
        b.last_active_at = now - std::time::Duration::from_secs(5);
        let mut c = mk_tab("c", false);
        c.last_active_at = now;
        let mut d = mk_tab("d", false);
        d.last_active_at = now - std::time::Duration::from_secs(20);
        let mut tabs = vec![pin, a, b, c, d];
        let mut closed = Vec::new();
        // Active is 'c' (idx 3); closing 'c' must jump back to unpinned 'b' (idx 2, MRU), not 'pin' or 'd'.
        let (_, next_active) = close_tab(&mut tabs, &mut closed, 3, "c").ok_or("closes c")?;
        assert_eq!(tabs[next_active].id, "b");
        Ok(())
    }

    #[test]
    fn moves_tabs_into_left_and_right_pinned_slots_and_blocks_pinned_grouping() {
        let mut tabs = vec![mk_tab("a", false), mk_tab("b", false), mk_tab("c", false)];
        let _ = toggle_pin_tab(&mut tabs, "a");
        let _ = toggle_pin_tab(&mut tabs, "b");
        assert_eq!(tabs[0].id, "a");
        assert_eq!(tabs[1].id, "b");

        // Dragging "a" to the right side of "b" swaps [a, b] -> [b, a].
        assert!(move_tab_to_pinned_slot(&mut tabs, "a", "b", true));
        assert_eq!(tabs[0].id, "b");
        assert_eq!(tabs[1].id, "a");

        // Dragging unpinned "c" to the left side of "a" pins "c" right before "a" -> [b, c, a].
        assert!(move_tab_to_pinned_slot(&mut tabs, "c", "a", false));
        assert!(tabs[1].pinned);
        assert_eq!(tabs[1].id, "c");
        assert_eq!(tabs[1].pinned_url.as_deref(), Some("https://c.example/"));
        assert_eq!(
            tabs.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            vec!["b", "c", "a"]
        );

        // Pinned tabs must NEVER merge into folder groups on drop.
        let mut groups = Vec::new();
        assert!(group_tabs_via_drop(&mut groups, &mut tabs, "a", "b").is_none());
        assert!(groups.is_empty());
    }
}
