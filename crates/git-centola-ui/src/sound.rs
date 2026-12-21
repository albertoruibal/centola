#[cfg(target_os = "macos")]
use std::process::{Command, Stdio};

#[cfg(target_os = "macos")]
fn spawn_detached(command: &mut Command) -> bool {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match command.spawn() {
        Ok(mut child) => {
            let _ = std::thread::Builder::new().spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(_) => false,
    }
}

#[cfg(target_os = "linux")]
pub fn play_agent_finished() {
    use std::path::Path;
    use std::process::{Command, Stdio};

    let _ = std::thread::Builder::new().spawn(|| {
        const SOUND_FILE: &str = "/usr/share/sounds/freedesktop/stereo/complete.oga";
        let mut commands = vec![{
            let mut command = Command::new("canberra-gtk-play");
            command.arg("--id=complete");
            command
        }];
        if Path::new(SOUND_FILE).is_file() {
            for player in ["paplay", "pw-play"] {
                let mut command = Command::new(player);
                command.arg(SOUND_FILE);
                commands.push(command);
            }
        }
        for command in &mut commands {
            command
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let Ok(mut child) = command.spawn() else {
                continue;
            };
            if child.wait().is_ok_and(|status| status.success()) {
                return;
            }
        }
    });
}

#[cfg(target_os = "macos")]
pub fn play_agent_finished() {
    spawn_detached(Command::new("afplay").arg("/System/Library/Sounds/Glass.aiff"));
}

#[cfg(target_os = "windows")]
pub fn play_agent_finished() {
    use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK;
    unsafe {
        let _ = MessageBeep(MB_ICONASTERISK);
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
pub fn play_agent_finished() {}
