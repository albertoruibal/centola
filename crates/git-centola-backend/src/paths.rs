use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum PathError {
    #[error("could not determine the user home directory")]
    NoHome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    config_home: PathBuf,
    state_home: PathBuf,
    skills_dir: Option<PathBuf>,
}

impl AppPaths {
    pub fn discover() -> Result<Self, PathError> {
        Self::from_env(|key| env::var_os(key))
    }

    pub fn from_env<F>(mut get: F) -> Result<Self, PathError>
    where
        F: FnMut(&str) -> Option<OsString>,
    {
        let home = get("HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| {
                get("USERPROFILE")
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
                    .filter(|path| path.is_absolute())
            })
            .ok_or(PathError::NoHome)?;

        let config_home =
            absolute_env(&mut get, "XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        let state_home =
            absolute_env(&mut get, "XDG_STATE_HOME").unwrap_or_else(|| home.join(".local/state"));
        let skills_dir = absolute_env(&mut get, "CENTOLA_SKILLS_DIR");

        Ok(Self {
            config_home,
            state_home,
            skills_dir,
        })
    }

    pub fn from_roots(config_home: impl Into<PathBuf>, state_home: impl Into<PathBuf>) -> Self {
        Self {
            config_home: config_home.into(),
            state_home: state_home.into(),
            skills_dir: absolute_env(&mut |key| env::var_os(key), "CENTOLA_SKILLS_DIR"),
        }
    }

    pub fn config_dir(&self) -> PathBuf {
        self.config_home.join("centola")
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir().join("config.json")
    }

    pub fn sessions_dir(&self) -> PathBuf {
        self.config_dir().join("sessions")
    }

    pub fn skills_dir(&self) -> PathBuf {
        self.skills_dir
            .clone()
            .or_else(|| absolute_env(&mut |key| env::var_os(key), "CENTOLA_SKILLS_DIR"))
            .unwrap_or_else(|| self.config_dir().join("skills"))
    }

    pub fn state_dir(&self) -> PathBuf {
        self.state_home.join("centola")
    }

    pub fn log_dir(&self) -> PathBuf {
        self.state_dir().join("log")
    }

    pub fn worktrees_dir(&self) -> PathBuf {
        self.state_dir().join("worktrees")
    }

    pub fn ensure(&self) -> io::Result<()> {
        for directory in [
            self.config_dir(),
            self.sessions_dir(),
            self.skills_dir(),
            self.state_dir(),
            self.log_dir(),
        ] {
            fs::create_dir_all(&directory)?;
            restrict_permissions(&directory, 0o700)?;
        }
        Ok(())
    }
}

fn absolute_env<F>(get: &mut F, key: &str) -> Option<PathBuf>
where
    F: FnMut(&str) -> Option<OsString>,
{
    get(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// Restrict a created file or directory to an explicit Unix mode; a no-op elsewhere.
pub(crate) fn restrict_permissions(path: &Path, mode: u32) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn home_path() -> PathBuf {
        PathBuf::from("/home/test")
    }

    #[cfg(windows)]
    fn home_path() -> PathBuf {
        PathBuf::from(r"C:\Users\test")
    }

    #[test]
    fn honors_xdg_overrides() {
        let config_home = home_path().join("xdg").join("config");
        let state_home = home_path().join("xdg").join("state");
        let paths = AppPaths::from_env(|key| match key {
            "HOME" => Some(home_path().into()),
            "XDG_CONFIG_HOME" => Some(config_home.clone().into()),
            "XDG_STATE_HOME" => Some(state_home.clone().into()),
            _ => None,
        })
        .expect("paths");

        assert_eq!(paths.config_dir(), config_home.join("centola"));
        assert_eq!(
            paths.config_file(),
            config_home.join("centola").join("config.json")
        );
        assert_eq!(
            paths.sessions_dir(),
            config_home.join("centola").join("sessions")
        );
        assert_eq!(paths.log_dir(), state_home.join("centola").join("log"));
        assert_eq!(
            paths.worktrees_dir(),
            state_home.join("centola").join("worktrees")
        );
        assert_eq!(
            paths.skills_dir(),
            config_home.join("centola").join("skills")
        );
    }

    #[test]
    fn honors_skills_dir_override() {
        let skills = home_path().join("custom-skills");
        let paths = AppPaths::from_env(|key| match key {
            "HOME" => Some(home_path().into()),
            "CENTOLA_SKILLS_DIR" => Some(skills.clone().into()),
            _ => None,
        })
        .expect("paths");
        assert_eq!(paths.skills_dir(), skills);

        let relative = AppPaths::from_env(|key| match key {
            "HOME" => Some(home_path().into()),
            "CENTOLA_SKILLS_DIR" => Some("relative/skills".into()),
            _ => None,
        })
        .expect("paths");
        assert_eq!(
            relative.skills_dir(),
            home_path().join(".config").join("centola").join("skills")
        );
    }

    #[test]
    fn falls_back_to_xdg_style_defaults() {
        let paths = AppPaths::from_env(|key| match key {
            "HOME" => Some(home_path().into()),
            _ => None,
        })
        .expect("paths");

        assert_eq!(
            paths.config_dir(),
            home_path().join(".config").join("centola")
        );
        assert_eq!(
            paths.log_dir(),
            home_path()
                .join(".local")
                .join("state")
                .join("centola")
                .join("log")
        );
        assert_eq!(
            paths.worktrees_dir(),
            home_path()
                .join(".local")
                .join("state")
                .join("centola")
                .join("worktrees")
        );
    }

    #[test]
    fn ignores_relative_xdg_paths() {
        let paths = AppPaths::from_env(|key| match key {
            "HOME" => Some(home_path().into()),
            "XDG_CONFIG_HOME" => Some("relative/config".into()),
            _ => None,
        })
        .expect("paths");

        assert_eq!(
            paths.config_dir(),
            home_path().join(".config").join("centola")
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_style_home_is_accepted() {
        let paths = AppPaths::from_env(|key| match key {
            "USERPROFILE" => Some(home_path().into()),
            _ => None,
        })
        .expect("paths");

        assert_eq!(
            paths.config_dir(),
            home_path().join(".config").join("centola")
        );
    }
}
