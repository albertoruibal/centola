use super::*;

impl CentolaApp {
    pub(in crate::app) fn open_commit(&mut self) {
        let files = self
            .state
            .status
            .as_ref()
            .map(|status| status.files.clone())
            .unwrap_or_default();
        self.dialogs.commit.open(files.clone());
        if let Some(repo) = self.repo_id() {
            for file in files {
                self.send(Command::WorktreeDiff {
                    repo,
                    path: file.path,
                    old_path: file.old_path,
                });
            }
        }
    }

    pub(in crate::app) fn compare_with_branch(&mut self, branch: String) {
        let Some(repo) = self.repo_id() else {
            return;
        };
        let base = self
            .state
            .status
            .as_ref()
            .and_then(|status| status.branch.clone())
            .unwrap_or_else(|| "HEAD".to_owned());
        let head = branch;
        self.dialogs.compare.start(base.clone(), head.clone());
        self.send_with(
            Command::CompareChanges { repo, base, head },
            Some(PendingTarget::CompareDialog),
        );
    }

    pub(in crate::app) fn open_rebase(&mut self, onto: String) {
        self.dialogs.rebase.start(onto);
    }

    pub(in crate::app) fn open_edit_commit_message(&mut self, id: String) {
        let Some(repo) = self.repo_id() else {
            return;
        };
        let short_id = self
            .state
            .commits
            .iter()
            .find(|commit| commit.id == id)
            .map(|commit| commit.short_id.clone())
            .unwrap_or_else(|| crate::dialogs::short(&id, 8));
        self.dialogs.commit_message.start(id.clone(), short_id);
        self.send(Command::ReadCommitMessage {
            repo,
            id: id.clone(),
        });
        self.send(Command::CheckCommitMessageEdit { repo, id });
    }

    pub(in crate::app) fn prompt_edit_commit_file(&mut self, id: String) {
        self.dialogs.prompt.start(
            "Edit file in commit",
            "File path",
            "",
            PromptIntent::EditCommitFile { id },
        );
    }

    pub(in crate::app) fn open_edit_commit_file(&mut self, id: String, path: String) {
        let Some(repo) = self.repo_id() else {
            return;
        };
        let short_id = self
            .state
            .commits
            .iter()
            .find(|commit| commit.id == id)
            .map(|commit| commit.short_id.clone())
            .unwrap_or_else(|| crate::dialogs::short(&id, 8));
        self.dialogs
            .commit_file
            .start(id.clone(), short_id, path.clone());
        self.send(Command::ReadCommitFileEdit { repo, id, path });
    }

    pub(in crate::app) fn rebase_onto(&mut self, upstream: String) {
        if let Some(repo) = self.repo_id() {
            self.send(Command::Rebase { repo, upstream });
        }
    }

    pub(in crate::app) fn open_reset(&mut self, target: String) {
        self.dialogs.reset.start(target);
    }

    pub(in crate::app) fn open_stash(&mut self) {
        self.dialogs.stash.start();
    }

    pub(in crate::app) fn open_worktree(&mut self, start_point: String) {
        self.dialogs.worktree.start(start_point, self.branch());
    }

    pub(in crate::app) fn open_new_worktree(&mut self) {
        let start_point = if self.selected_stash().is_some() {
            "HEAD".to_owned()
        } else {
            self.state
                .selected_commit
                .clone()
                .unwrap_or_else(|| "HEAD".to_owned())
        };
        self.dialogs.worktree.start(start_point, String::new());
    }

    pub(in crate::app) fn open_name(&mut self, mode: NameMode, reference: String) {
        self.dialogs.name.start(mode, reference);
    }

    pub(in crate::app) fn open_cherry_pick(&mut self, id: String) {
        let parents = self
            .state
            .commits
            .iter()
            .find(|commit| commit.id == id)
            .map(|commit| commit.parents.clone())
            .unwrap_or_default();
        self.dialogs.cherry_pick.start(id, self.branch(), parents);
    }
}
