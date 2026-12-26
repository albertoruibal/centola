use git_centola_types::AgentTaskMode;

const PLAN_BASH_REFUSAL: &str = "(plan mode is inspection-only: builds, tests, installs, and dependency fetches are refused. Inspect the repository and list the checks to run later in your plan; call finish with the plan.)";
const ASK_BASH_REFUSAL: &str = "(ask mode is inspection-only: builds, tests, installs, and dependency fetches are refused. Answer from the repository source; call finish with the answer.)";

const HEAVY_PLAN_PROGRAMS: &[&str] = &[
    "cargo", "rustc", "make", "cmake", "ninja", "npm", "pnpm", "yarn", "npx", "bun", "pip", "pip3",
    "uv", "poetry", "pytest", "tox", "nox", "go", "mvn", "mvnw", "gradle", "gradlew", "dotnet",
    "bundle", "bazel", "just", "sbt", "apt", "apt-get", "apk", "dnf", "yum", "zypper", "pacman",
    "brew", "docker", "podman",
];

pub(super) fn read_only_bash_refusal(mode: AgentTaskMode, command: &str) -> Option<String> {
    if !mode.is_read_only() || !invokes_heavy_command(command) {
        return None;
    }
    let refusal = match mode {
        AgentTaskMode::Ask => ASK_BASH_REFUSAL,
        AgentTaskMode::Plan | AgentTaskMode::Build => PLAN_BASH_REFUSAL,
    };
    Some(refusal.to_owned())
}

pub(super) fn is_background_poll_command(command: &str) -> bool {
    let tokens = shell_tokens(command);
    if tokens
        .iter()
        .any(|token| token == "nohup" || token.ends_with("/nohup"))
    {
        return true;
    }
    let trimmed = command.trim_end();
    if trimmed.ends_with('&') && !trimmed.ends_with("&&") {
        return true;
    }
    scan_commands(command, 0, &mut |program, args| {
        if matches!(program, "sleep" | "watch") {
            return true;
        }
        if program == "ps"
            && args
                .iter()
                .any(|arg| matches!(arg.as_str(), "aux" | "-ef" | "-e" | "f"))
        {
            return true;
        }
        if matches!(
            program,
            "tail" | "head" | "cat" | "less" | "more" | "grep" | "rg"
        ) && args.iter().any(|arg| arg.contains(".log"))
        {
            return true;
        }
        false
    })
}

pub(super) fn is_file_read_command(command: &str) -> bool {
    scan_commands(command, 0, &mut |program, _args| {
        matches!(
            program,
            "cat" | "head" | "tail" | "sed" | "less" | "more" | "grep" | "rg"
        )
    })
}

pub(super) fn is_verification_command(command: &str) -> bool {
    scan_commands(command, 0, &mut |program, args| {
        if matches!(
            program,
            "cargo"
                | "rustc"
                | "make"
                | "cmake"
                | "ninja"
                | "npm"
                | "pnpm"
                | "yarn"
                | "npx"
                | "bun"
                | "pytest"
                | "tox"
                | "nox"
                | "go"
                | "mvn"
                | "mvnw"
                | "gradle"
                | "gradlew"
                | "dotnet"
                | "bundle"
                | "bazel"
                | "just"
                | "sbt"
        ) {
            return true;
        }
        if program.starts_with("python")
            && let Some(index) = args.iter().position(|arg| arg == "-m")
            && let Some(module) = args.get(index + 1)
        {
            return matches!(
                module.as_str(),
                "pytest" | "tox" | "nox" | "build" | "coverage" | "compileall"
            );
        }
        false
    })
}

fn invokes_heavy_command(command: &str) -> bool {
    scan_commands(command, 0, &mut |program, args| {
        if HEAVY_PLAN_PROGRAMS.contains(&program) {
            return true;
        }
        if program == "git" {
            let subcommand = args.iter().find(|arg| !arg.starts_with('-'));
            if subcommand.is_some_and(|subcommand| {
                matches!(
                    subcommand.as_str(),
                    "fetch" | "pull" | "clone" | "submodule"
                )
            }) {
                return true;
            }
        }
        if program.starts_with("python")
            && let Some(index) = args.iter().position(|arg| arg == "-m")
            && let Some(module) = args.get(index + 1)
            && matches!(
                module.as_str(),
                "pip" | "pytest" | "tox" | "build" | "coverage" | "venv"
            )
        {
            return true;
        }
        false
    })
}

fn scan_commands(
    command: &str,
    depth: usize,
    visit: &mut impl FnMut(&str, &[String]) -> bool,
) -> bool {
    if depth > 4 {
        return false;
    }
    let tokens = shell_tokens(command);
    let mut start = 0usize;
    while start < tokens.len() {
        let mut end = start;
        while end < tokens.len() && !is_shell_separator(&tokens[end]) {
            end += 1;
        }
        if visit_segment(&tokens[start..end], depth, visit) {
            return true;
        }
        start = end + 1;
    }
    false
}

fn visit_segment(
    segment: &[String],
    depth: usize,
    visit: &mut impl FnMut(&str, &[String]) -> bool,
) -> bool {
    let mut index = 0usize;
    while index < segment.len() {
        let token = segment[index].as_str();
        if matches!(
            token,
            "if" | "then" | "else" | "elif" | "while" | "until" | "do" | "!" | "time" | "{"
        ) {
            index += 1;
            continue;
        }
        if matches!(
            token,
            "for" | "case" | "select" | "done" | "fi" | "esac" | "}"
        ) {
            return false;
        }
        if is_env_assignment(token)
            || matches!(
                token,
                "env" | "nohup" | "sudo" | "command" | "exec" | "nice" | "builtin"
            )
        {
            index += 1;
            continue;
        }
        if token.starts_with('-') {
            index += 1;
            continue;
        }
        if token == "timeout" {
            index += 1;
            while index < segment.len() && segment[index].starts_with('-') {
                index += 1;
            }
            index += usize::from(index < segment.len());
            continue;
        }
        if matches!(token, "bash" | "sh" | "zsh" | "dash" | "ksh") {
            let mut probe = index + 1;
            while probe < segment.len() {
                let arg = segment[probe].as_str();
                if arg == "-c"
                    || (arg.starts_with('-') && !arg.starts_with("--") && arg.contains('c'))
                {
                    if let Some(script) = segment.get(probe + 1)
                        && scan_commands(script, depth + 1, visit)
                    {
                        return true;
                    }
                    break;
                }
                probe += 1;
            }
            return false;
        }
        let program = token
            .rsplit('/')
            .next()
            .unwrap_or(token)
            .to_ascii_lowercase();
        let args = &segment[index + 1..];
        return visit(&program, args);
    }
    false
}

fn shell_tokens(command: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut chars = command.chars().peekable();
    let mut quote: Option<char> = None;
    while let Some(ch) = chars.next() {
        if let Some(open) = quote {
            if ch == open {
                quote = None;
            } else if ch == '\\' && open == '"' {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '\\' => {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            ch if ch.is_whitespace() => push_token(&mut tokens, &mut current),
            ';' | '|' | '&' | '(' | ')' => {
                push_token(&mut tokens, &mut current);
                if (ch == '&' || ch == '|') && chars.peek() == Some(&ch) {
                    chars.next();
                    tokens.push(format!("{ch}{ch}"));
                } else {
                    tokens.push(ch.to_string());
                }
            }
            '#' if current.is_empty() => {
                for next in chars.by_ref() {
                    if next == '\n' {
                        break;
                    }
                }
            }
            _ => current.push(ch),
        }
    }
    push_token(&mut tokens, &mut current);
    tokens
}

fn push_token(tokens: &mut Vec<String>, current: &mut String) {
    if !current.is_empty() {
        tokens.push(std::mem::take(current));
    }
}

fn is_shell_separator(token: &str) -> bool {
    matches!(token, ";" | "&&" | "||" | "|" | "&" | "(" | ")")
}

fn is_env_assignment(token: &str) -> bool {
    let Some((name, _)) = token.split_once('=') else {
        return false;
    };
    !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ask_mode_refusal_wording_asks_for_an_answer() {
        let refusal = read_only_bash_refusal(AgentTaskMode::Ask, "cargo build")
            .expect("heavy command refused in ask mode");
        assert!(refusal.contains("ask mode is inspection-only"), "{refusal}");
        assert!(refusal.contains("call finish with the answer"), "{refusal}");
    }

    #[test]
    fn plan_mode_refuses_heavy_build_commands() {
        for command in [
            "cargo check",
            "cargo build --offline",
            "timeout 180 cargo test -q",
            "env CARGO_PROFILE_DEV_DEBUG=0 cargo check -j 1",
            "cd src && npm install",
            "python3 -m pip install requests",
            "make -j2",
            "git fetch origin",
            "nohup bash -c 'for i in 1 2 3; do cargo check; done' >/tmp/log 2>&1 &",
            "echo $(cargo build)",
        ] {
            assert!(
                read_only_bash_refusal(AgentTaskMode::Plan, command).is_some(),
                "should refuse: {command}"
            );
            assert!(
                read_only_bash_refusal(AgentTaskMode::Ask, command).is_some(),
                "should refuse: {command}"
            );
            assert!(
                read_only_bash_refusal(AgentTaskMode::Build, command).is_none(),
                "build mode should allow: {command}"
            );
        }
    }

    #[test]
    fn plan_mode_allows_read_only_shell_inspection() {
        for command in [
            "grep -rn \"cargo build\" README.md",
            "sed -n '1,80p' Cargo.toml",
            "git log --oneline -10",
            "ls -la",
            "rg -n \"fn main\" src",
            "echo \"cargo test\"",
        ] {
            assert!(
                read_only_bash_refusal(AgentTaskMode::Plan, command).is_none(),
                "should allow: {command}"
            );
            assert!(
                read_only_bash_refusal(AgentTaskMode::Ask, command).is_none(),
                "should allow: {command}"
            );
        }
    }

    #[test]
    fn detects_build_and_test_commands() {
        for command in [
            "cargo test -p git-centola-ui --lib empty_state",
            "cd /repo && cargo clippy --all-targets",
            "timeout 180 cargo check -q",
            "make -j2 test",
            "npm test",
            "pnpm run build",
            "pytest -q",
            "python3 -m pytest tests",
            "go test ./...",
        ] {
            assert!(
                is_verification_command(command),
                "should flag build/test: {command}"
            );
        }
        for command in [
            "sed -n 1,80p src/lib.rs",
            "git status --short",
            "ls -la",
            "echo hi",
            "rg -n \"cargo test\" src",
        ] {
            assert!(
                !is_verification_command(command),
                "should not flag: {command}"
            );
        }
    }

    #[test]
    fn detects_shell_file_read_commands() {
        for command in [
            "sed -n 1,80p src/lib.rs",
            "cat Cargo.toml",
            "grep -rn status src",
            "rg -n coder crates",
            "head -20 README.md",
        ] {
            assert!(is_file_read_command(command), "should flag: {command}");
        }
        for command in [
            "cargo test --offline",
            "git status --short",
            "ls -la",
            "echo hi",
        ] {
            assert!(!is_file_read_command(command), "should not flag: {command}");
        }
    }

    #[test]
    fn detects_background_and_polling_commands() {
        for command in [
            "nohup cargo check > /tmp/check.log 2>&1 &",
            "sleep 5; tail -3 /tmp/test.log",
            "tail -20 /tmp/fetch.log",
            "grep -n \"^error\" /tmp/c5.log",
            "watch cargo check",
            "ps aux --sort=-%mem | head",
            "cargo check &",
        ] {
            assert!(
                is_background_poll_command(command),
                "should flag: {command}"
            );
        }
        for command in [
            "ls -la",
            "grep -rn \"background\" src",
            "cat Cargo.toml",
            "echo done",
        ] {
            assert!(
                !is_background_poll_command(command),
                "should not flag: {command}"
            );
        }
    }
}
