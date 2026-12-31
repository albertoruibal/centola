use eframe::egui::{self, Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Vec2, pos2, vec2};
use git_centola_types::RefKind;

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Open,
    Folder,
    Refresh,
    Push,
    Pull,
    Branch,
    Tag,
    Terminal,
    Close,
    Search,
    Settings,
    Info,
    Git,
    Commit,
    Stash,
    History,
    Detail,
    Document,
    Code,
    Review,
    Compare,
    Save,
    Replace,
    Blame,
    Theme,
    Globe,
    Sparkles,
    Puzzle,
    Book,
    Box,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    Plus,
    Play,
    Pause,
    WindowMinimize,
    WindowMaximize,
    WindowRestore,
    Image,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefIcon {
    Local,
    Remote,
    Tag,
    Stash,
}

mod agent_button;
mod avatar;
mod buttons;
mod icon_paint;
mod logo;
mod refs;
mod session_status;
mod svg;
#[cfg(test)]
mod tests;

pub use agent_button::{
    agent_button, auditor_button, coder_button, labeled_button_width, reviewer_button,
};
pub use avatar::{avatar_color, initials};
pub use buttons::{
    TITLE_BAR_BUTTON_SIZE, button, compact_button, small_button, small_button_visible,
    title_bar_button,
};
pub use icon_paint::paint;
pub use logo::{
    agent_icon, auditor_icon, coder_icon, paint_agent_logo, paint_auditor_logo, paint_coder_logo,
    paint_logo, paint_reviewer_logo, reviewer_icon,
};
pub use refs::{
    is_current_branch, paint_ref, ref_chip_label, ref_icon, ref_icon_widget, ref_label,
};
pub use session_status::paint_session_status;
