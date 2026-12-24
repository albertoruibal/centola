use std::ops::Range;
use std::path::PathBuf;

use git_centola_types::{BlameLine, FileContents};

use crate::status::StatusMessage;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EditorKey(pub u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorSource {
    Worktree,
    Commit { id: String, short_id: String },
}

impl EditorSource {
    pub fn hash(&self) -> Option<&str> {
        match self {
            EditorSource::Worktree => None,
            EditorSource::Commit { id, .. } => Some(id),
        }
    }
}

#[derive(Debug, Clone)]
pub struct EditorTab {
    pub key: EditorKey,
    pub repo: git_centola_types::RepoId,
    pub repo_path: PathBuf,
    pub path: String,
    pub source: EditorSource,
    pub original: String,
    pub content: String,
    pub binary: bool,
    pub loaded: bool,
    pub loading: bool,
    pub blocker: String,
    pub warning: String,
    pub status: StatusMessage,
    pub search_open: bool,
    pub replace_open: bool,
    pub query: String,
    pub replacement: String,
    pub case_sensitive: bool,
    pub current_match: Option<usize>,
    pub show_blame: bool,
    pub blame: Vec<BlameLine>,
    pub blame_loading: bool,
    pub blame_error: String,
    pub scroll_to_line: Option<u32>,
    pub focus_search: bool,
}

impl EditorTab {
    pub fn dirty(&self) -> bool {
        self.loaded && self.content != self.original
    }

    pub fn matches(&self) -> Vec<Range<usize>> {
        find_matches(&self.content, &self.query, self.case_sensitive)
    }

    pub fn current_match_range(&self, matches: &[Range<usize>]) -> Option<Range<usize>> {
        let index = self.current_match?;
        matches.get(index).cloned()
    }

    pub fn line_for_byte(&self, offset: usize) -> u32 {
        let offset = offset.min(self.content.len());
        self.content.as_bytes()[..offset]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count() as u32
            + 1
    }

    pub fn select_match(&mut self, matches: &[Range<usize>], index: Option<usize>) {
        self.current_match = index.filter(|index| *index < matches.len());
        if let Some(range) = self.current_match_range(matches) {
            self.scroll_to_line = Some(self.line_for_byte(range.start));
        }
    }

    pub fn find_next(&mut self, forward: bool) {
        let matches = self.matches();
        if matches.is_empty() {
            self.current_match = None;
            return;
        }
        let next = match (self.current_match, forward) {
            (None, true) => 0,
            (None, false) => matches.len() - 1,
            (Some(index), true) => (index + 1) % matches.len(),
            (Some(index), false) => {
                if index == 0 {
                    matches.len() - 1
                } else {
                    index - 1
                }
            }
        };
        self.select_match(&matches, Some(next));
    }

    pub fn replace_current(&mut self) {
        let matches = self.matches();
        let Some(range) = self.current_match_range(&matches) else {
            return;
        };
        let replacement = self.replacement.clone();
        let start = range.start;
        self.content.replace_range(range, &replacement);
        let matches = self.matches();
        let index = matches
            .iter()
            .position(|candidate| candidate.start >= start)
            .or_else(|| (!matches.is_empty()).then_some(matches.len() - 1));
        self.select_match(&matches, index);
    }

    pub fn replace_all(&mut self) {
        let matches = self.matches();
        if matches.is_empty() {
            return;
        }
        let replacement = self.replacement.clone();
        let mut result = String::with_capacity(self.content.len());
        let mut cursor = 0;
        for range in &matches {
            result.push_str(&self.content[cursor..range.start]);
            result.push_str(&replacement);
            cursor = range.end;
        }
        result.push_str(&self.content[cursor..]);
        self.content = result;
        self.current_match = None;
        self.scroll_to_line = None;
    }
}

#[derive(Default)]
pub struct EditorState {
    pub tabs: Vec<EditorTab>,
    pub active: Option<usize>,
    next_key: u64,
}

impl EditorState {
    pub fn alloc_key(&mut self) -> EditorKey {
        let key = EditorKey(self.next_key);
        self.next_key += 1;
        key
    }

    pub fn index_of_key(&self, key: EditorKey) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.key == key)
    }

    pub fn tab(&self, key: EditorKey) -> Option<&EditorTab> {
        self.index_of_key(key)
            .and_then(|index| self.tabs.get(index))
    }

    pub fn tab_mut(&mut self, key: EditorKey) -> Option<&mut EditorTab> {
        self.index_of_key(key)
            .and_then(|index| self.tabs.get_mut(index))
    }

    pub fn active_tab(&self) -> Option<&EditorTab> {
        self.active.and_then(|index| self.tabs.get(index))
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut EditorTab> {
        self.active.and_then(|index| self.tabs.get_mut(index))
    }

    pub fn open(
        &mut self,
        key: EditorKey,
        repo: git_centola_types::RepoId,
        repo_path: PathBuf,
        path: String,
        source: EditorSource,
    ) -> EditorKey {
        if let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.repo_path == repo_path && tab.path == path && tab.source == source)
        {
            self.active = Some(index);
            return self.tabs[index].key;
        }
        self.tabs.push(EditorTab {
            key,
            repo,
            repo_path,
            path,
            source,
            original: String::new(),
            content: String::new(),
            binary: false,
            loaded: false,
            loading: true,
            blocker: String::new(),
            warning: String::new(),
            status: StatusMessage::default(),
            search_open: false,
            replace_open: false,
            query: String::new(),
            replacement: String::new(),
            case_sensitive: false,
            current_match: None,
            show_blame: false,
            blame: Vec::new(),
            blame_loading: false,
            blame_error: String::new(),
            scroll_to_line: None,
            focus_search: false,
        });
        self.active = Some(self.tabs.len() - 1);
        key
    }

    pub fn focus(&mut self, key: EditorKey) {
        if let Some(index) = self.index_of_key(key) {
            self.active = Some(index);
        }
    }

    pub fn move_tab_to(&mut self, key: EditorKey, target_position: usize) -> bool {
        let Some(from) = self.index_of_key(key) else {
            return false;
        };
        let target = target_position.min(self.tabs.len().saturating_sub(1));
        if from == target {
            return false;
        }
        let active_key = self.active_tab().map(|tab| tab.key);
        let tab = self.tabs.remove(from);
        self.tabs.insert(target, tab);
        if let Some(active_key) = active_key {
            self.active = self.index_of_key(active_key);
        }
        true
    }

    pub fn close(&mut self, key: EditorKey) {
        let Some(index) = self.index_of_key(key) else {
            return;
        };
        self.tabs.remove(index);
        if self.tabs.is_empty() {
            self.active = None;
        } else if let Some(active) = self.active {
            if active > index {
                self.active = Some(active - 1);
            } else if active >= self.tabs.len() {
                self.active = Some(self.tabs.len() - 1);
            }
        }
    }

    pub fn load_commit(
        &mut self,
        key: EditorKey,
        id: &str,
        path: &str,
        content: Option<String>,
        blocker: Option<String>,
        warning: Option<String>,
    ) {
        let Some(tab) = self.tab_mut(key) else {
            return;
        };
        if tab.path != path {
            return;
        }
        if let EditorSource::Commit { id: current, .. } = &mut tab.source
            && current != id
        {
            return;
        }
        tab.loading = false;
        tab.blocker = blocker.unwrap_or_default();
        tab.warning = warning.unwrap_or_default();
        tab.binary = false;
        tab.status.clear();
        if let Some(content) = content {
            tab.original = content.clone();
            tab.content = content;
            tab.loaded = true;
        } else {
            tab.loaded = false;
            if tab.blocker.is_empty() {
                tab.status.set_error("The file content is unavailable.");
            }
        }
        tab.blame_stale();
    }

    pub fn load_worktree(&mut self, key: EditorKey, contents: &FileContents) {
        let Some(tab) = self.tab_mut(key) else {
            return;
        };
        if tab.path != contents.path || tab.source != EditorSource::Worktree {
            return;
        }
        tab.loading = false;
        tab.blocker.clear();
        tab.warning.clear();
        tab.binary = contents.binary;
        tab.status.clear();
        if contents.binary {
            tab.loaded = false;
            tab.status.clear();
        } else if let Some(content) = &contents.modified {
            tab.original = content.clone();
            tab.content = content.clone();
            tab.loaded = true;
        } else {
            tab.loaded = false;
            tab.status
                .set_error("The file is not present in the worktree.");
        }
        tab.blame_stale();
    }

    pub fn fail(&mut self, key: EditorKey, message: impl Into<String>) {
        let Some(tab) = self.tab_mut(key) else {
            return;
        };
        let message = message.into();
        tab.loading = false;
        tab.blame_loading = false;
        tab.status.set_error(message);
    }

    pub fn saved(&mut self, key: EditorKey) {
        let Some(tab) = self.tab_mut(key) else {
            return;
        };
        tab.original = tab.content.clone();
        tab.status.set_info("Saved");
        tab.blame_stale();
    }

    pub fn saved_commit(&mut self, key: EditorKey, new_id: &str) {
        let Some(tab) = self.tab_mut(key) else {
            return;
        };
        tab.original = tab.content.clone();
        if let EditorSource::Commit { id, short_id } = &mut tab.source {
            *id = new_id.to_owned();
            *short_id = short_id_for(new_id);
        }
        tab.status.set_info("Saved");
        tab.blame_stale();
    }

    pub fn set_blame(&mut self, key: EditorKey, lines: Vec<BlameLine>) {
        let Some(tab) = self.tab_mut(key) else {
            return;
        };
        tab.blame = lines;
        tab.blame_loading = false;
        tab.blame_error.clear();
    }

    pub fn fail_blame(&mut self, key: EditorKey, message: impl Into<String>) {
        let Some(tab) = self.tab_mut(key) else {
            return;
        };
        tab.blame_loading = false;
        tab.blame.clear();
        tab.blame_error = message.into();
    }
}

impl EditorTab {
    fn blame_stale(&mut self) {
        if !self.show_blame {
            return;
        }
        if self.dirty() {
            self.blame_error = "Save the file to refresh blame for the modified buffer.".to_owned();
        } else if self.blame_error.starts_with("Save the file") {
            self.blame_error.clear();
        }
    }
}

pub fn short_id_for(id: &str) -> String {
    id.chars().take(8).collect()
}

pub fn find_matches(content: &str, query: &str, case_sensitive: bool) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    if case_sensitive {
        content
            .match_indices(query)
            .map(|(start, found)| start..start + found.len())
            .collect()
    } else {
        let haystack = content.to_ascii_lowercase();
        let needle = query.to_ascii_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        haystack
            .match_indices(&needle)
            .map(|(start, found)| start..start + found.len())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(content: &str) -> EditorTab {
        EditorTab {
            key: EditorKey(0),
            repo: git_centola_types::RepoId(1),
            repo_path: PathBuf::from("/tmp/repo"),
            path: "src/main.rs".to_owned(),
            source: EditorSource::Worktree,
            original: content.to_owned(),
            content: content.to_owned(),
            binary: false,
            loaded: true,
            loading: false,
            blocker: String::new(),
            warning: String::new(),
            status: StatusMessage::default(),
            search_open: true,
            replace_open: true,
            query: String::new(),
            replacement: String::new(),
            case_sensitive: true,
            current_match: None,
            show_blame: false,
            blame: Vec::new(),
            blame_loading: false,
            blame_error: String::new(),
            scroll_to_line: None,
            focus_search: false,
        }
    }

    #[test]
    fn finds_matches_case_insensitively() {
        let matches = find_matches("Foo foo FOO", "foo", false);
        assert_eq!(matches, vec![0..3, 4..7, 8..11]);
        let matches = find_matches("Foo foo FOO", "foo", true);
        assert_eq!(matches, vec![4..7]);
        assert!(find_matches("abc", "", false).is_empty());
    }

    #[test]
    fn navigating_and_replacing_matches_marks_dirty() {
        let mut tab = tab("one two one");
        tab.query = "one".to_owned();
        tab.find_next(true);
        assert_eq!(tab.current_match, Some(0));
        assert_eq!(tab.scroll_to_line, Some(1));
        tab.find_next(true);
        assert_eq!(tab.current_match, Some(1));

        tab.replacement = "three".to_owned();
        tab.replace_current();
        assert_eq!(tab.content, "one two three");
        assert!(tab.dirty());

        tab.replace_all();
        assert_eq!(tab.content, "three two three");
        assert_eq!(tab.current_match, None);
    }

    #[test]
    fn worktree_and_commit_tabs_keep_separate_state() {
        let mut editor = EditorState::default();
        let first = editor.alloc_key();
        editor.open(
            first,
            git_centola_types::RepoId(1),
            PathBuf::from("/tmp/repo"),
            "a.rs".to_owned(),
            EditorSource::Worktree,
        );
        let second = editor.alloc_key();
        editor.open(
            second,
            git_centola_types::RepoId(1),
            PathBuf::from("/tmp/repo"),
            "a.rs".to_owned(),
            EditorSource::Commit {
                id: "abc".to_owned(),
                short_id: "abc".to_owned(),
            },
        );
        assert_eq!(editor.tabs.len(), 2);
        let same = editor.open(
            EditorKey(99),
            git_centola_types::RepoId(1),
            PathBuf::from("/tmp/repo"),
            "a.rs".to_owned(),
            EditorSource::Worktree,
        );
        assert_eq!(same, first);
        assert_eq!(editor.tabs.len(), 2);
        editor.close(first);
        assert_eq!(editor.tabs.len(), 1);
        assert_eq!(editor.active, Some(0));
    }
}
