use super::svg::paint_svg_path;
use super::*;

pub(super) const REF_LOCAL_PATHS: &[&str] = &[
    "M4.9 4.4 V11.6",
    "M11.1 4.6 V6.1 A3.1 3.1 0 0 1 8 9.2 H4.9",
    "M3.6 3.2 a1.3 1.3 0 1 0 2.6 0 a1.3 1.3 0 1 0 -2.6 0",
    "M3.6 12.8 a1.3 1.3 0 1 0 2.6 0 a1.3 1.3 0 1 0 -2.6 0",
    "M9.8 3.2 a1.3 1.3 0 1 0 2.6 0 a1.3 1.3 0 1 0 -2.6 0",
];

pub(super) const REF_REMOTE_PATHS: &[&str] = &[
    "M2.5 8 a5.5 5.5 0 1 0 11 0 a5.5 5.5 0 1 0 -11 0",
    "M8 2.5 c2.2 1.6 2.2 9.4 0 11 c-2.2-1.6-2.2-9.4 0-11",
    "M2.7 6 H13.3",
    "M2.7 10 H13.3",
];

pub(super) const REF_TAG_PATHS: &[&str] = &[
    "M2.6 2.6 H7.9 L13.4 8.1 L8.1 13.4 L2.6 7.9 Z",
    "M5.1 4.5 a1.1 1.1 0 1 0 2.2 0 a1.1 1.1 0 1 0 -2.2 0",
];

pub(super) const REF_STASH_PATHS: &[&str] = &[
    "M2.8 5.5 H13.2 V12.6 A0.9 0.9 0 0 1 12.3 13.5 H3.7 A0.9 0.9 0 0 1 2.8 12.6 Z",
    "M2.2 2.5 H13.8 V5.5 H2.2 Z",
    "M6.6 8.4 H9.4",
];

impl RefIcon {
    fn paths(self) -> &'static [&'static str] {
        match self {
            Self::Local => REF_LOCAL_PATHS,
            Self::Remote => REF_REMOTE_PATHS,
            Self::Tag => REF_TAG_PATHS,
            Self::Stash => REF_STASH_PATHS,
        }
    }

    pub fn from_ref_kind(kind: RefKind) -> Option<Self> {
        match kind {
            RefKind::Head | RefKind::Other => None,
            RefKind::Branch => Some(Self::Local),
            RefKind::RemoteBranch => Some(Self::Remote),
            RefKind::Tag => Some(Self::Tag),
        }
    }
}

pub fn ref_icon(reference: &str) -> Option<RefIcon> {
    let reference = reference.trim();
    if reference.is_empty() || reference == "HEAD" {
        return None;
    }
    if reference.starts_with("tag: ") {
        return Some(RefIcon::Tag);
    }
    if let Some((head, branch)) = reference.split_once(" -> ") {
        if head == "HEAD" && !branch.starts_with("refs/remotes/") {
            return Some(RefIcon::Local);
        }
        return Some(RefIcon::Remote);
    }
    if reference.starts_with("refs/tags/") {
        Some(RefIcon::Tag)
    } else if reference.starts_with("refs/remotes/") {
        Some(RefIcon::Remote)
    } else if reference.starts_with("refs/heads/") {
        Some(RefIcon::Local)
    } else if reference == "refs/stash" || reference.starts_with("stash@{") {
        Some(RefIcon::Stash)
    } else if reference.contains('/') {
        Some(RefIcon::Remote)
    } else {
        Some(RefIcon::Local)
    }
}

pub fn ref_label(reference: &str) -> &str {
    let reference = reference.trim();
    let reference = reference
        .strip_prefix("HEAD -> ")
        .or_else(|| reference.strip_prefix("tag: "))
        .unwrap_or(reference);
    reference
        .strip_prefix("refs/heads/")
        .or_else(|| reference.strip_prefix("refs/remotes/"))
        .or_else(|| reference.strip_prefix("refs/tags/"))
        .unwrap_or(reference)
}

pub fn ref_chip_label(reference: &str) -> &str {
    let label = ref_label(reference);
    label.strip_prefix("origin/").unwrap_or(label)
}

pub fn is_current_branch(reference: &str) -> bool {
    reference.trim().starts_with("HEAD -> ")
}

pub fn ref_icon_widget(ui: &mut egui::Ui, icon: RefIcon, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    paint_ref(ui.painter(), rect, icon, color);
}

pub fn paint_ref(painter: &egui::Painter, rect: Rect, icon: RefIcon, color: Color32) {
    let scale = rect.width().min(rect.height()) / 16.0;
    let origin = rect.center() - vec2(8.0 * scale, 8.0 * scale);
    let stroke = Stroke::new((1.4 * scale).max(1.0), color);
    for path in icon.paths() {
        paint_svg_path(painter, path, origin, scale, stroke);
    }
}
