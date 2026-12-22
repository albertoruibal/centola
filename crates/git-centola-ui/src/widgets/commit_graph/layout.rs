use super::*;

pub(super) struct NodeSpec {
    id: String,
    commit_index: Option<usize>,
    parents: Vec<String>,
    kind: GraphNodeKind,
    is_merge: bool,
    label: String,
    author: Option<String>,
    refs: Vec<String>,
}

impl NodeSpec {
    fn commit(commit: &Commit, commit_index: usize) -> Self {
        Self {
            id: commit.id.clone(),
            commit_index: Some(commit_index),
            parents: commit.parents.clone(),
            kind: GraphNodeKind::Commit,
            is_merge: commit.parents.len() > 1,
            label: commit.summary.clone(),
            author: Some(commit.author_name.clone()),
            refs: commit.refs.clone(),
        }
    }

    fn operation(operation: OperationKind) -> Self {
        Self {
            id: format!("operation:{operation:?}"),
            commit_index: None,
            parents: Vec::new(),
            kind: GraphNodeKind::Operation,
            is_merge: false,
            label: format!("{operation:?} in progress"),
            author: None,
            refs: Vec::new(),
        }
    }

    fn conflict(count: usize, anchor: Option<&str>) -> Self {
        Self {
            id: "conflict".to_owned(),
            commit_index: None,
            parents: anchor.map(|id| vec![id.to_owned()]).unwrap_or_default(),
            kind: GraphNodeKind::Conflict,
            is_merge: false,
            label: format!(
                "{count} merge conflict{}",
                if count == 1 { "" } else { "s" }
            ),
            author: None,
            refs: Vec::new(),
        }
    }

    fn pending_changes(count: usize, anchor: Option<&str>) -> Self {
        Self {
            id: "pending-changes".to_owned(),
            commit_index: None,
            parents: anchor.map(|id| vec![id.to_owned()]).unwrap_or_default(),
            kind: GraphNodeKind::PendingChanges,
            is_merge: false,
            label: format!(
                "{count} pending change{}",
                if count == 1 { "" } else { "s" }
            ),
            author: None,
            refs: Vec::new(),
        }
    }

    fn stash(stash: &StashEntry) -> Self {
        Self {
            id: format!("stash:{}", stash.selector),
            commit_index: None,
            parents: if stash.base.is_empty() {
                Vec::new()
            } else {
                vec![stash.base.clone()]
            },
            kind: GraphNodeKind::Stash,
            is_merge: false,
            label: format!("{}  {}", stash.selector, stash.message),
            author: None,
            refs: Vec::new(),
        }
    }
}

impl GraphLayout {
    #[cfg(test)]
    pub fn from_commits(commits: &[Commit]) -> Self {
        Self::from_view(commits, None, &[], 0, None, 0)
    }

    pub fn from_view(
        commits: &[Commit],
        operation: Option<OperationKind>,
        stashes: &[StashEntry],
        conflict_count: usize,
        conflict_anchor: Option<&str>,
        pending_changes: usize,
    ) -> Self {
        let displayed: HashMap<&str, ()> = commits
            .iter()
            .map(|commit| (commit.id.as_str(), ()))
            .collect();
        let mut anchored: HashMap<&str, Vec<&StashEntry>> = HashMap::new();
        for stash in stashes {
            if displayed.contains_key(stash.base.as_str()) {
                anchored.entry(stash.base.as_str()).or_default().push(stash);
            }
        }

        let mut nodes = Vec::with_capacity(commits.len() + stashes.len() + 3);
        if let Some(operation) = operation {
            nodes.push(NodeSpec::operation(operation));
        }
        if pending_changes > 0 {
            nodes.push(NodeSpec::pending_changes(pending_changes, conflict_anchor));
        }
        if conflict_count > 0 {
            nodes.push(NodeSpec::conflict(conflict_count, conflict_anchor));
        }
        for (index, commit) in commits.iter().enumerate() {
            if let Some(stashes) = anchored.remove(commit.id.as_str()) {
                nodes.extend(stashes.into_iter().map(NodeSpec::stash));
            }
            nodes.push(NodeSpec::commit(commit, index));
        }

        let mut layout = Self::layout_nodes(&nodes);
        layout.lane_count = layout.lane_count.max(1);
        layout
    }

    fn layout_nodes(nodes: &[NodeSpec]) -> Self {
        let mut lanes: Vec<Option<String>> = Vec::new();
        let mut rows = Vec::with_capacity(nodes.len());
        let mut lane_count = 0;

        for node in nodes {
            let lane = if let Some(lane) = lanes
                .iter()
                .position(|expected| expected.as_deref() == Some(node.id.as_str()))
            {
                lane
            } else {
                let lane = lanes
                    .iter()
                    .position(Option::is_none)
                    .unwrap_or(lanes.len());
                if lane == lanes.len() {
                    lanes.push(None);
                }
                lane
            };

            let lanes_above = lanes.clone();
            lanes[lane] = None;

            let mut parents: Vec<usize> = Vec::with_capacity(node.parents.len());
            for (index, parent) in node.parents.iter().enumerate() {
                if parents
                    .iter()
                    .any(|parent_lane| lanes[*parent_lane].as_deref() == Some(parent.as_str()))
                {
                    continue;
                }

                let parent_lane = if let Some(existing) = lanes
                    .iter()
                    .position(|expected| expected.as_deref() == Some(parent.as_str()))
                {
                    existing
                } else if index == 0 {
                    lane
                } else {
                    let free = lanes
                        .iter()
                        .position(Option::is_none)
                        .unwrap_or(lanes.len());
                    if free == lanes.len() {
                        lanes.push(None);
                    }
                    free
                };

                if lanes[parent_lane].is_none() {
                    lanes[parent_lane] = Some(parent.clone());
                }
                parents.push(parent_lane);
            }

            while lanes.last().is_some_and(Option::is_none) {
                lanes.pop();
            }

            lane_count = lane_count
                .max(lanes_above.len())
                .max(lanes.len())
                .max(lane + 1)
                .max(parents.iter().map(|lane| lane + 1).max().unwrap_or(0));

            rows.push(GraphRow {
                commit_id: node.id.clone(),
                commit_index: node.commit_index,
                lane,
                lanes_above,
                lanes_below: lanes.clone(),
                parents,
                kind: node.kind,
                is_merge: node.is_merge,
                label: node.label.clone(),
                author: node.author.clone(),
                refs: node.refs.clone(),
            });
        }

        Self {
            rows,
            lane_count,
            ref_width: None,
        }
    }
}
