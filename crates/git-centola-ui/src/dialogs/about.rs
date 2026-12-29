use eframe::egui;

use crate::icons::{self, Icon};
use crate::theme::{Palette, active_palette, medium_family, monospace_family, semibold_family};
use crate::widgets::controls;

const CODER_COLOR: egui::Color32 = egui::Color32::from_rgb(76, 195, 138);
const REVIEWER_COLOR: egui::Color32 = egui::Color32::from_rgb(74, 144, 255);
const AUDITOR_COLOR: egui::Color32 = egui::Color32::from_rgb(245, 166, 35);
const AGENT_LOGO_SIZE: f32 = 56.0;
const ABOUT_WIDTH: f32 = 960.0;
const GITHUB_URL: &str = "https://github.com/albertoruibal/centola";
const ISSUES_URL: &str = "https://github.com/albertoruibal/centola/issues";
const EGUI_URL: &str = "https://github.com/emilk/egui";
const ALACRITTY_URL: &str = "https://github.com/alacritty/alacritty";
const INTER_URL: &str = "https://github.com/rsms/inter";
const JETBRAINS_MONO_URL: &str = "https://github.com/JetBrains/JetBrainsMono";

#[derive(Debug, Default)]
pub struct AboutDialog {
    pub open: bool,
}

impl AboutDialog {
    pub fn start(&mut self) {
        self.open = true;
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Vec<super::DialogAction> {
        if !self.open {
            return Vec::new();
        }
        let mut close = false;
        let response = super::show_modal(ctx, egui::Id::unique("about-dialog"), |ui| {
            ui.set_width(ABOUT_WIDTH);
            self.show_content(ui, &mut close, true);
        });
        if close || response.should_close() {
            self.open = false;
        }
        Vec::new()
    }

    pub fn show_page(&mut self, ui: &mut egui::Ui) {
        let mut close = false;
        egui::ScrollArea::vertical()
            .id_salt("about-page-scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width().min(ABOUT_WIDTH);
                let height = ui.available_height();
                ui.vertical_centered(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_width(width);
                            ui.set_min_height(height);
                            self.show_content(ui, &mut close, false);
                        },
                    );
                });
            });
    }

    fn show_content(&self, ui: &mut egui::Ui, close: &mut bool, modal: bool) {
        ui.spacing_mut().item_spacing = egui::vec2(10.0, 6.0);
        let palette = *active_palette(ui);
        let hero_rect = hero(ui, &palette);
        if modal {
            let close_rect = egui::Rect::from_min_size(
                egui::pos2(hero_rect.right() - 46.0, hero_rect.top() + 12.0),
                egui::vec2(30.0, 28.0),
            );
            let mut close_ui = ui.new_child(egui::UiBuilder::new().max_rect(close_rect));
            if super::close_button(&mut close_ui) {
                *close = true;
            }
        }

        ui.add_space(10.0);
        section_heading(
            ui,
            &palette,
            "Features",
            "A native Rust desktop UI over your own git CLI — no webview, no Electron or Tauri.",
        );
        ui.add_space(2.0);
        features(ui, &palette);

        ui.add_space(14.0);
        section_heading(
            ui,
            &palette,
            "Agents",
            "All three agents share one sandbox container image and work with any OpenAI-compatible or Anthropic endpoint, local or hosted",
        );
        ui.add_space(2.0);
        agents(ui, &palette);

        ui.add_space(14.0);
        section_heading(
            ui,
            &palette,
            "Keyboard shortcuts",
            "Graph and diff keys apply while the pointer is over them; editor keys apply to the open file.",
        );
        ui.add_space(2.0);
        shortcuts(ui, &palette);

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(2.0);
        footer(ui, &palette, close, modal);
    }
}

fn hero(ui: &mut egui::Ui, palette: &Palette) -> egui::Rect {
    let width = ui.available_width();
    let height = 120.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 16.0, palette.panel);
    painter.rect_stroke(
        rect,
        16.0,
        egui::Stroke::new(1.0, palette.border),
        egui::StrokeKind::Inside,
    );

    let content_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 24.0, rect.top() + 18.0),
        egui::pos2(rect.right() - 52.0, rect.bottom() - 18.0),
    );
    let mut content = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(content_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    content.spacing_mut().item_spacing = egui::vec2(18.0, 4.0);

    let (tile, _) = content.allocate_exact_size(egui::vec2(80.0, 80.0), egui::Sense::hover());
    let tile_painter = content.painter();
    tile_painter.rect_filled(tile, 20.0, palette.overlay);
    tile_painter.rect_stroke(
        tile,
        20.0,
        egui::Stroke::new(1.0, palette.border_strong),
        egui::StrokeKind::Inside,
    );
    icons::paint_logo(tile_painter, tile.shrink(14.0));

    content.vertical(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
        ui.label(
            egui::RichText::new("Centola")
                .font(egui::FontId::new(28.0, semibold_family()))
                .color(palette.text),
        );
        ui.label(
            egui::RichText::new("A native local git GUI with AI agents")
                .size(13.0)
                .color(palette.text_muted),
        );
        ui.add_space(3.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(
                egui::RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION")))
                    .size(11.5)
                    .color(palette.text_muted),
            );
            ui.label(
                egui::RichText::new("·")
                    .size(11.5)
                    .color(palette.text_faint),
            );
            ui.label(
                egui::RichText::new(format!("Build date {}", env!("CENTOLA_BUILD_DATE")))
                    .size(11.5)
                    .color(palette.text_faint),
            );
        });
    });
    rect
}

fn pill(ui: &mut egui::Ui, text: &str, color: egui::Color32, fill: egui::Color32) {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(egui::CornerRadius::same(9))
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(text)
                    .font(egui::FontId::new(10.5, medium_family()))
                    .color(color),
            );
        });
}

fn section_heading(ui: &mut egui::Ui, palette: &Palette, title: &str, subtitle: &str) {
    ui.horizontal(|ui| {
        let (bar, _) = ui.allocate_exact_size(egui::vec2(3.0, 15.0), egui::Sense::hover());
        ui.painter().rect_filled(bar, 2.0, palette.accent);
        ui.label(
            egui::RichText::new(title)
                .font(egui::FontId::new(15.0, semibold_family()))
                .color(palette.text),
        );
    });
    if !subtitle.is_empty() {
        ui.label(
            egui::RichText::new(subtitle)
                .size(12.0)
                .color(palette.text_muted),
        );
    }
}

fn features(ui: &mut egui::Ui, palette: &Palette) {
    let items = [
        (
            Icon::History,
            "Commit graph",
            "Commit, cherry-pick, revert, reset, and check out commits from the graph.",
        ),
        (
            Icon::Branch,
            "Branches & stashes",
            "Create, rename, merge, compare, and delete branches and tags; apply, pop, or drop stashes.",
        ),
        (
            Icon::Replace,
            "Interactive rebase",
            "Edit a rebase plan: pick, reword, squash, or drop commits.",
        ),
        (
            Icon::Detail,
            "Conflict resolution",
            "Resolve per file, block, or line as current or incoming, or fix them with the Coder.",
        ),
        (
            Icon::Compare,
            "Diffs & search",
            "Unified or split diffs with syntax highlighting, change jumping, and commit search.",
        ),
        (
            Icon::Document,
            "Multi-repo tabs",
            "Keep multiple repositories open, each in its own tab.",
        ),
        (
            Icon::Blame,
            "Tabbed file editor",
            "Open files in tabs with search, replace, and git blame.",
        ),
        (
            Icon::Terminal,
            "Embedded terminal",
            "Run commands in a terminal docked under the graph, one per repository.",
        ),
        (
            Icon::Open,
            "Worktrees & submodules",
            "Track submodule status and history; add, lock, move, or prune worktrees.",
        ),
        (
            Icon::Globe,
            "Remotes",
            "Add, edit, test, and remove remotes, and check their reachability.",
        ),
        (
            Icon::Commit,
            "AI commit messages",
            "Draft commit messages with a configured local or hosted model.",
        ),
        (
            Icon::Theme,
            "Themes",
            "Pick from 16 light and dark palettes, or follow the system setting.",
        ),
        (
            Icon::Book,
            "Skills",
            "Search repository .agents/skills and global skill packs on demand.",
        ),
        (
            Icon::WindowMaximize,
            "Coder web interface",
            "Optional browser UI for coder sessions with a saved access token.",
        ),
        (
            Icon::Puzzle,
            "Browser & VNC",
            "Drive Chromium in the sandbox and open a VNC tab on its X11 desktop.",
        ),
        (
            Icon::Box,
            "Sandbox containers",
            "Per-session containers with GPU sharing and a Sandboxes page to manage them.",
        ),
    ];

    let gap = 8.0;
    let card_width = (ui.available_width() - gap * 3.0) / 4.0;
    let text_width = (card_width - 18.0).max(0.0);
    for row in items.chunks(4) {
        // Measure every description in the row so the cards stay aligned when
        // some of them wrap to a second line.
        let description_height = row
            .iter()
            .map(|(_, _, description)| {
                text_height(
                    ui,
                    description,
                    egui::FontId::proportional(11.5),
                    text_width,
                )
            })
            .fold(0.0, f32::max);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (icon, title, description) in row {
                feature_card(
                    ui,
                    palette,
                    card_width,
                    *icon,
                    title,
                    description,
                    description_height,
                );
            }
        });
        ui.add_space(2.0);
    }
}

fn feature_card(
    ui: &mut egui::Ui,
    palette: &Palette,
    width: f32,
    icon: Icon,
    title: &str,
    description: &str,
    description_height: f32,
) {
    egui::Frame::new()
        .fill(palette.panel)
        .stroke(egui::Stroke::new(1.0, palette.border))
        .corner_radius(egui::CornerRadius::same(9))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                let text_width = (width - 18.0).max(0.0);
                ui.set_width(text_width);
                ui.spacing_mut().item_spacing = egui::vec2(7.0, 2.0);
                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::hover());
                    ui.painter()
                        .rect_filled(icon_rect, 6.0, palette.accent_soft());
                    icons::paint(ui.painter(), icon_rect.shrink(4.5), icon, palette.accent);
                    let title_text = egui::WidgetText::from(
                        egui::RichText::new(title)
                            .font(egui::FontId::new(12.0, medium_family()))
                            .color(palette.text),
                    );
                    let elided = title_text
                        .clone()
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Truncate),
                            ui.available_width(),
                            egui::FontSelection::Default,
                        )
                        .elided;
                    let label = ui.add(
                        egui::Label::new(title_text)
                            .truncate()
                            .show_tooltip_when_elided(false),
                    );
                    if elided {
                        label.on_hover_text(title);
                    }
                });
                ui.allocate_ui_with_layout(
                    egui::vec2(text_width, description_height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.label(
                            egui::RichText::new(description)
                                .size(11.5)
                                .color(palette.text_muted),
                        );
                    },
                );
            });
        });
}

fn agents(ui: &mut egui::Ui, palette: &Palette) {
    let gap = 10.0;
    let card_width = (ui.available_width() - gap * 2.0) / 3.0;
    let inner_width = (card_width - 30.0).max(0.0);
    let summary_width = (inner_width - AGENT_LOGO_SIZE - 7.0).max(0.0);
    let item_width = (inner_width - 10.0 - 7.0).max(0.0);
    let cards = [
        AgentCard {
            name: "Coder",
            badge: "beta",
            color: CODER_COLOR,
            summary: "Edits code and runs commands in a worktree",
            paint: icons::paint_coder_logo,
            items: &[
                "Edit code in a scratch or main worktree",
                "Work in Plan, Ask, or Build task modes",
                "Run commands in a sandbox container (Docker, Apple, or WSL)",
                "Attach images and follow repository instruction files",
                "Track todos and answer questions mid-run",
                "Follow up in the desktop app or optional web UI",
                "Merge, rebase, or discard the result",
            ],
        },
        AgentCard {
            name: "Reviewer",
            badge: "beta",
            color: REVIEWER_COLOR,
            summary: "Reviews changes and proposes comments",
            paint: icons::paint_reviewer_logo,
            items: &[
                "Review GitLab MRs and GitHub PRs",
                "Review commits and branch diffs",
                "Post inline and file-level comments",
                "Suggest code changes as GitLab suggestions or GitHub suggested changes",
                "Approve, check out, or hand a comment to the Coder",
            ],
        },
        AgentCard {
            name: "Auditor",
            badge: "alpha",
            color: AUDITOR_COLOR,
            summary: "Audits code for security findings",
            paint: icons::paint_auditor_logo,
            items: &[
                "Audit a repository, commit, or diff",
                "Report findings with severity, CWE, and evidence",
                "Run static secret and security scanners",
                "Pause, resume, or re-run from a step",
                "Export JSON, Markdown, or SARIF",
            ],
        },
    ];
    let summary_height = cards
        .iter()
        .map(|card| {
            text_height(
                ui,
                card.summary,
                egui::FontId::proportional(11.5),
                summary_width,
            )
        })
        .fold(0.0, f32::max);
    let item_count = cards.iter().map(|card| card.items.len()).max().unwrap_or(0);
    let item_heights: Vec<f32> = (0..item_count)
        .map(|index| {
            17.0_f32.max(
                cards
                    .iter()
                    .filter_map(|card| card.items.get(index))
                    .map(|item| text_height(ui, item, egui::FontId::proportional(12.0), item_width))
                    .fold(0.0_f32, f32::max),
            )
        })
        .collect();

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for card in &cards {
            agent_card(ui, palette, card_width, card, summary_height, &item_heights);
        }
    });
}

fn text_height(ui: &egui::Ui, text: &str, font: egui::FontId, wrap_width: f32) -> f32 {
    ui.painter()
        .layout(text.to_owned(), font, egui::Color32::WHITE, wrap_width)
        .size()
        .y
}

struct AgentCard<'a> {
    name: &'a str,
    badge: &'a str,
    color: egui::Color32,
    summary: &'a str,
    paint: fn(&egui::Painter, egui::Rect),
    items: &'a [&'a str],
}

fn agent_card(
    ui: &mut egui::Ui,
    palette: &Palette,
    width: f32,
    card: &AgentCard<'_>,
    summary_height: f32,
    item_heights: &[f32],
) {
    egui::Frame::new()
        .fill(palette.panel)
        .stroke(egui::Stroke::new(1.0, card.color.gamma_multiply(0.5)))
        .corner_radius(egui::CornerRadius::same(11))
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width((width - 30.0).max(0.0));
                ui.spacing_mut().item_spacing = egui::vec2(7.0, 4.0);
                ui.horizontal(|ui| {
                    let (logo_rect, _) = ui.allocate_exact_size(
                        egui::vec2(AGENT_LOGO_SIZE, AGENT_LOGO_SIZE),
                        egui::Sense::hover(),
                    );
                    ui.painter()
                        .rect_filled(logo_rect, 14.0, card.color.gamma_multiply(0.16));
                    (card.paint)(ui.painter(), logo_rect.shrink(8.0));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(7.0, 2.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(card.name)
                                    .font(egui::FontId::new(15.0, semibold_family()))
                                    .color(palette.text),
                            );
                            pill(ui, card.badge, card.color, card.color.gamma_multiply(0.16));
                        });
                        ui.label(
                            egui::RichText::new(card.summary)
                                .size(11.5)
                                .color(palette.text_muted),
                        );
                        let inner_width = (width - 30.0).max(0.0);
                        let summary_width = (inner_width - AGENT_LOGO_SIZE - 7.0).max(0.0);
                        let summary_line_height = text_height(
                            ui,
                            card.summary,
                            egui::FontId::proportional(11.5),
                            summary_width,
                        );
                        ui.add_space((summary_height - summary_line_height).max(0.0));
                    });
                });
                ui.add_space(3.0);
                for (index, item) in card.items.iter().enumerate() {
                    let row_height = item_heights.get(index).copied().unwrap_or(17.0);
                    ui.horizontal_top(|ui| {
                        ui.set_min_height(row_height);
                        let (bullet, _) =
                            ui.allocate_exact_size(egui::vec2(10.0, 17.0), egui::Sense::hover());
                        ui.painter().circle_filled(
                            egui::pos2(bullet.left() + 3.0, bullet.top() + 8.0),
                            2.2,
                            card.color,
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(*item)
                                    .size(12.0)
                                    .color(palette.text_muted),
                            )
                            .wrap(),
                        );
                    });
                }
            });
        });
}

fn shortcuts(ui: &mut egui::Ui, palette: &Palette) {
    let modifier = if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl"
    };
    let left = [
        (
            format!("{modifier}+F"),
            "Search commits or find in the file",
        ),
        (format!("{modifier}+K"), "Open the commit dialog"),
        (format!("{modifier}+S"), "Save the file being edited"),
        (format!("{modifier}+H"), "Replace in the file being edited"),
        ("↑ / ↓".to_owned(), "Select the previous or next commit"),
    ];
    let right = [
        ("N / P".to_owned(), "Next / previous diff change"),
        ("Ctrl+Shift+C".to_owned(), "Copy the terminal selection"),
        ("F5".to_owned(), "Refresh repository"),
        ("Esc".to_owned(), "Clear search or close dialog"),
    ];

    ui.spacing_mut().item_spacing.x = 24.0;
    ui.columns(2, |columns| {
        shortcut_grid(&mut columns[0], palette, "about-shortcuts-left", &left);
        shortcut_grid(&mut columns[1], palette, "about-shortcuts-right", &right);
    });
    ui.spacing_mut().item_spacing.x = 10.0;
}

fn shortcut_grid(ui: &mut egui::Ui, palette: &Palette, id: &str, rows: &[(String, &str)]) {
    ui.spacing_mut().item_spacing = egui::vec2(10.0, 6.0);
    egui::Grid::new(id)
        .num_columns(2)
        .spacing([10.0, 6.0])
        .show(ui, |ui| {
            for (keys, description) in rows {
                keycap(ui, palette, keys);
                ui.label(
                    egui::RichText::new(*description)
                        .size(12.0)
                        .color(palette.text_muted),
                );
                ui.end_row();
            }
        });
}

fn keycap(ui: &mut egui::Ui, palette: &Palette, keys: &str) {
    egui::Frame::new()
        .fill(palette.control())
        .stroke(egui::Stroke::new(1.0, palette.border))
        .corner_radius(egui::CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(
                egui::RichText::new(keys)
                    .font(egui::FontId::new(11.0, monospace_family()))
                    .color(palette.text),
            );
        });
}

fn footer(ui: &mut egui::Ui, palette: &Palette, close: &mut bool, show_close: bool) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 2.0);
        let faint = palette.text_faint;
        ui.label(egui::RichText::new("MIT License").size(11.5).color(faint));
        ui.label(egui::RichText::new("·").size(11.5).color(faint));
        ui.hyperlink_to(egui::RichText::new("GitHub").size(11.5), GITHUB_URL)
            .on_hover_text(GITHUB_URL);
        ui.label(egui::RichText::new("·").size(11.5).color(faint));
        link(ui, "Issues", ISSUES_URL);
        ui.label(egui::RichText::new("·").size(11.5).color(faint));
        ui.label(egui::RichText::new("Built with").size(11.0).color(faint));
        link(ui, "egui/eframe", EGUI_URL);
        ui.label(egui::RichText::new("and").size(11.0).color(faint));
        link(ui, "alacritty_terminal", ALACRITTY_URL);
        ui.label(egui::RichText::new("· Fonts:").size(11.0).color(faint));
        link(ui, "Inter", INTER_URL);
        ui.label(egui::RichText::new("and").size(11.0).color(faint));
        link(ui, "JetBrains Mono", JETBRAINS_MONO_URL);
        ui.label(egui::RichText::new("(SIL OFL)").size(11.0).color(faint));
    });
    ui.label(
        egui::RichText::new("centola-cli runs the same backend headlessly for automation.")
            .size(11.0)
            .color(palette.text_faint),
    );
    if show_close {
        ui.add_space(4.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if controls::secondary_button(ui, "Close").clicked() {
                *close = true;
            }
        });
    }
}
fn link(ui: &mut egui::Ui, text: &str, url: &str) {
    ui.hyperlink_to(egui::RichText::new(text).size(11.0), url);
}
