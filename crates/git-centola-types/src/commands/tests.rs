use super::*;
use crate::settings::{GitHubPatch, GitLabPatch, ProviderPatch, SettingsPatch};

#[test]
fn debug_does_not_leak_secrets() {
    let command = Command::UpdateSettings {
        patch: Box::new(SettingsPatch {
            ai: Some(crate::settings::AiSettingsPatch {
                providers: Some(vec![ProviderPatch {
                    api_key: Some("sk-super-secret".to_owned()),
                    ..ProviderPatch::default()
                }]),
                ..Default::default()
            }),
            gitlab: Some(GitLabPatch {
                token: Some("gitlab-secret".to_owned()),
                ..GitLabPatch::default()
            }),
            github: Some(GitHubPatch {
                token: Some("github-secret".to_owned()),
                ..GitHubPatch::default()
            }),
            ..SettingsPatch::default()
        }),
    };

    let debug = format!("{command:?}");
    assert!(!debug.contains("sk-super-secret"), "{debug}");
    assert!(!debug.contains("gitlab-secret"), "{debug}");
    assert!(!debug.contains("github-secret"), "{debug}");
    assert!(debug.contains("<redacted>"), "{debug}");
}
