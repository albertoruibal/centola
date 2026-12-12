#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Meta,
    Hunk,
    Context,
    Add,
    Del,
    NoNewline,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    pub header: String,
    pub old_start: u32,
    pub new_start: u32,
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiffSection {
    pub meta: Vec<DiffLine>,
    pub hunks: Vec<DiffHunk>,
}

pub(super) fn is_git_header(line: &str) -> bool {
    line.starts_with("diff --git ")
        || line.starts_with("index ")
        || line.starts_with("--- ")
        || line.starts_with("+++ ")
}

pub(super) fn parse_hunk_header(line: &str) -> Option<(u32, u32)> {
    let rest = line.strip_prefix("@@ -")?;
    let mut parts = rest.split(' ');
    let old = parts.next()?;
    let new = parts.next()?.strip_prefix('+')?;
    let old_start = old.split(',').next()?.parse().ok()?;
    let new_start = new.split(',').next()?.parse().ok()?;
    Some((old_start, new_start))
}

pub fn parse_patch(patch: &str) -> Vec<DiffSection> {
    let mut sections = Vec::new();
    let mut section = DiffSection::default();
    let mut hunk: Option<usize> = None;
    let mut old_no = 0u32;
    let mut new_no = 0u32;

    for raw in patch.split('\n') {
        if raw.is_empty() {
            continue;
        }

        if raw.starts_with("diff --git ") {
            if !section.meta.is_empty() || !section.hunks.is_empty() {
                sections.push(section);
            }
            section = DiffSection::default();
            hunk = None;
            continue;
        }

        if let Some((old_start, new_start)) = parse_hunk_header(raw) {
            old_no = old_start;
            new_no = new_start;
            let new_hunk = DiffHunk {
                header: raw.to_owned(),
                old_start,
                new_start,
                lines: Vec::new(),
            };
            section.hunks.push(new_hunk);
            hunk = Some(section.hunks.len() - 1);
            continue;
        }

        let Some(hunk_index) = hunk else {
            if !is_git_header(raw) {
                section.meta.push(DiffLine {
                    kind: LineKind::Meta,
                    old_no: None,
                    new_no: None,
                    text: raw.to_owned(),
                });
            }
            continue;
        };
        let current = &mut section.hunks[hunk_index];

        if raw.starts_with('\\') {
            current.lines.push(DiffLine {
                kind: LineKind::NoNewline,
                old_no: None,
                new_no: None,
                text: raw.to_owned(),
            });
        } else if let Some(text) = raw.strip_prefix('+') {
            current.lines.push(DiffLine {
                kind: LineKind::Add,
                old_no: None,
                new_no: Some(new_no),
                text: text.to_owned(),
            });
            new_no += 1;
        } else if let Some(text) = raw.strip_prefix('-') {
            current.lines.push(DiffLine {
                kind: LineKind::Del,
                old_no: Some(old_no),
                new_no: None,
                text: text.to_owned(),
            });
            old_no += 1;
        } else {
            let text = raw.strip_prefix(' ').unwrap_or(raw);
            current.lines.push(DiffLine {
                kind: LineKind::Context,
                old_no: Some(old_no),
                new_no: Some(new_no),
                text: text.to_owned(),
            });
            old_no += 1;
            new_no += 1;
        }
    }

    if !section.meta.is_empty() || !section.hunks.is_empty() {
        sections.push(section);
    }
    sections
}
