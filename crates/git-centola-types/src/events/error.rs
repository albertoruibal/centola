use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorPayload {
    pub code: String,
    pub message: String,
    pub detail: String,
}

impl ErrorPayload {
    pub fn new(
        code: impl Into<String>,
        message: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            detail: detail.into(),
        }
    }
}

impl From<GitError> for ErrorPayload {
    fn from(error: GitError) -> Self {
        let detail = if error.stderr.is_empty() {
            format!("exit code: {}", error.code)
        } else {
            format!("{}\nexit code: {}", error.stderr, error.code)
        };
        Self::new("git_error", error.message, detail)
    }
}
