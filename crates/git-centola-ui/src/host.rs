use std::path::{Path, PathBuf};

use eframe::egui;
use git_centola_backend::AppPaths;
use single_instance::SingleInstance;

/// Wayland `app_id` and the base name of the installed `.desktop` entry.
pub const APP_ID: &str = "dev.centola.Centola";
pub const APP_NAME: &str = "centola";

/// Icon name referenced by the desktop entry and installed in the hicolor theme.
#[cfg(target_os = "linux")]
const ICON_NAME: &str = "centola";

/// The centola crab mark, embedded so a per-user desktop entry can be created
/// for builds that were not installed system-wide (development builds and bare
/// AppImages). The same file is installed by the packaging scripts.
#[cfg(target_os = "linux")]
const LOGO_SVG: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../packaging/linux/centola.svg"
));

/// A desktop entry that points at the running executable or AppImage.
#[cfg(target_os = "linux")]
fn desktop_entry(exec: &str) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Centola\n\
         GenericName=Git Client\n\
         Comment=Native Git client with graph, diff, terminal, and AI review\n\
         Exec={exec} %f\n\
         Icon={ICON_NAME}\n\
         Terminal=false\n\
         Categories=Development;RevisionControl;\n\
         Keywords=git;vcs;review;diff;\n\
         StartupNotify=true\n\
         StartupWMClass={APP_NAME}\n"
    )
}

/// Quote one argument for a desktop entry `Exec` key.
///
/// https://specifications.freedesktop.org/desktop-entry-spec/latest/exec-variables.html
#[cfg(target_os = "linux")]
fn quote_exec(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('"');
    for character in value.chars() {
        if matches!(character, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(character);
    }
    quoted.push('"');
    quoted
}

/// Register a per-user desktop entry and icon when no system-wide entry exists,
/// or when running from an AppImage.
///
/// On Wayland there is no per-window icon protocol: GNOME resolves the overview
/// and dock icon by matching the window's `app_id` (`dev.centola.Centola`)
/// to an installed `.desktop` file. A packaged install provides that entry, but
/// a development build or a bare AppImage installs nothing and therefore shows a
/// generic icon. Writing matching files under `XDG_DATA_HOME` fixes the lookup.
///
/// Best-effort: a missing icon must never prevent the app from starting.
#[cfg(target_os = "linux")]
pub fn integrate_desktop() {
    use std::fs;
    use std::process::{Command, Stdio};

    let appimage = std::env::var_os("APPIMAGE");
    if appimage.is_none() && desktop_entry_installed() {
        return;
    }

    let Some(data_home) = user_data_home() else {
        return;
    };
    let applications = data_home.join("applications");
    let icon_dir = data_home.join("icons/hicolor/scalable/apps");
    if fs::create_dir_all(&applications).is_err() || fs::create_dir_all(&icon_dir).is_err() {
        return;
    }

    let exec = match appimage {
        Some(path) => quote_exec(&path.to_string_lossy()),
        None => match std::env::current_exe() {
            Ok(path) => quote_exec(&path.to_string_lossy()),
            Err(_) => return,
        },
    };

    let icon_path = icon_dir.join(format!("{ICON_NAME}.svg"));
    if fs::write(&icon_path, LOGO_SVG).is_err() {
        return;
    }

    let entry = desktop_entry(&exec);
    let entry_path = applications.join(format!("{APP_ID}.desktop"));
    let unchanged = fs::read_to_string(&entry_path).is_ok_and(|existing| existing == entry);
    if !unchanged && fs::write(&entry_path, entry).is_err() {
        return;
    }

    let _ = Command::new("gtk-update-icon-cache")
        .args(["-f", "-t"])
        .arg(data_home.join("icons/hicolor"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("update-desktop-database")
        .arg(&applications)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Desktop integration is a no-op outside Linux.
#[cfg(not(target_os = "linux"))]
pub fn integrate_desktop() {}

/// The XDG data directory where per-user entries and icons are written.
#[cfg(target_os = "linux")]
fn user_data_home() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("XDG_DATA_HOME") {
        let path = PathBuf::from(path);
        if path.is_absolute() {
            return Some(path);
        }
    }
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(PathBuf::from(home).join(".local").join("share"))
}

/// Whether a system-wide desktop entry already exists for this app id.
///
/// Only `XDG_DATA_DIRS` is consulted; the per-user entry written by
/// [`integrate_desktop`] is refreshed on every launch so an icon change is
/// picked up without a reinstall.
#[cfg(target_os = "linux")]
fn desktop_entry_installed() -> bool {
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    data_dirs
        .split(':')
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .any(|dir| {
            dir.join("applications")
                .join(format!("{APP_ID}.desktop"))
                .is_file()
        })
}

/// Claim the process-wide single-instance lock.
///
/// Linux and Windows use the application id as an abstract socket / mutex name.
/// macOS needs a filesystem path, so the lock lives in the Centola state
/// directory. Errors are reported and treated as non-fatal: a broken lock should
/// never prevent the user from opening the application.
pub fn claim_single_instance(paths: &AppPaths) -> Option<SingleInstance> {
    let key = instance_key(paths);
    match SingleInstance::new(&key) {
        Ok(instance) => Some(instance),
        Err(error) => {
            eprintln!("centola: single-instance lock unavailable: {error}");
            None
        }
    }
}

fn instance_key(paths: &AppPaths) -> String {
    #[cfg(target_os = "macos")]
    {
        let _ = paths.ensure();
        paths
            .state_dir()
            .join("instance.lock")
            .to_string_lossy()
            .into_owned()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = paths;
        APP_ID.to_owned()
    }
}

/// The optional repository path passed as the first command-line argument.
pub fn initial_repository() -> Option<PathBuf> {
    let path = std::env::args_os().nth(1)?;
    let path = PathBuf::from(path);
    path.is_dir().then_some(path)
}

/// The directory a folder picker should start in: the last one used, if it
/// still exists.
fn picker_start_directory(last: Option<&Path>) -> Option<&Path> {
    last.filter(|directory| directory.is_dir())
}

fn pick_folder(title: &str, start_directory: Option<&Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(title);
    if let Some(directory) = picker_start_directory(start_directory) {
        dialog = dialog.set_directory(directory);
    }
    dialog.pick_folder()
}

/// Open a native folder picker for selecting a repository, starting in the
/// directory last used by the picker.
pub fn pick_repository_folder(start_directory: Option<&Path>) -> Option<PathBuf> {
    pick_folder("Open Git repository", start_directory)
}

/// Open a native folder picker for choosing where to initialize a repository,
/// starting in the directory last used by the picker.
pub fn pick_initialize_folder(start_directory: Option<&Path>) -> Option<PathBuf> {
    pick_folder("Initialize Git repository", start_directory)
}

/// Open a native file picker for selecting one or more images to attach.
pub fn pick_images() -> Option<Vec<PathBuf>> {
    rfd::FileDialog::new()
        .set_title("Attach images")
        .add_filter("Images", &["png", "jpg", "jpeg"])
        .pick_files()
}

/// Open a native save dialog for exporting a model log.
pub fn save_model_log(default_name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Save model log")
        .set_file_name(default_name)
        .add_filter("JSON", &["json"])
        .save_file()
}

/// Whether a link may be handed to the operating system.
///
/// Only the schemes Centola actually produces are accepted, so a malformed
/// or hostile forge response cannot launch an arbitrary handler.
pub fn is_openable_url(url: &str) -> bool {
    let url = url.trim();
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return false;
    }
    let Some(authority) = rest.strip_prefix("//") else {
        return false;
    };
    let host = authority.split(['/', '?', '#']).next().unwrap_or_default();
    !host.is_empty() && !host.contains(' ')
}

/// Hand an `http`/`https` URL to the platform's default browser.
pub fn open_external(ctx: &egui::Context, url: &str) -> bool {
    if !is_openable_url(url) {
        return false;
    }
    ctx.open_url(egui::OpenUrl::new_tab(url.trim()));
    true
}

/// Window icon painted from code so no platform-specific image loader is needed.
pub fn window_icon() -> egui::IconData {
    const SIZE: usize = 64;
    let mut rgba = vec![0_u8; SIZE * SIZE * 4];
    let background = [24, 27, 34, 255];
    let accent = [229, 72, 77, 255];
    let highlight = [255, 129, 119, 255];
    let eye = [255, 236, 236, 255];

    fill_rounded_rect(&mut rgba, SIZE, [4, 4, 56, 56], 14, background);

    let mut leg = |from: (f32, f32), to: (f32, f32)| {
        draw_line(&mut rgba, SIZE, from, to, 1.3, accent);
    };
    for (from, to) in [
        ((20.0, 32.0), (13.0, 25.0)),
        ((13.0, 25.0), (7.0, 22.0)),
        ((19.0, 36.0), (11.0, 31.0)),
        ((11.0, 31.0), (4.0, 29.0)),
        ((19.0, 40.0), (11.0, 44.0)),
        ((11.0, 44.0), (5.0, 47.0)),
        ((21.0, 44.0), (14.0, 51.0)),
        ((14.0, 51.0), (10.0, 56.0)),
        ((44.0, 32.0), (51.0, 25.0)),
        ((51.0, 25.0), (57.0, 22.0)),
        ((45.0, 36.0), (53.0, 31.0)),
        ((53.0, 31.0), (60.0, 29.0)),
        ((45.0, 40.0), (53.0, 44.0)),
        ((53.0, 44.0), (59.0, 47.0)),
        ((43.0, 44.0), (50.0, 51.0)),
        ((50.0, 51.0), (54.0, 56.0)),
    ] {
        leg(from, to);
    }

    for (from, to) in [
        ((21.0, 31.0), (15.0, 25.0)),
        ((15.0, 25.0), (11.0, 20.0)),
        ((11.0, 20.0), (6.0, 18.0)),
        ((11.0, 20.0), (9.0, 14.0)),
        ((43.0, 31.0), (49.0, 25.0)),
        ((49.0, 25.0), (53.0, 20.0)),
        ((53.0, 20.0), (58.0, 18.0)),
        ((53.0, 20.0), (55.0, 14.0)),
    ] {
        draw_line(&mut rgba, SIZE, from, to, 1.4, accent);
    }

    fill_ellipse(&mut rgba, SIZE, 32.0, 37.0, 15.0, 10.5, accent);
    fill_ellipse(&mut rgba, SIZE, 29.0, 33.0, 7.5, 3.4, highlight);
    draw_line(&mut rgba, SIZE, (27.0, 31.0), (25.0, 25.0), 1.0, accent);
    draw_line(&mut rgba, SIZE, (37.0, 31.0), (39.0, 25.0), 1.0, accent);
    for (cx, cy) in [(25.0, 24.0), (39.0, 24.0)] {
        fill_circle(&mut rgba, SIZE, cx, cy, 3.0, eye);
        fill_circle(&mut rgba, SIZE, cx, cy, 1.3, background);
    }

    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
}

fn fill_rounded_rect(
    rgba: &mut [u8],
    size: usize,
    [x, y, width, height]: [usize; 4],
    radius: usize,
    color: [u8; 4],
) {
    for py in y..(y + height).min(size) {
        for px in x..(x + width).min(size) {
            let dx = px.clamp(x + radius, x + width - radius - 1);
            let dy = py.clamp(y + radius, y + height - radius - 1);
            let ddx = px as f32 - dx as f32;
            let ddy = py as f32 - dy as f32;
            if ddx * ddx + ddy * ddy <= (radius * radius) as f32 {
                put(rgba, size, px, py, color);
            }
        }
    }
}

fn draw_line(
    rgba: &mut [u8],
    size: usize,
    from: (f32, f32),
    to: (f32, f32),
    width: f32,
    color: [u8; 4],
) {
    let steps = ((to.0 - from.0).abs().max((to.1 - from.1).abs()) * 2.0) as usize + 1;
    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        let x = from.0 + (to.0 - from.0) * t;
        let y = from.1 + (to.1 - from.1) * t;
        fill_circle(rgba, size, x, y, width, color);
    }
}

fn fill_ellipse(rgba: &mut [u8], size: usize, cx: f32, cy: f32, rx: f32, ry: f32, color: [u8; 4]) {
    let min_x = (cx - rx).floor().max(0.0) as usize;
    let max_x = (cx + rx).ceil().min((size - 1) as f32) as usize;
    let min_y = (cy - ry).floor().max(0.0) as usize;
    let max_y = (cy + ry).ceil().min((size - 1) as f32) as usize;
    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let dx = (px as f32 - cx) / rx;
            let dy = (py as f32 - cy) / ry;
            if dx * dx + dy * dy <= 1.0 {
                put(rgba, size, px, py, color);
            }
        }
    }
}

fn fill_circle(rgba: &mut [u8], size: usize, cx: f32, cy: f32, radius: f32, color: [u8; 4]) {
    let min_x = (cx - radius).floor().max(0.0) as usize;
    let max_x = (cx + radius).ceil().min((size - 1) as f32) as usize;
    let min_y = (cy - radius).floor().max(0.0) as usize;
    let max_y = (cy + radius).ceil().min((size - 1) as f32) as usize;
    let radius_sq = radius * radius;
    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let dx = px as f32 - cx;
            let dy = py as f32 - cy;
            if dx * dx + dy * dy <= radius_sq {
                put(rgba, size, px, py, color);
            }
        }
    }
}

fn put(rgba: &mut [u8], size: usize, x: usize, y: usize, color: [u8; 4]) {
    if x >= size || y >= size {
        return;
    }
    let index = (y * size + x) * 4;
    rgba[index..index + 4].copy_from_slice(&color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_urls_are_openable() {
        assert!(is_openable_url("https://gitlab.example.com/mr/1"));
        assert!(is_openable_url("HTTP://example.com"));
        assert!(!is_openable_url("file:///etc/passwd"));
        assert!(!is_openable_url("javascript:alert(1)"));
        assert!(!is_openable_url("https://"));
        assert!(!is_openable_url("not a url"));
    }

    #[test]
    fn picker_only_starts_in_an_existing_directory() {
        let directory = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            picker_start_directory(Some(directory.path())),
            Some(directory.path())
        );
        assert_eq!(
            picker_start_directory(Some(&directory.path().join("missing"))),
            None
        );
        assert_eq!(picker_start_directory(None), None);
    }

    #[test]
    fn icon_has_expected_buffer() {
        let icon = window_icon();
        assert_eq!(icon.width, 64);
        assert_eq!(icon.height, 64);
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
        assert!(icon.rgba.iter().any(|channel| *channel != 0));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn desktop_entry_matches_the_window() {
        let entry = desktop_entry("\"/opt/centola\"");
        assert!(entry.contains(&format!("Icon={ICON_NAME}")));
        assert!(entry.contains(&format!("StartupWMClass={APP_NAME}")));
        assert!(entry.contains("Exec=\"/opt/centola\" %f"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn exec_arguments_are_quoted() {
        assert_eq!(quote_exec("/usr/bin/centola"), "\"/usr/bin/centola\"");
        assert_eq!(quote_exec("/home/a b/centola"), "\"/home/a b/centola\"");
        assert_eq!(
            quote_exec("/tmp/$weird`name\""),
            "\"/tmp/\\$weird\\`name\\\"\""
        );
    }
}
