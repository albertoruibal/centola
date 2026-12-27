pub(super) fn print_help() {
    println!(
        "centola-cli <command>\n\n\
         Commands:\n\
           open <path>\n\
           status <path>\n\
           log <path> [limit]\n\
           show <path> <commit>\n\
           diff <path> <commit> <file>\n\
           refs <path>\n\
           stashes <path>\n\
           stage <path> <file>...\n\
           unstage <path> <file>...\n\
           ignore <path> <file>...\n\
           conflicts <path>\n\
           conflict-sides <path> <file>\n\
           resolve-conflict <path> <file> <content>\n\
           remotes <path>\n\
           submodules <path>\n\
           worktrees <path>\n\
           submodule-update <path> [submodule]\n\
           submodule-log <path> <submodule> [limit]\n\
           worktree-add <path> <worktree> <branch> [--create-branch]\n\
           worktree-remove <path> <worktree> [--force]\n\
           worktree-prune <path>\n\
           forge <path>\n\
           commit <path> -m <message> [--all]\n\
           push <path> [remote] [branch] [--set-upstream] [--force-with-lease]\n\
           pull <path> [remote] [branch]\n\
           branch <path> <name> [start]\n\
           checkout <path> <name>\n\
           rename-branch <path> <name> <new-name>\n\
           rename-remote-branch <path> <remote> <name> <new-name>\n\
           tag <path> <name> [target]\n\
           stash <path> [-m <message>] [--include-untracked]\n\
           stash-apply <path> [selector]\n\
           stash-pop <path> [selector]\n\
           stash-drop <path> [selector]\n\
           merge <path> <branch> [--no-ff]\n\
           rebase <path> <upstream>\n\
           continue <path>\n\
           skip <path>\n\
           delete-branch <path> <name> [--force]\n\
           reset <path> <target> [soft|mixed|hard]\n\
           cherry-pick <path> <commit>\n\
           revert <path> <commit>\n\
           abort <path>\n\
           read-file <path> <file>\n\
           write-file <path> <file> <content>\n\
           settings\n\
           update-settings <json-patch>\n\
           ai-models [provider-id]\n\
           test-ai [provider-id]\n\
           list-sandbox-containers\n\
           stop-sandbox-containers [--remove]\n\
           sessions <path>\n\
           session <id>\n\
           save-session <path> <json-session>\n\
           delete-session <id>\n\
           exec <json-command>\n\
           serve\n\
           activity"
    );
}
