use super::*;

pub(super) const FORGE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct ForgeAccount {
    pub kind: ForgeKind,
    pub base_url: String,
    pub token: String,
    pub project: Option<String>,
}

impl ForgeAccount {
    pub fn from_settings(settings: &Settings, kind: ForgeKind, origin: Option<&str>) -> Self {
        let project = origin.and_then(project_from_remote);
        match kind {
            ForgeKind::GitLab => Self {
                kind,
                base_url: settings
                    .gitlab
                    .base_url
                    .trim()
                    .trim_end_matches('/')
                    .to_owned(),
                token: settings.gitlab_token(),
                project,
            },
            ForgeKind::GitHub => Self {
                kind,
                base_url: settings
                    .github
                    .base_url
                    .trim()
                    .trim_end_matches('/')
                    .to_owned(),
                token: settings.github_token(),
                project,
            },
        }
    }

    pub(super) fn label(&self) -> &'static str {
        match self.kind {
            ForgeKind::GitLab => "GitLab",
            ForgeKind::GitHub => "GitHub",
        }
    }

    pub(super) fn require_project(&self) -> Result<&str, BackendError> {
        self.project.as_deref().ok_or_else(|| {
            BackendError::Upstream(format!(
                "No {} project: add an `origin` remote",
                self.label()
            ))
        })
    }
}
