//! A VNC viewer widget backed by the `vnc-rs` client engine.
//!
//! The viewer runs the VNC connection on a dedicated thread with its own Tokio
//! runtime, so it works from the synchronous `eframe` UI. Events from the
//! client update a local framebuffer; the UI uploads the framebuffer to an
//! egui texture and forwards mouse and keyboard input back to the VNC server.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use eframe::egui::{self, Color32, ColorImage, Event, Key, PointerButton, Pos2, Rect, Sense, Vec2};
use tokio::net::TcpStream;
use tokio::sync::mpsc::{self, UnboundedSender};
use vnc::{PixelFormat, Rect as VncRect, VncConnector, VncEncoding, VncEvent, X11Event};

/// Bound connection setup and idle reads on the VNC thread so a vanished
/// sandbox cannot leave the viewer "connecting" forever.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(15);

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
    generation: u64,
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
    uploaded_generation: Option<u64>,
    /// Last pointer position sent, so repeated moves are not re-sent.
    last_pointer: Option<(u16, u16, u8)>,
    /// Buttons currently held, as the RFB button mask.
    buttons: u8,
    /// Keys held down on the server keyed by egui key, so the matching
    /// release is sent even if modifiers change, and losing focus does not
    /// leave keys stuck.
    keys_down: HashMap<Key, u32>,
    /// Modifier keys currently held on the server.
    modifiers: HeldModifiers,
    focused: bool,
    status: Option<String>,
}

/// The modifier keys forwarded as key down/up events to the VNC server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct HeldModifiers {
    shift: bool,
    ctrl: bool,
    alt: bool,
}

const KEY_SHIFT: u32 = 0xffe1;
const KEY_CONTROL: u32 = 0xffe3;
const KEY_ALT: u32 = 0xffe9;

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
            uploaded_generation: None,
            last_pointer: None,
            buttons: 0,
            keys_down: HashMap::new(),
            modifiers: HeldModifiers::default(),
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
        // Let the server know the user is no longer holding anything.
        self.release_all();
        if let Some(tx) = self.commands.take() {
            let _ = tx.send(VncCommand::Close);
        }
        self.thread = None;
        self.texture = None;
        self.texture_size = [0, 0];
        self.uploaded_generation = None;
        self.last_pointer = None;
        self.focused = false;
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
        if self.commands.is_some() {
            // Keep polling for frames while the connection is live, at the
            // desktop cadence when focused and a slower beat when idle.
            ui.ctx().request_repaint_after(if self.focused {
                Duration::from_millis(16)
            } else {
                Duration::from_millis(50)
            });
        }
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
                    "{}×{}  ({})",
                    size.x as usize,
                    size.y as usize,
                    if self.focused {
                        "keyboard captured"
                    } else {
                        "click to capture keyboard"
                    }
                ));
            }
        });
        ui.add_space(4.0);

        let Some((texture_id, native)) = self
            .texture
            .as_ref()
            .map(|texture| (texture.id(), texture.resolution_vec2()))
        else {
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
        let display = fit_rect(ui.available_size(), native);
        let (rect, response) = ui.allocate_exact_size(display, Sense::click_and_drag());
        ui.painter().image(
            texture_id,
            rect,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        // Any pointer button press over the viewer captures the keyboard, so
        // right- and middle-clicks work without a prior primary click.
        if response.contains_pointer() && ui.input(|input| input.pointer.any_pressed()) {
            response.request_focus();
        }
        // Repaint at the remote desktop's cadence only while focused; when idle
        // a slow poll is enough to notice a changed frame without burning CPU.
        if response.has_focus() {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        } else {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }

        // Map a UI position onto the framebuffer, clamping to its edges so a
        // drag that leaves the viewer still reaches the border.
        let to_frame = |pos: Pos2, rect: Rect| -> Option<(u16, u16)> {
            if native.x < 1.0 || native.y < 1.0 {
                return None;
            }
            let x = ((pos.x - rect.left()) / rect.width().max(1.0) * native.x)
                .floor()
                .clamp(0.0, native.x - 1.0) as u16;
            let y = ((pos.y - rect.top()) / rect.height().max(1.0) * native.y)
                .floor()
                .clamp(0.0, native.y - 1.0) as u16;
            Some((x, y))
        };

        // The pointer position over the viewer. egui only reports an "interact"
        // position where a button is held, so hovering uses `hover_pos`.
        let hover_pos = response
            .hovered()
            .then(|| ui.input(|input| input.pointer.hover_pos()))
            .flatten();
        let pointer_pos = response.interact_pointer_pos().or(hover_pos);
        let over = pointer_pos.filter(|pos| rect.contains(*pos));

        // Pointer motion: send while hovering the viewer, and keep sending
        // clamped positions while a button is held so drags reach the border.
        let dragging = if self.buttons != 0 { pointer_pos } else { None };
        if let Some(pos) = over.or(dragging)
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
            if ui.input(|input| input.pointer.button_pressed(button))
                && let Some(pos) = over
                && let Some((x, y)) = to_frame(pos, rect)
            {
                self.buttons |= mask;
                self.last_pointer = Some((x, y, self.buttons));
                self.send(X11Event::PointerEvent((x, y, self.buttons).into()));
            }
            if ui.input(|input| input.pointer.button_released(button)) && self.buttons & mask != 0 {
                let (x, y) = pointer_pos
                    .and_then(|pos| to_frame(pos, rect))
                    .or_else(|| self.last_pointer.map(|(x, y, _)| (x, y)))
                    .unwrap_or((0, 0));
                self.buttons &= !mask;
                self.last_pointer = Some((x, y, self.buttons));
                self.send(X11Event::PointerEvent((x, y, self.buttons).into()));
            }
        }
        let scroll = ui.input(|input| input.smooth_scroll_delta.y);
        if scroll.abs() > 0.0
            && let Some(pos) = over
            && let Some((x, y)) = to_frame(pos, rect)
        {
            // Keep the wheel for the remote desktop instead of scrolling the
            // panel holding the viewer.
            ui.ctx()
                .input_mut(|input| input.smooth_scroll_delta = Vec2::ZERO);
            let mask = if scroll > 0.0 { 8 } else { 16 };
            self.send(X11Event::PointerEvent((x, y, self.buttons | mask).into()));
            self.send(X11Event::PointerEvent((x, y, self.buttons).into()));
            self.last_pointer = Some((x, y, self.buttons));
        }

        // Keyboard events while the viewer has focus, consumed so egui
        // shortcuts do not fire and the remote desktop keeps them.
        let focused = response.has_focus();
        if self.focused && !focused {
            // Losing focus must not leave keys or buttons stuck on the server.
            self.release_all();
        }
        self.focused = focused;
        if focused {
            // Keep Tab and the arrow keys for the remote desktop instead of
            // moving egui focus.
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
            // Forward modifier changes first so a shortcut such as Ctrl+C
            // sends the modifier down before the key.
            let modifiers = ui.input(|input| input.modifiers);
            self.update_modifiers(&modifiers);
            // Release keys whose up event went to another widget.
            self.sync_held_keys(ui);
            let events: Vec<Event> = ui.input_mut(|input| {
                let mut events = Vec::new();
                input.events.retain(|event| {
                    let consumed = matches!(
                        event,
                        Event::Key { .. }
                            | Event::Text(_)
                            | Event::Paste(_)
                            | Event::Copy
                            | Event::Cut
                    );
                    if consumed {
                        events.push(event.clone());
                    }
                    !consumed
                });
                events
            });
            for event in events {
                self.handle_key(&event);
            }
        }
    }

    fn handle_key(&mut self, event: &Event) {
        match event {
            Event::Text(text) => {
                // Alt+key is a shortcut on Linux, not text; the key event
                // carries it. Non-ASCII text (macOS Option combos) is kept.
                if self.modifiers.alt && !self.modifiers.ctrl && text.is_ascii() {
                    return;
                }
                for ch in text.chars() {
                    if let Some(code) = keysym_for_char(ch) {
                        self.tap_key(code);
                    }
                }
            }
            Event::Paste(text) => {
                self.send(X11Event::CopyText(
                    text.chars().filter(|ch| (*ch as u32) < 256).collect(),
                ));
                // egui turns the paste shortcut into `Event::Paste` instead of a
                // key event, so send the Ctrl+V (or Cmd+V) the remote app expects.
                self.tap_shortcut('v' as u32);
            }
            Event::Copy => self.tap_shortcut('c' as u32),
            Event::Cut => self.tap_shortcut('x' as u32),
            Event::Key {
                key,
                pressed,
                modifiers,
                ..
            } => {
                // With a command modifier the remote app interprets the key
                // with the modifiers we already forwarded, so use the unshifted
                // symbol (Ctrl+Shift+Z sends 'z' with Ctrl and Shift held).
                let command = modifiers.ctrl || modifiers.alt || modifiers.command;
                let alt_gr = modifiers.ctrl && modifiers.alt;
                let symbol_modifiers = if command {
                    egui::Modifiers::NONE
                } else {
                    *modifiers
                };
                // Printable keys arrive as `Event::Text`; only forward them as
                // key down/up when a command modifier makes them a shortcut.
                let Some(code) = keysym_for_key(*key, &symbol_modifiers) else {
                    return;
                };
                if *pressed {
                    if is_text_key(*key, modifiers.shift) && (!command || alt_gr) {
                        return;
                    }
                    // Repeated presses while a key is held arrive as more press
                    // events; forward them so the remote app auto-repeats.
                    self.keys_down.insert(*key, code);
                    self.send(X11Event::KeyEvent((code, true).into()));
                } else if let Some(code) = self.keys_down.remove(key) {
                    self.send(X11Event::KeyEvent((code, false).into()));
                }
            }
            _ => {}
        }
    }

    /// Release keys whose physical key is no longer held. A release can be
    /// missed when the viewer was not focused or not on screen for the event.
    fn sync_held_keys(&mut self, ui: &egui::Ui) {
        let released: Vec<(Key, u32)> = self
            .keys_down
            .iter()
            .filter(|(key, _)| !ui.input(|input| input.key_down(**key)))
            .map(|(key, code)| (*key, *code))
            .collect();
        for (key, code) in released {
            self.keys_down.remove(&key);
            self.send(X11Event::KeyEvent((code, false).into()));
        }
    }

    /// Send a complete key press and release for a character.
    fn tap_key(&mut self, code: u32) {
        self.send(X11Event::KeyEvent((code, true).into()));
        self.send(X11Event::KeyEvent((code, false).into()));
    }

    /// Send a shortcut with the control modifier, pressing it only when it is
    /// not already held on the server.
    fn tap_shortcut(&mut self, code: u32) {
        if self.modifiers.ctrl {
            self.tap_key(code);
        } else {
            self.send(X11Event::KeyEvent((KEY_CONTROL, true).into()));
            self.tap_key(code);
            self.send(X11Event::KeyEvent((KEY_CONTROL, false).into()));
        }
    }

    /// Forward modifier key presses and releases so shortcuts reach the server.
    /// The sandbox desktop is Linux, so the command key (Cmd on macOS) is sent
    /// as control.
    fn update_modifiers(&mut self, modifiers: &egui::Modifiers) {
        // Some window systems report AltGr as Ctrl+Alt; it types a character
        // rather than a shortcut, so it must not stay held for the text keysym.
        let alt_gr = modifiers.ctrl && modifiers.alt;
        let next = HeldModifiers {
            shift: modifiers.shift,
            ctrl: (modifiers.ctrl || modifiers.command || modifiers.mac_cmd) && !alt_gr,
            alt: modifiers.alt && !alt_gr,
        };
        let current = std::mem::replace(&mut self.modifiers, next);
        for (was, is, code) in [
            (current.shift, next.shift, KEY_SHIFT),
            (current.ctrl, next.ctrl, KEY_CONTROL),
            (current.alt, next.alt, KEY_ALT),
        ] {
            if was != is {
                self.send(X11Event::KeyEvent((code, is).into()));
            }
        }
    }

    /// Release every key, modifier and button still held on the server.
    fn release_all(&mut self) {
        let keys: Vec<u32> = self.keys_down.drain().map(|(_, code)| code).collect();
        for code in keys {
            self.send(X11Event::KeyEvent((code, false).into()));
        }
        let held = std::mem::take(&mut self.modifiers);
        for (is_held, code) in [
            (held.shift, KEY_SHIFT),
            (held.ctrl, KEY_CONTROL),
            (held.alt, KEY_ALT),
        ] {
            if is_held {
                self.send(X11Event::KeyEvent((code, false).into()));
            }
        }
        if self.buttons != 0 {
            let (x, y) = self.last_pointer.map(|(x, y, _)| (x, y)).unwrap_or((0, 0));
            self.buttons = 0;
            self.last_pointer = Some((x, y, 0));
            self.send(X11Event::PointerEvent((x, y, 0).into()));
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
                    if self.uploaded_generation == Some(frame.generation) {
                        None
                    } else {
                        Some(Ok((
                            frame.width,
                            frame.height,
                            frame.pixels.clone(),
                            frame.generation,
                        )))
                    }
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
            Some(Ok((width, height, pixels, generation))) => {
                self.status = None;
                self.uploaded_generation = Some(generation);
                self.upload(ui, width, height, &pixels);
                ui.ctx().request_repaint();
            }
            Some(Err(error)) => {
                self.release_all();
                self.focused = false;
                self.status = Some(error);
                self.commands = None;
            }
            None => {}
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
    let stream = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect((host, port)))
        .await
        .map_err(|_| format!("timed out connecting to the sandbox VNC server on {host}:{port}"))?
        .map_err(|error| {
            format!("cannot connect to the sandbox VNC server on {host}:{port}: {error}")
        })?;
    let handshaken = VncConnector::new(stream)
        .set_auth_method(async move { Ok(String::new()) })
        .add_encoding(VncEncoding::Tight)
        .add_encoding(VncEncoding::Zrle)
        .add_encoding(VncEncoding::CopyRect)
        .add_encoding(VncEncoding::Raw)
        .allow_shared(true)
        .set_pixel_format(PixelFormat::bgra())
        .build()
        .map_err(|error| error.to_string())?;
    let connected = tokio::time::timeout(CONNECT_TIMEOUT, handshaken.try_start())
        .await
        .map_err(|_| format!("timed out completing the VNC handshake with {host}:{port}"))?
        .map_err(|error| error.to_string())?;
    let client = connected.finish().map_err(|error| error.to_string())?;
    Ok(client)
}

/// Frame pacing for framebuffer update requests: one incremental refresh per
/// frame at most, so the input queue is not flooded with refresh messages that
/// would delay or drop mouse and keyboard events.
const FRAME_INTERVAL: Duration = Duration::from_millis(16);

async fn run_client(
    client: vnc::VncClient,
    shared: &Arc<Mutex<Shared>>,
    commands: &mut mpsc::UnboundedReceiver<VncCommand>,
) {
    let mut next_refresh = tokio::time::Instant::now();
    loop {
        // Input commands first: they are cheap and keep the desktop responsive.
        while let Ok(command) = commands.try_recv() {
            if !handle_command(&client, shared, command).await {
                return;
            }
        }
        // `poll_event` only checks the queue and returns `None` immediately, so
        // wait for the next frame when it is empty instead of spinning. A queued
        // input command wakes the wait at once so pointer motion and keys are
        // sent ahead of the refresh cadence.
        match client.poll_event().await {
            Ok(Some(event)) => apply_event(shared, event),
            Ok(None) => {
                tokio::select! {
                    biased;
                    // Check the frame deadline first so a steady stream of input
                    // commands cannot starve framebuffer updates.
                    _ = tokio::time::sleep_until(next_refresh) => {
                        next_refresh = tokio::time::Instant::now() + FRAME_INTERVAL;
                        match tokio::time::timeout(READ_TIMEOUT, client.input(X11Event::Refresh)).await {
                            Ok(Ok(())) => {}
                            Ok(Err(error)) => {
                                set_error(shared, format!("VNC refresh failed: {error}"));
                                return;
                            }
                            Err(_) => {
                                set_error(
                                    shared,
                                    format!(
                                        "VNC server stopped responding for {} seconds",
                                        READ_TIMEOUT.as_secs()
                                    ),
                                );
                                return;
                            }
                        }
                    }
                    command = commands.recv() => {
                        let Some(command) = command else {
                            let _ = client.close().await;
                            return;
                        };
                        if !handle_command(&client, shared, command).await {
                            return;
                        }
                    }
                }
            }
            Err(error) => {
                set_error(shared, format!("VNC connection closed: {error}"));
                return;
            }
        }
    }
}

/// Apply one queued UI command. Returns `false` when the connection thread
/// should stop (close requested, channel dropped, or input failed).
async fn handle_command(
    client: &vnc::VncClient,
    shared: &Arc<Mutex<Shared>>,
    command: VncCommand,
) -> bool {
    match command {
        VncCommand::Input(event) => {
            if let Err(error) = client.input(event).await {
                set_error(shared, format!("VNC input failed: {error}"));
                let _ = client.close().await;
                return false;
            }
            true
        }
        VncCommand::Close => {
            let _ = client.close().await;
            false
        }
    }
}

fn apply_event(shared: &Arc<Mutex<Shared>>, event: VncEvent) {
    let Ok(mut guard) = shared.lock() else {
        return;
    };
    match event {
        VncEvent::SetResolution(screen) => {
            let generation = match &*guard {
                Shared::Frame(frame) => frame.generation.wrapping_add(1),
                _ => 1,
            };
            *guard = Shared::Frame(Frame {
                width: screen.width as usize,
                height: screen.height as usize,
                pixels: vec![0x00ff_ffff; screen.width as usize * screen.height as usize],
                dirty: true,
                generation,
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
    frame.generation = frame.generation.wrapping_add(1);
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
    frame.generation = frame.generation.wrapping_add(1);
}

/// RFB keysyms for printable characters: ASCII and Latin-1 map to the same
/// code point, and anything above uses the X11 Unicode keysym range.
fn keysym_for_char(ch: char) -> Option<u32> {
    let code = ch as u32;
    if (0x20..0x7f).contains(&code) || (0xa0..=0xff).contains(&code) {
        Some(code)
    } else if code >= 0x100 {
        Some(0x0100_0000 | code)
    } else {
        None
    }
}

/// Whether `Event::Text` carries this key's character, so key down/up events
/// are only needed for shortcuts and non-printing keys.
fn is_text_key(key: Key, shift: bool) -> bool {
    matches!(
        key,
        Key::Space
            | Key::Minus
            | Key::Plus
            | Key::Equals
            | Key::Comma
            | Key::Period
            | Key::Slash
            | Key::Semicolon
            | Key::Quote
            | Key::OpenBracket
            | Key::CloseBracket
            | Key::Backslash
            | Key::Backtick
    ) || printable_key(key, shift).is_some()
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
            generation: 0,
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
    }

    #[test]
    fn latin1_and_unicode_chars_map_to_x11_keysyms() {
        assert_eq!(keysym_for_char('é'), Some(0xe9));
        assert_eq!(keysym_for_char('€'), Some(0x0100_20ac));
        assert_eq!(keysym_for_char('\u{80}'), None);
        assert_eq!(keysym_for_char('\u{9f}'), None);
    }

    #[test]
    fn printable_keys_are_left_to_text_events() {
        assert!(is_text_key(Key::A, false));
        assert!(is_text_key(Key::Num1, true));
        assert!(is_text_key(Key::Space, false));
        assert!(is_text_key(Key::Minus, false));
        assert!(!is_text_key(Key::Enter, false));
        assert!(!is_text_key(Key::ArrowLeft, false));
        assert!(!is_text_key(Key::Tab, false));
    }

    /// A simplified view of the events the viewer sends to the VNC thread.
    #[derive(Debug, PartialEq)]
    enum Sent {
        Key(u32, bool),
        Pointer(u16, u16, u8),
        Text(String),
    }

    fn channel_viewer() -> (VncViewer, mpsc::UnboundedReceiver<VncCommand>) {
        let mut viewer = VncViewer::new("127.0.0.1", 5900);
        let (tx, rx) = mpsc::unbounded_channel();
        viewer.commands = Some(tx);
        (viewer, rx)
    }

    fn sent(rx: &mut mpsc::UnboundedReceiver<VncCommand>) -> Vec<Sent> {
        let mut out = Vec::new();
        while let Ok(command) = rx.try_recv() {
            if let VncCommand::Input(event) = command {
                match event {
                    X11Event::KeyEvent(key) => out.push(Sent::Key(key.keycode, key.down)),
                    X11Event::PointerEvent(mouse) => out.push(Sent::Pointer(
                        mouse.position_x,
                        mouse.position_y,
                        mouse.bottons,
                    )),
                    X11Event::CopyText(text) => out.push(Sent::Text(text)),
                    _ => {}
                }
            }
        }
        out
    }

    fn key_event(key: Key, pressed: bool, modifiers: egui::Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn text_is_sent_as_key_press_and_release() {
        let (mut viewer, mut rx) = channel_viewer();
        viewer.handle_key(&Event::Text("a!".to_owned()));
        assert_eq!(
            sent(&mut rx),
            vec![
                Sent::Key('a' as u32, true),
                Sent::Key('a' as u32, false),
                Sent::Key('!' as u32, true),
                Sent::Key('!' as u32, false),
            ]
        );
    }

    #[test]
    fn printable_keys_without_a_command_modifier_are_not_duplicated() {
        let (mut viewer, mut rx) = channel_viewer();
        viewer.handle_key(&key_event(Key::A, true, egui::Modifiers::NONE));
        viewer.handle_key(&key_event(Key::A, false, egui::Modifiers::NONE));
        assert!(sent(&mut rx).is_empty());
    }

    #[test]
    fn shortcuts_send_key_down_and_release_the_pressed_keysym() {
        let (mut viewer, mut rx) = channel_viewer();
        viewer.update_modifiers(&egui::Modifiers::CTRL);
        assert_eq!(sent(&mut rx), vec![Sent::Key(KEY_CONTROL, true)]);

        viewer.handle_key(&key_event(Key::C, true, egui::Modifiers::CTRL));
        assert_eq!(sent(&mut rx), vec![Sent::Key('c' as u32, true)]);
        // The release arrives with Ctrl already up: the stored keysym is used.
        viewer.handle_key(&key_event(Key::C, false, egui::Modifiers::NONE));
        assert_eq!(sent(&mut rx), vec![Sent::Key('c' as u32, false)]);

        viewer.update_modifiers(&egui::Modifiers::NONE);
        assert_eq!(sent(&mut rx), vec![Sent::Key(KEY_CONTROL, false)]);
    }

    #[test]
    fn ctrl_shift_shortcuts_send_the_unshifted_symbol() {
        let (mut viewer, mut rx) = channel_viewer();
        let modifiers = egui::Modifiers::CTRL.plus(egui::Modifiers::SHIFT);
        viewer.update_modifiers(&modifiers);
        let _ = sent(&mut rx);
        viewer.handle_key(&key_event(Key::Z, true, modifiers));
        // Ctrl+Shift+Z reaches the server as the 'z' keysym with Shift held,
        // not as the 'Z' keysym.
        assert_eq!(sent(&mut rx), vec![Sent::Key('z' as u32, true)]);
    }

    #[test]
    fn paste_sends_the_clipboard_and_ctrl_v() {
        let (mut viewer, mut rx) = channel_viewer();
        viewer.update_modifiers(&egui::Modifiers::CTRL);
        let _ = sent(&mut rx);
        viewer.handle_key(&Event::Paste("hi".to_owned()));
        assert_eq!(
            sent(&mut rx),
            vec![
                Sent::Text("hi".to_owned()),
                Sent::Key('v' as u32, true),
                Sent::Key('v' as u32, false),
            ]
        );
    }

    #[test]
    fn paste_presses_ctrl_when_it_is_not_already_held() {
        let (mut viewer, mut rx) = channel_viewer();
        viewer.handle_key(&Event::Paste("hi".to_owned()));
        assert_eq!(
            sent(&mut rx),
            vec![
                Sent::Text("hi".to_owned()),
                Sent::Key(KEY_CONTROL, true),
                Sent::Key('v' as u32, true),
                Sent::Key('v' as u32, false),
                Sent::Key(KEY_CONTROL, false),
            ]
        );
    }

    #[test]
    fn modifiers_are_forwarded_and_alt_gr_is_not_held() {
        let (mut viewer, mut rx) = channel_viewer();
        // The command key on macOS becomes control for the Linux desktop.
        viewer.update_modifiers(&egui::Modifiers::MAC_CMD);
        assert_eq!(sent(&mut rx), vec![Sent::Key(KEY_CONTROL, true)]);
        viewer.update_modifiers(&egui::Modifiers::NONE);
        assert_eq!(sent(&mut rx), vec![Sent::Key(KEY_CONTROL, false)]);
        // AltGr is reported as Ctrl+Alt but types a character; the text event
        // carries it, so no modifier may stay held.
        viewer.update_modifiers(&egui::Modifiers::CTRL.plus(egui::Modifiers::ALT));
        assert!(sent(&mut rx).is_empty());
        viewer.update_modifiers(&egui::Modifiers::NONE);
        assert!(sent(&mut rx).is_empty());
    }

    #[test]
    fn losing_focus_releases_held_keys_modifiers_and_buttons() {
        let (mut viewer, mut rx) = channel_viewer();
        viewer.update_modifiers(&egui::Modifiers::SHIFT);
        viewer.handle_key(&key_event(Key::ArrowLeft, true, egui::Modifiers::SHIFT));
        viewer.buttons = 1;
        viewer.last_pointer = Some((10, 20, 1));
        let _ = sent(&mut rx);

        viewer.release_all();
        assert_eq!(
            sent(&mut rx),
            vec![
                Sent::Key(0xff51, false),
                Sent::Key(KEY_SHIFT, false),
                Sent::Pointer(10, 20, 0),
            ]
        );
        assert!(viewer.keys_down.is_empty());
        assert_eq!(viewer.modifiers, HeldModifiers::default());
        assert_eq!(viewer.buttons, 0);
    }

    #[test]
    fn fit_rect_keeps_aspect_ratio_and_never_upscales() {
        let fitted = fit_rect(Vec2::new(640.0, 400.0), Vec2::new(1280.0, 800.0));
        assert_eq!(fitted, Vec2::new(640.0, 400.0));
        let small = fit_rect(Vec2::new(2000.0, 2000.0), Vec2::new(320.0, 200.0));
        assert_eq!(small, Vec2::new(320.0, 200.0));
    }

    #[test]
    fn hovering_and_clicking_the_viewer_forwards_mouse_and_captures_keyboard() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        let (viewer, mut rx) = channel_viewer();
        if let Ok(mut shared) = viewer.shared.lock() {
            *shared = frame(64, 48);
            if let Shared::Frame(frame) = &mut *shared {
                frame.dirty = true;
            }
        }
        let mut sent_events: Vec<Sent> = Vec::new();
        {
            let mut harness = Harness::builder()
                .with_size([400.0, 300.0])
                .allow_missing_glyphs()
                .build_ui_state(
                    |ui, viewer: &mut Option<VncViewer>| {
                        if let Some(viewer) = viewer.as_mut() {
                            viewer.show(ui);
                        }
                    },
                    Some(viewer),
                );
            harness.run_steps(2);

            // The framebuffer is drawn just below the viewer's top row.
            let top = harness
                .query_by_label("Reconnect")
                .expect("reconnect")
                .rect();
            let target = egui::pos2(top.left() + 20.0, top.bottom() + 12.0);

            harness.hover_at(target);
            harness.step();
            harness.run_steps(2);
            sent_events.extend(sent(&mut rx));
            assert!(
                sent_events
                    .iter()
                    .any(|event| matches!(event, Sent::Pointer(..))),
                "hovering over the viewer should send pointer motion, got {sent_events:?}"
            );
            assert!(
                !harness.state().as_ref().expect("viewer").focused,
                "hovering alone must not capture the keyboard"
            );

            // A click over the viewer captures the keyboard and sends the press.
            harness.drag_at(target);
            harness.step();
            harness.run_steps(2);
            sent_events.clear();
            sent_events.extend(sent(&mut rx));
            assert!(
                sent_events
                    .iter()
                    .any(|event| matches!(event, Sent::Pointer(_, _, mask) if mask & 1 != 0)),
                "pressing over the viewer should send a left button down, got {sent_events:?}"
            );
            assert!(
                harness.state().as_ref().expect("viewer").focused,
                "clicking the viewer captures the keyboard"
            );

            // With focus captured, text goes to the remote desktop.
            harness.event(egui::Event::Text("hi".to_owned()));
            harness.step();
            harness.run_steps(2);
            sent_events.clear();
            sent_events.extend(sent(&mut rx));
            assert!(
                sent_events
                    .iter()
                    .any(|event| matches!(event, Sent::Key(_, true))),
                "keyboard input should reach the server once captured, got {sent_events:?}"
            );
        }
    }
}
