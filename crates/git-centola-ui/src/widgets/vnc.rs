//! A VNC viewer widget backed by the `vnc-rs` client engine.
//!
//! The viewer runs the VNC connection on a dedicated thread with its own Tokio
//! runtime, so it works from the synchronous `eframe` UI. Events from the
//! client update a local framebuffer; the UI uploads the framebuffer to an
//! egui texture and forwards mouse and keyboard input back to the VNC server.

use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use eframe::egui::{self, Color32, ColorImage, Event, Key, PointerButton, Pos2, Rect, Sense, Vec2};
use tokio::net::TcpStream;
use tokio::sync::mpsc::{self, UnboundedSender};
use vnc::{PixelFormat, Rect as VncRect, VncConnector, VncEncoding, VncEvent, X11Event};

/// One command sent from the UI to the VNC connection thread.
enum VncCommand {
    Input(X11Event),
    Close,
}

/// Shared framebuffer state written by the VNC thread and read by the UI.
enum Shared {
    Empty,
    Frame(Frame),
    Error(String),
}

struct Frame {
    width: usize,
    height: usize,
    /// Pixels in `0x00RRGGBB` order after conversion from the server's BGRA.
    pixels: Vec<u32>,
    dirty: bool,
}

impl Shared {
    fn clear(&mut self) {
        *self = Self::Empty;
    }
}

pub struct VncViewer {
    host: String,
    port: u16,
    shared: Arc<Mutex<Shared>>,
    commands: Option<UnboundedSender<VncCommand>>,
    thread: Option<JoinHandle<()>>,
    texture: Option<egui::TextureHandle>,
    texture_size: [usize; 2],
    /// Last pointer position sent, so repeated moves are not re-sent.
    last_pointer: Option<(u16, u16, u8)>,
    /// Buttons currently held, as the RFB button mask.
    buttons: u8,
    focused: bool,
    status: Option<String>,
}

impl std::fmt::Debug for VncViewer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VncViewer")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("connected", &self.is_connected())
            .finish()
    }
}

impl VncViewer {
    pub fn new(host: impl Into<String>, port: u16) -> Self {
        Self {
            host: host.into(),
            port,
            shared: Arc::new(Mutex::new(Shared::Empty)),
            commands: None,
            thread: None,
            texture: None,
            texture_size: [0, 0],
            last_pointer: None,
            buttons: 0,
            focused: false,
            status: None,
        }
    }

    /// Whether a connection thread is running.
    pub fn is_connected(&self) -> bool {
        self.commands.is_some()
    }

    /// Start the connection thread if it is not already running.
    pub fn connect(&mut self) {
        if self.commands.is_some() {
            return;
        }
        if let Ok(mut shared) = self.shared.lock() {
            shared.clear();
        }
        self.status = Some(format!("Connecting to {}:{}…", self.host, self.port));
        let shared = Arc::clone(&self.shared);
        let host = self.host.clone();
        let port = self.port;
        let (tx, mut rx) = mpsc::unbounded_channel::<VncCommand>();
        self.commands = Some(tx);
        self.thread = Some(thread::spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    set_error(&shared, format!("VNC runtime failed: {error}"));
                    return;
                }
            };
            runtime.block_on(async move {
                match connect(&host, port).await {
                    Ok(client) => run_client(client, &shared, &mut rx).await,
                    Err(error) => set_error(&shared, error),
                }
            });
        }));
    }

    /// Stop the connection thread and drop the texture.
    pub fn disconnect(&mut self) {
        if let Some(tx) = self.commands.take() {
            let _ = tx.send(VncCommand::Close);
        }
        self.thread = None;
        self.texture = None;
        self.texture_size = [0, 0];
        self.last_pointer = None;
        self.buttons = 0;
    }

    /// Reconnect from scratch when the user asks to retry.
    pub fn reconnect(&mut self) {
        self.disconnect();
        self.connect();
    }

    fn send(&self, event: X11Event) {
        if let Some(tx) = &self.commands {
            let _ = tx.send(VncCommand::Input(event));
        }
    }

    /// Connect on first use, then pull the latest frame and render the
    /// desktop, forwarding mouse and keyboard input to the VNC server.
    pub fn show(&mut self, ui: &mut egui::Ui) {
        if self.commands.is_none() && self.texture.is_none() && self.status.is_none() {
            self.connect();
        }
        self.pump(ui);
        ui.horizontal(|ui| {
            if ui
                .button(if self.commands.is_some() {
                    "Reconnect"
                } else {
                    "Connect"
                })
                .clicked()
            {
                self.reconnect();
            }
            if let Some(status) = &self.status {
                ui.weak(status);
            } else if let Some(texture) = &self.texture {
                let size = texture.resolution_vec2();
                ui.weak(format!(
                    "{}×{}  (click to capture keyboard)",
                    size.x as usize, size.y as usize
                ));
            }
        });
        ui.add_space(4.0);

        let Some(texture) = &self.texture else {
            if self.commands.is_some() {
                ui.weak("Waiting for the VNC desktop…");
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            } else {
                ui.weak("Not connected. Start an agent run, then Connect.");
            }
            return;
        };

        // Fit the framebuffer into the available space while keeping its
        // aspect ratio; the scale is used to map pointer positions back.
        let native = texture.resolution_vec2();
        let display = fit_rect(ui.available_size(), native);
        let (rect, response) = ui.allocate_exact_size(display, Sense::click_and_drag());
        ui.painter().image(
            texture.id(),
            rect,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        if response.clicked() || response.drag_started() {
            response.request_focus();
            self.focused = true;
        }
        if !self.focused {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        } else {
            ui.ctx().request_repaint();
        }

        let to_frame = |pos: Pos2, rect: Rect| -> Option<(u16, u16)> {
            if !rect.contains(pos) {
                return None;
            }
            let x = ((pos.x - rect.left()) / rect.width().max(1.0) * native.x)
                .floor()
                .clamp(0.0, (native.x - 1.0).max(0.0)) as u16;
            let y = ((pos.y - rect.top()) / rect.height().max(1.0) * native.y)
                .floor()
                .clamp(0.0, (native.y - 1.0).max(0.0)) as u16;
            Some((x, y))
        };

        // Pointer motion.
        if let Some(pos) = ui.ctx().pointer_interact_pos()
            && let Some((x, y)) = to_frame(pos, rect)
        {
            let next = (x, y, self.buttons);
            if self.last_pointer != Some(next) {
                self.last_pointer = Some(next);
                self.send(X11Event::PointerEvent((x, y, self.buttons).into()));
            }
        }
        // Buttons: RFB bit 0 = left, 1 = middle, 2 = right; scroll 3 = up, 4 = down.
        for (button, mask) in [
            (PointerButton::Primary, 1u8),
            (PointerButton::Middle, 2),
            (PointerButton::Secondary, 4),
        ] {
            if response.dragged_by(button) {
                self.buttons |= mask;
            }
            if ui.input(|input| input.pointer.button_pressed(button))
                && let Some(pos) = ui.ctx().pointer_interact_pos()
                && let Some((x, y)) = to_frame(pos, rect)
            {
                self.buttons |= mask;
                self.last_pointer = Some((x, y, self.buttons));
                self.send(X11Event::PointerEvent((x, y, self.buttons).into()));
            }
            if ui.input(|input| input.pointer.button_released(button))
                && let Some((x, y, _)) = self.last_pointer
            {
                self.buttons &= !mask;
                self.last_pointer = Some((x, y, self.buttons));
                self.send(X11Event::PointerEvent((x, y, self.buttons).into()));
            }
        }
        let scroll = ui.input(|input| input.smooth_scroll_delta.y);
        if scroll.abs() > 0.0
            && let Some(pos) = ui.ctx().pointer_interact_pos()
            && let Some((x, y)) = to_frame(pos, rect)
        {
            let mask = if scroll > 0.0 { 8 } else { 16 };
            self.send(X11Event::PointerEvent((x, y, self.buttons | mask).into()));
            self.send(X11Event::PointerEvent((x, y, self.buttons).into()));
        }

        // Keyboard events while focused, consumed so egui shortcuts do not fire.
        if self.focused {
            let events: Vec<Event> = ui.input_mut(|input| {
                input
                    .events
                    .iter()
                    .filter(|event| {
                        matches!(event, Event::Key { .. } | Event::Text(_) | Event::Paste(_))
                    })
                    .cloned()
                    .collect()
            });
            for event in events {
                self.handle_key(&event);
                ui.input_mut(|input| {
                    input.events.retain(|candidate| candidate != &event);
                });
            }
        }
    }

    fn handle_key(&self, event: &Event) {
        match event {
            Event::Text(text) => {
                for ch in text.chars() {
                    if let Some(code) = keysym_for_char(ch) {
                        self.send(X11Event::KeyEvent((code, true).into()));
                        self.send(X11Event::KeyEvent((code, false).into()));
                    }
                }
            }
            Event::Paste(text) => {
                self.send(X11Event::CopyText(
                    text.chars().filter(|ch| (*ch as u32) < 256).collect(),
                ));
            }
            Event::Key {
                key,
                pressed,
                modifiers,
                ..
            } => {
                if let Some(code) = keysym_for_key(*key, modifiers) {
                    self.send(X11Event::KeyEvent((code, *pressed).into()));
                }
            }
            _ => {}
        }
    }

    /// Pull the latest frame or error from the connection thread and upload it.
    fn pump(&mut self, ui: &egui::Ui) {
        let update = {
            let mut shared = match self.shared.lock() {
                Ok(shared) => shared,
                Err(poisoned) => poisoned.into_inner(),
            };
            match &mut *shared {
                Shared::Frame(frame) if frame.dirty => {
                    frame.dirty = false;
                    Some(Ok((frame.width, frame.height, frame.pixels.clone())))
                }
                Shared::Error(message) => {
                    let message = message.clone();
                    *shared = Shared::Empty;
                    Some(Err(message))
                }
                _ => None,
            }
        };
        match update {
            Some(Ok((width, height, pixels))) => self.upload(ui, width, height, &pixels),
            Some(Err(error)) => {
                self.status = Some(error);
                self.commands = None;
            }
            None => {}
        }
        if self.commands.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
    }

    /// Upload a new frame to the viewer's texture.
    fn upload(&mut self, ui: &egui::Ui, width: usize, height: usize, pixels: &[u32]) {
        if width == 0 || height == 0 || pixels.len() != width * height {
            return;
        }
        let pixels: Vec<Color32> = pixels
            .iter()
            .map(|pixel| Color32::from_rgb((pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8))
            .collect();
        let image = ColorImage::new([width, height], pixels);
        let size = [width, height];
        match &mut self.texture {
            Some(texture) if self.texture_size == size => {
                texture.set(image, egui::TextureOptions::LINEAR);
            }
            slot => {
                *slot = Some(ui.ctx().load_texture(
                    "centola-vnc-framebuffer",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
                self.texture_size = size;
            }
        }
    }
}

impl Drop for VncViewer {
    fn drop(&mut self) {
        self.disconnect();
    }
}

fn set_error(shared: &Arc<Mutex<Shared>>, message: String) {
    if let Ok(mut guard) = shared.lock() {
        *guard = Shared::Error(message);
    }
}

async fn connect(host: &str, port: u16) -> Result<vnc::VncClient, String> {
    let stream = TcpStream::connect((host, port)).await.map_err(|error| {
        format!("cannot connect to the sandbox VNC server on {host}:{port}: {error}")
    })?;
    let client = VncConnector::new(stream)
        .set_auth_method(async move { Ok(String::new()) })
        .add_encoding(VncEncoding::Tight)
        .add_encoding(VncEncoding::Zrle)
        .add_encoding(VncEncoding::CopyRect)
        .add_encoding(VncEncoding::Raw)
        .allow_shared(true)
        .set_pixel_format(PixelFormat::bgra())
        .build()
        .map_err(|error| error.to_string())?
        .try_start()
        .await
        .map_err(|error| error.to_string())?
        .finish()
        .map_err(|error| error.to_string())?;
    Ok(client)
}

async fn run_client(
    client: vnc::VncClient,
    shared: &Arc<Mutex<Shared>>,
    commands: &mut mpsc::UnboundedReceiver<VncCommand>,
) {
    loop {
        // Input commands first: they are cheap and keep the desktop responsive.
        while let Ok(command) = commands.try_recv() {
            match command {
                VncCommand::Input(event) => {
                    if let Err(error) = client.input(event).await {
                        set_error(shared, format!("VNC input failed: {error}"));
                        let _ = client.close().await;
                        return;
                    }
                }
                VncCommand::Close => {
                    let _ = client.close().await;
                    return;
                }
            }
        }
        match tokio::time::timeout(Duration::from_millis(16), client.poll_event()).await {
            Ok(Ok(Some(event))) => apply_event(shared, event),
            Ok(Ok(None)) => {}
            Ok(Err(error)) => {
                set_error(shared, format!("VNC connection closed: {error}"));
                return;
            }
            Err(_) => {}
        }
        if let Err(error) = client.input(X11Event::Refresh).await {
            set_error(shared, format!("VNC refresh failed: {error}"));
            return;
        }
    }
}

fn apply_event(shared: &Arc<Mutex<Shared>>, event: VncEvent) {
    let Ok(mut guard) = shared.lock() else {
        return;
    };
    match event {
        VncEvent::SetResolution(screen) => {
            *guard = Shared::Frame(Frame {
                width: screen.width as usize,
                height: screen.height as usize,
                pixels: vec![0x00ff_ffff; screen.width as usize * screen.height as usize],
                dirty: true,
            });
        }
        VncEvent::RawImage(rect, data) => draw_rect(&mut guard, rect, &data),
        VncEvent::Copy(dst, src) => copy_rect(&mut guard, dst, src),
        VncEvent::SetCursor(_, _)
        | VncEvent::Bell
        | VncEvent::Text(_)
        | VncEvent::SetPixelFormat(_)
        | VncEvent::DesktopUpdate(_) => {}
        VncEvent::JpegImage(_, _) => {}
        VncEvent::Error(message) => *guard = Shared::Error(message),
        _ => {}
    }
}

fn draw_rect(shared: &mut Shared, rect: VncRect, data: &[u8]) {
    let Shared::Frame(frame) = shared else {
        return;
    };
    let stride = rect.width as usize * 4;
    if rect.x as usize + rect.width as usize > frame.width
        || rect.y as usize + rect.height as usize > frame.height
        || data.len() < stride * rect.height as usize
    {
        return;
    }
    for y in 0..rect.height as usize {
        let source = y * stride;
        let target = (rect.y as usize + y) * frame.width + rect.x as usize;
        for x in 0..rect.width as usize {
            let offset = source + x * 4;
            // BGRA on the wire, 0x00RRGGBB in the framebuffer.
            frame.pixels[target + x] =
                u32::from_le_bytes([data[offset], data[offset + 1], data[offset + 2], 0xff])
                    & 0x00ff_ffff;
        }
    }
    frame.dirty = true;
}

fn copy_rect(shared: &mut Shared, dst: VncRect, src: VncRect) {
    let Shared::Frame(frame) = shared else {
        return;
    };
    let mut buffer = Vec::with_capacity(src.width as usize * src.height as usize);
    for y in 0..src.height as usize {
        let row = (src.y as usize + y) * frame.width + src.x as usize;
        if row + src.width as usize > frame.pixels.len() {
            return;
        }
        buffer.extend_from_slice(&frame.pixels[row..row + src.width as usize]);
    }
    for y in 0..src.height as usize {
        let row = (dst.y as usize + y) * frame.width + dst.x as usize;
        if row + src.width as usize > frame.pixels.len() {
            return;
        }
        frame.pixels[row..row + src.width as usize]
            .copy_from_slice(&buffer[y * src.width as usize..(y + 1) * src.width as usize]);
    }
    frame.dirty = true;
}

/// RFB keysyms for the printable ASCII range.
fn keysym_for_char(ch: char) -> Option<u32> {
    let code = ch as u32;
    (0x20..0x7f).contains(&code).then_some(code)
}

fn keysym_for_key(key: Key, modifiers: &egui::Modifiers) -> Option<u32> {
    let shift = modifiers.shift;
    let code = match key {
        Key::Enter => 0xff0d,
        Key::Escape => 0xff1b,
        Key::Tab => 0xff09,
        Key::Backspace => 0xff08,
        Key::Delete => 0xffff,
        Key::Insert => 0xff63,
        Key::Home => 0xff50,
        Key::End => 0xff57,
        Key::PageUp => 0xff55,
        Key::PageDown => 0xff56,
        Key::ArrowLeft => 0xff51,
        Key::ArrowUp => 0xff52,
        Key::ArrowRight => 0xff53,
        Key::ArrowDown => 0xff54,
        Key::Space => 0x20,
        Key::Minus => {
            if shift {
                0x5f
            } else {
                0x2d
            }
        }
        Key::Plus | Key::Equals => {
            if shift {
                0x2b
            } else {
                0x3d
            }
        }
        Key::Comma => {
            if shift {
                0x3c
            } else {
                0x2c
            }
        }
        Key::Period => {
            if shift {
                0x3e
            } else {
                0x2e
            }
        }
        Key::Slash => {
            if shift {
                0x3f
            } else {
                0x2f
            }
        }
        Key::Semicolon => {
            if shift {
                0x3a
            } else {
                0x3b
            }
        }
        Key::Quote => {
            if shift {
                0x22
            } else {
                0x27
            }
        }
        Key::OpenBracket => {
            if shift {
                0x7b
            } else {
                0x5b
            }
        }
        Key::CloseBracket => {
            if shift {
                0x7d
            } else {
                0x5d
            }
        }
        Key::Backslash => {
            if shift {
                0x7c
            } else {
                0x5c
            }
        }
        Key::Backtick => {
            if shift {
                0x7e
            } else {
                0x60
            }
        }
        Key::F1 => 0xffbe,
        Key::F2 => 0xffbf,
        Key::F3 => 0xffc0,
        Key::F4 => 0xffc1,
        Key::F5 => 0xffc2,
        Key::F6 => 0xffc3,
        Key::F7 => 0xffc4,
        Key::F8 => 0xffc5,
        Key::F9 => 0xffc6,
        Key::F10 => 0xffc7,
        Key::F11 => 0xffc8,
        Key::F12 => 0xffc9,
        other => return printable_key(other, shift),
    };
    Some(code)
}

fn printable_key(key: Key, shift: bool) -> Option<u32> {
    let (plain, shifted) = match key {
        Key::Num0 => ('0', ')'),
        Key::Num1 => ('1', '!'),
        Key::Num2 => ('2', '@'),
        Key::Num3 => ('3', '#'),
        Key::Num4 => ('4', '$'),
        Key::Num5 => ('5', '%'),
        Key::Num6 => ('6', '^'),
        Key::Num7 => ('7', '&'),
        Key::Num8 => ('8', '*'),
        Key::Num9 => ('9', '('),
        Key::A => ('a', 'A'),
        Key::B => ('b', 'B'),
        Key::C => ('c', 'C'),
        Key::D => ('d', 'D'),
        Key::E => ('e', 'E'),
        Key::F => ('f', 'F'),
        Key::G => ('g', 'G'),
        Key::H => ('h', 'H'),
        Key::I => ('i', 'I'),
        Key::J => ('j', 'J'),
        Key::K => ('k', 'K'),
        Key::L => ('l', 'L'),
        Key::M => ('m', 'M'),
        Key::N => ('n', 'N'),
        Key::O => ('o', 'O'),
        Key::P => ('p', 'P'),
        Key::Q => ('q', 'Q'),
        Key::R => ('r', 'R'),
        Key::S => ('s', 'S'),
        Key::T => ('t', 'T'),
        Key::U => ('u', 'U'),
        Key::V => ('v', 'V'),
        Key::W => ('w', 'W'),
        Key::X => ('x', 'X'),
        Key::Y => ('y', 'Y'),
        Key::Z => ('z', 'Z'),
        _ => return None,
    };
    let ch = if shift { shifted } else { plain };
    Some(ch as u32)
}

/// The viewport rect helper used by tests and by the widget layout.
pub fn fit_rect(available: Vec2, native: Vec2) -> Vec2 {
    let scale = (available.x / native.x)
        .min(available.y / native.y)
        .min(1.0);
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    native * scale
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: usize, height: usize) -> Shared {
        Shared::Frame(Frame {
            width,
            height,
            pixels: vec![0; width * height],
            dirty: false,
        })
    }

    #[test]
    fn draw_rect_converts_bgra_to_rgb_pixels() {
        let mut shared = frame(4, 2);
        // One pixel BGRA (blue=0x11, green=0x22, red=0x33, alpha=0xff).
        let data = vec![0x11, 0x22, 0x33, 0xff];
        draw_rect(
            &mut shared,
            VncRect {
                x: 1,
                y: 1,
                width: 1,
                height: 1,
            },
            &data,
        );
        let Shared::Frame(frame) = shared else {
            panic!("frame");
        };
        assert_eq!(frame.pixels[4 + 1], 0x0033_2211);
        assert!(frame.dirty);
    }

    #[test]
    fn copy_rect_copies_pixels_within_the_frame() {
        let mut shared = frame(3, 2);
        draw_rect(
            &mut shared,
            VncRect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
            &[0x33, 0x22, 0x11, 0xff],
        );
        copy_rect(
            &mut shared,
            VncRect {
                x: 2,
                y: 1,
                width: 1,
                height: 1,
            },
            VncRect {
                x: 0,
                y: 0,
                width: 1,
                height: 1,
            },
        );
        let Shared::Frame(frame) = shared else {
            panic!("frame");
        };
        assert_eq!(frame.pixels[3 + 2], 0x0011_2233);
    }

    #[test]
    fn out_of_bounds_frames_are_ignored() {
        let mut shared = frame(2, 2);
        draw_rect(
            &mut shared,
            VncRect {
                x: 1,
                y: 1,
                width: 2,
                height: 2,
            },
            &[0u8; 16],
        );
        let Shared::Frame(frame) = shared else {
            panic!("frame");
        };
        assert!(frame.pixels.iter().all(|pixel| *pixel == 0));
    }

    #[test]
    fn special_keys_and_printable_keys_map_to_x11_keysyms() {
        let none = egui::Modifiers::NONE;
        assert_eq!(keysym_for_key(Key::Enter, &none), Some(0xff0d));
        assert_eq!(keysym_for_key(Key::ArrowLeft, &none), Some(0xff51));
        assert_eq!(keysym_for_key(Key::A, &none), Some('a' as u32));
        let shift = egui::Modifiers::SHIFT;
        assert_eq!(keysym_for_key(Key::A, &shift), Some('A' as u32));
        assert_eq!(keysym_for_key(Key::Minus, &shift), Some('_' as u32));
        assert_eq!(keysym_for_char('!'), Some('!' as u32));
        assert_eq!(keysym_for_char('\u{80}'), None);
    }

    #[test]
    fn fit_rect_keeps_aspect_ratio_and_never_upscales() {
        let fitted = fit_rect(Vec2::new(640.0, 400.0), Vec2::new(1280.0, 800.0));
        assert_eq!(fitted, Vec2::new(640.0, 400.0));
        let small = fit_rect(Vec2::new(2000.0, 2000.0), Vec2::new(320.0, 200.0));
        assert_eq!(small, Vec2::new(320.0, 200.0));
    }
}
