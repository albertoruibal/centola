use std::env;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use alacritty_terminal::event::VoidListener;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, point_to_viewport, viewport_to_point};
use alacritty_terminal::vte::ansi::{Color, NamedColor, Processor};
use eframe::egui::{self, Align2, Color32, FontId, Sense, Stroke, StrokeKind, pos2, vec2};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::theme;

const DEFAULT_BACKGROUND: Color32 = Color32::from_rgb(16, 18, 24);
const DEFAULT_FOREGROUND: Color32 = Color32::from_rgb(220, 222, 228);
const MAX_OUTPUT_CHUNKS_PER_FRAME: usize = 64;
/// Bound queued PTY output in bytes so a noisy long-running shell applies
/// backpressure to the child instead of growing host memory without bound.
const MAX_QUEUED_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

struct TerminalSize {
    rows: usize,
    cols: usize,
}

impl Dimensions for TerminalSize {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

pub struct TerminalSession {
    term: Term<VoidListener>,
    parser: Processor,
    writer: Box<dyn Write + Send>,
    child: Option<Box<dyn Child + Send + Sync>>,
    master: Box<dyn MasterPty + Send>,
    output: mpsc::Receiver<Vec<u8>>,
    queued_output: Arc<std::sync::atomic::AtomicUsize>,
    reader_stop: Arc<AtomicBool>,
    reader_thread: Option<JoinHandle<()>>,
    rows: usize,
    cols: usize,
}

impl TerminalSession {
    pub fn spawn(cwd: &Path, rows: usize, cols: usize) -> Result<Self, String> {
        Self::spawn_with_wake(cwd, rows, cols, || {})
    }

    pub fn spawn_with_wake(
        cwd: &Path,
        rows: usize,
        cols: usize,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        let rows = rows.max(1);
        let cols = cols.max(2);
        let pty_system = native_pty_system();
        let pty_size = PtySize {
            rows: rows as u16,
            cols: cols as u16,
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = pty_system
            .openpty(pty_size)
            .map_err(|error| error.to_string())?;

        let mut command = CommandBuilder::new(default_shell());
        command.cwd(cwd);
        command.env("TERM", "xterm-256color");
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| error.to_string())?;
        drop(pair.slave);

        let mut reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| error.to_string())?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|error| error.to_string())?;

        let (tx, output) = mpsc::channel();
        let queued_output = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let reader_queued = Arc::clone(&queued_output);
        let reader_stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&reader_stop);
        let reader_thread = thread::spawn(move || {
            let mut buffer = [0_u8; 8192];
            loop {
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        let chunk = buffer[..count].to_vec();
                        let length = chunk.len();
                        while reader_queued.load(Ordering::Relaxed) >= MAX_QUEUED_OUTPUT_BYTES {
                            if thread_stop.load(Ordering::Relaxed) {
                                return;
                            }
                            thread::sleep(std::time::Duration::from_millis(5));
                        }
                        if tx.send(chunk).is_err() {
                            break;
                        }
                        reader_queued.fetch_add(length, Ordering::Relaxed);
                        wake();
                    }
                    Err(_) => break,
                }
            }
            wake();
        });

        let size = TerminalSize { rows, cols };
        let term = Term::new(
            Config {
                scrolling_history: 5_000,
                ..Config::default()
            },
            &size,
            VoidListener,
        );

        Ok(Self {
            term,
            parser: Processor::new(),
            writer,
            child: Some(child),
            master: pair.master,
            output,
            queued_output,
            reader_stop,
            reader_thread: Some(reader_thread),
            rows,
            cols,
        })
    }

    pub fn spawn_for_repo(
        cwd: &Path,
        common_dir: &Path,
        rows: usize,
        cols: usize,
    ) -> Result<Self, String> {
        Self::spawn_for_repo_with_wake(cwd, common_dir, rows, cols, || {})
    }

    pub fn spawn_for_repo_with_wake(
        cwd: &Path,
        common_dir: &Path,
        rows: usize,
        cols: usize,
        wake: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        let target = common_dir_of(cwd)
            .ok_or_else(|| format!("{} is not inside a git worktree", cwd.display()))?;
        let expected = common_dir
            .canonicalize()
            .unwrap_or_else(|_| common_dir.to_path_buf());
        if target != expected {
            return Err(format!(
                "{} does not belong to this repository",
                cwd.display()
            ));
        }
        Self::spawn_with_wake(cwd, rows, cols, wake)
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        if self.poll() {
            ui.ctx().request_repaint();
        }

        let font_id = FontId::monospace(12.0);
        let (cell_width, cell_height) = ui.ctx().fonts_mut(|fonts| {
            (
                fonts.glyph_width(&font_id, 'M').max(1.0),
                fonts.row_height(&font_id).max(1.0),
            )
        });
        let available = ui.available_size();
        let cols = ((available.x / cell_width).floor() as usize).max(2);
        let rows = ((available.y / cell_height).floor() as usize).max(1);
        self.resize(rows, cols);

        let desired = vec2(cols as f32 * cell_width, rows as f32 * cell_height);
        let (rect, response) = ui.allocate_exact_size(desired, Sense::click_and_drag());
        if response.clicked() || response.drag_started() {
            response.request_focus();
        }

        if response.hovered() {
            let scroll = ui.input(|input| input.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                let lines = (scroll / cell_height).round() as i32;
                if lines != 0 {
                    self.term.scroll_display(Scroll::Delta(lines));
                    // The terminal handled this wheel gesture; keep the
                    // enclosing panel from scrolling as well.
                    ui.ctx()
                        .input_mut(|input| input.smooth_scroll_delta = egui::Vec2::ZERO);
                }
            }
        }

        let display_offset = self.term.grid().display_offset();
        if response.drag_started()
            && let Some(pointer) = response.interact_pointer_pos()
            && let Some(point) = self.point_at(rect, pointer, cell_width, cell_height, rows, cols)
        {
            let point = viewport_to_point(display_offset, point);
            self.term.selection = Some(Selection::new(SelectionType::Simple, point, Side::Left));
        }
        if response.dragged()
            && let Some(pointer) = response.interact_pointer_pos()
            && let Some(point) = self.point_at(rect, pointer, cell_width, cell_height, rows, cols)
        {
            let point = viewport_to_point(display_offset, point);
            if let Some(selection) = self.term.selection.as_mut() {
                selection.update(point, Side::Right);
            }
        }

        if response.has_focus() {
            let copy = ui.input(|input| {
                input.modifiers.ctrl && input.modifiers.shift && input.key_pressed(egui::Key::C)
            });
            if copy {
                self.copy_selection(ui);
            } else {
                self.handle_input(ui);
            }
        }

        let mut copy = false;
        theme::context_menu(&response, |ui| {
            theme::menu_title(ui, "Terminal");
            if ui
                .add_enabled(self.term.selection.is_some(), egui::Button::new("Copy"))
                .clicked()
            {
                copy = true;
                ui.close();
            }
            if ui.button("Clear selection").clicked() {
                self.term.selection = None;
                ui.close();
            }
        });
        if copy {
            self.copy_selection(ui);
        }

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, DEFAULT_BACKGROUND);

        let cursor = point_to_viewport(display_offset, self.term.grid().cursor.point);
        let selection = self
            .term
            .selection
            .as_ref()
            .and_then(|selection| selection.to_range(&self.term));

        for indexed in self.term.grid().display_iter() {
            let point = indexed.point;
            let row = point.line.0 + display_offset as i32;
            if row < 0 || row >= rows as i32 {
                continue;
            }
            let col = point.column.0;
            if col >= cols {
                continue;
            }

            let cell = indexed.cell;
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER)
                || cell.flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }

            let mut foreground = color_to_color32(cell.fg, DEFAULT_FOREGROUND);
            let mut background = color_to_color32(cell.bg, DEFAULT_BACKGROUND);
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut foreground, &mut background);
            }

            let cell_rect = egui::Rect::from_min_size(
                pos2(
                    rect.left() + col as f32 * cell_width,
                    rect.top() + row as f32 * cell_height,
                ),
                vec2(cell_width, cell_height),
            );

            if background != DEFAULT_BACKGROUND {
                painter.rect_filled(cell_rect, 0.0, background);
            }
            if selection
                .as_ref()
                .is_some_and(|selection| selection.contains(point))
            {
                painter.rect_filled(
                    cell_rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(120, 170, 255, 90),
                );
            }
            if cursor.is_some_and(|cursor| cursor.line == row as usize && cursor.column.0 == col) {
                painter.rect_filled(
                    cell_rect,
                    0.0,
                    Color32::from_rgba_unmultiplied(255, 255, 255, 70),
                );
            }

            if cell.c != ' ' && cell.c != '\0' {
                painter.text(
                    cell_rect.min,
                    Align2::LEFT_TOP,
                    cell.c,
                    font_id.clone(),
                    foreground,
                );
            }
        }

        if let Some(cursor) = cursor
            && cursor.line < rows
            && cursor.column.0 < cols
        {
            let cursor_rect = egui::Rect::from_min_size(
                pos2(
                    rect.left() + cursor.column.0 as f32 * cell_width,
                    rect.top() + cursor.line as f32 * cell_height,
                ),
                vec2(cell_width, cell_height),
            );
            painter.rect_stroke(
                cursor_rect,
                0.0,
                Stroke::new(1.0, Color32::from_gray(220)),
                StrokeKind::Inside,
            );
        }
    }

    fn point_at(
        &self,
        rect: egui::Rect,
        pointer: egui::Pos2,
        cell_width: f32,
        cell_height: f32,
        rows: usize,
        cols: usize,
    ) -> Option<Point<usize>> {
        if !rect.contains(pointer) {
            return None;
        }
        let column = ((pointer.x - rect.left()) / cell_width).floor() as usize;
        let line = ((pointer.y - rect.top()) / cell_height).floor() as usize;
        if line >= rows || column >= cols {
            return None;
        }
        Some(Point::new(line, Column(column)))
    }

    fn copy_selection(&mut self, ui: &egui::Ui) {
        if let Some(text) = self.term.selection_to_string()
            && !text.is_empty()
        {
            ui.ctx().copy_text(text);
        }
    }

    pub fn poll(&mut self) -> bool {
        for _ in 0..MAX_OUTPUT_CHUNKS_PER_FRAME {
            match self.output.try_recv() {
                Ok(bytes) => {
                    self.queued_output.fetch_sub(bytes.len(), Ordering::Relaxed);
                    self.parser.advance(&mut self.term, &bytes);
                }
                Err(_) => return false,
            }
        }
        true
    }

    fn resize(&mut self, rows: usize, cols: usize) {
        if rows == self.rows && cols == self.cols {
            return;
        }
        self.term.resize(TerminalSize { rows, cols });
        let _ = self.master.resize(PtySize {
            rows: rows as u16,
            cols: cols as u16,
            pixel_width: 0,
            pixel_height: 0,
        });
        self.rows = rows;
        self.cols = cols;
    }

    fn write(&mut self, bytes: &[u8]) {
        let _ = self.writer.write_all(bytes);
        let _ = self.writer.flush();
    }

    fn handle_input(&mut self, ui: &egui::Ui) {
        let events = ui.input(|input| input.events.clone());
        for event in events {
            self.handle_event(&event);
        }
    }

    fn handle_event(&mut self, event: &egui::Event) {
        match event {
            egui::Event::Text(text) => self.write(text.as_bytes()),
            egui::Event::Paste(text) => self.write(text.as_bytes()),
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                let bytes: &[u8] = match key {
                    egui::Key::Enter => b"\r",
                    egui::Key::Backspace => b"\x7f",
                    egui::Key::Tab => b"\t",
                    egui::Key::Escape => b"\x1b",
                    egui::Key::ArrowUp => b"\x1b[A",
                    egui::Key::ArrowDown => b"\x1b[B",
                    egui::Key::ArrowRight => b"\x1b[C",
                    egui::Key::ArrowLeft => b"\x1b[D",
                    egui::Key::Home => b"\x1b[H",
                    egui::Key::End => b"\x1b[F",
                    egui::Key::PageUp => b"\x1b[5~",
                    egui::Key::PageDown => b"\x1b[6~",
                    egui::Key::Delete => b"\x1b[3~",
                    egui::Key::C if modifiers.ctrl => b"\x03",
                    egui::Key::D if modifiers.ctrl => b"\x04",
                    egui::Key::L if modifiers.ctrl => b"\x0c",
                    egui::Key::Z if modifiers.ctrl => b"\x1a",
                    _ => b"",
                };
                if !bytes.is_empty() {
                    self.write(bytes);
                }
            }
            _ => {}
        }
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        self.reader_stop.store(true, Ordering::Relaxed);
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            // Reap the child on a detached thread so it cannot become a zombie
            // and cannot block the UI while descendants keep the pty open.
            thread::spawn(move || {
                let _ = child.wait();
            });
        }
        // Killing the shell does not guarantee the pty closes: descendants such
        // as background jobs can keep the slave end open, so waiting for the
        // reader to hit EOF can block forever and freeze the UI. Detach the
        // reader thread instead of joining it.
        let _ = self.reader_thread.take();
    }
}

pub fn common_dir_of(path: &Path) -> Option<PathBuf> {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
        .output()
        .ok()?;
    if output.status.success() {
        let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if !value.is_empty() {
            let resolved = if Path::new(&value).is_absolute() {
                PathBuf::from(value)
            } else {
                path.join(value)
            };
            return resolved.canonicalize().ok();
        }
    }
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["rev-parse", "--git-common-dir"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if value.is_empty() {
        return None;
    }
    let resolved = if Path::new(&value).is_absolute() {
        PathBuf::from(value)
    } else {
        path.join(value)
    };
    resolved.canonicalize().ok()
}

fn default_shell() -> String {
    #[cfg(windows)]
    {
        env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_owned())
    }
    #[cfg(not(windows))]
    {
        env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_owned())
    }
}

fn color_to_color32(color: Color, default: Color32) -> Color32 {
    match color {
        Color::Spec(rgb) => Color32::from_rgb(rgb.r, rgb.g, rgb.b),
        Color::Indexed(index) => indexed_color(index),
        Color::Named(named) => named_color(named, default),
    }
}

fn named_color(color: NamedColor, default: Color32) -> Color32 {
    let index = color as usize;
    if index < 16 {
        return ANSI_COLORS[index];
    }
    match color {
        NamedColor::Foreground | NamedColor::BrightForeground => default,
        NamedColor::DimForeground => default.gamma_multiply(0.7),
        NamedColor::Background => DEFAULT_BACKGROUND,
        NamedColor::Cursor => Color32::from_gray(220),
        _ => default,
    }
}

fn indexed_color(index: u8) -> Color32 {
    if index < 16 {
        return ANSI_COLORS[index as usize];
    }
    if index < 232 {
        let index = index - 16;
        let r = index / 36;
        let g = (index % 36) / 6;
        let b = index % 6;
        let channel = |value: u8| if value == 0 { 0 } else { 55 + value * 40 };
        return Color32::from_rgb(channel(r), channel(g), channel(b));
    }
    let gray = 8 + (index - 232) * 10;
    Color32::from_gray(gray)
}

const ANSI_COLORS: [Color32; 16] = [
    Color32::from_rgb(40, 44, 52),
    Color32::from_rgb(224, 108, 117),
    Color32::from_rgb(152, 195, 121),
    Color32::from_rgb(229, 192, 123),
    Color32::from_rgb(97, 175, 239),
    Color32::from_rgb(198, 120, 221),
    Color32::from_rgb(86, 182, 194),
    Color32::from_rgb(200, 204, 212),
    Color32::from_rgb(92, 99, 112),
    Color32::from_rgb(255, 121, 121),
    Color32::from_rgb(180, 220, 150),
    Color32::from_rgb(255, 220, 150),
    Color32::from_rgb(130, 190, 255),
    Color32::from_rgb(230, 150, 255),
    Color32::from_rgb(120, 220, 230),
    Color32::from_rgb(240, 242, 248),
];

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::thread::sleep;
    #[cfg(unix)]
    use std::time::Duration;

    use super::*;

    #[cfg(unix)]
    fn terminal_text(session: &TerminalSession) -> String {
        session
            .term
            .grid()
            .display_iter()
            .map(|indexed| indexed.cell.c)
            .collect()
    }

    #[test]
    fn rejects_paths_outside_the_repository() {
        let directory = tempfile::tempdir().expect("tempdir");
        let result = TerminalSession::spawn_for_repo(
            directory.path(),
            &directory.path().join(".git"),
            10,
            80,
        );
        assert!(result.is_err());
    }

    #[cfg(unix)]
    #[test]
    fn dropping_a_session_does_not_wait_for_descendant_processes() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut session = TerminalSession::spawn(directory.path(), 10, 80).expect("terminal");
        session.write(b"sleep 5 &\r\n");
        sleep(Duration::from_millis(200));

        let (done, finished) = mpsc::channel();
        let _ = thread::spawn(move || {
            drop(session);
            let _ = done.send(());
        });
        assert!(
            finished.recv_timeout(Duration::from_secs(2)).is_ok(),
            "dropping the terminal blocked on a descendant process"
        );
    }

    #[cfg(unix)]
    #[test]
    fn paste_events_write_to_the_shell() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut session = TerminalSession::spawn(directory.path(), 10, 80).expect("terminal");
        session.handle_event(&egui::Event::Paste("CENTOLA_PASTE".to_owned()));

        let mut text = String::new();
        for _ in 0..100 {
            sleep(Duration::from_millis(50));
            session.poll();
            text = terminal_text(&session);
            if text.contains("CENTOLA_PASTE") {
                return;
            }
        }
        panic!("pasted text not received: {text:?}");
    }

    #[cfg(unix)]
    #[test]
    fn output_wakes_the_ui() {
        let directory = tempfile::tempdir().expect("tempdir");
        let (wake_tx, wake_rx) = mpsc::channel();
        let mut session = TerminalSession::spawn_with_wake(directory.path(), 10, 80, move || {
            let _ = wake_tx.send(());
        })
        .expect("terminal");
        while wake_rx.try_recv().is_ok() {}

        session.write(b"echo CENTOLA_WAKE\r\n");
        assert!(
            wake_rx.recv_timeout(Duration::from_secs(2)).is_ok(),
            "terminal output must wake the UI"
        );
    }

    #[cfg(unix)]
    #[test]
    fn reads_shell_output() {
        let directory = tempfile::tempdir().expect("tempdir");
        let mut session = TerminalSession::spawn(directory.path(), 10, 80).expect("terminal");
        session.write(b"echo CENTOLA_MARKER\r\n");

        let mut text = String::new();
        for _ in 0..100 {
            sleep(Duration::from_millis(50));
            session.poll();
            text = terminal_text(&session);
            if text.contains("CENTOLA_MARKER") {
                return;
            }
        }
        panic!("terminal output not received: {text:?}");
    }
}
