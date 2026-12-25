use git_centola_types::{
    PublicSkill, PublicSkillDocument, SkillInstallReport, SkillRepositoryInfo,
};

use super::*;
use crate::agent::skills::{self, repos, Skill};

impl Backend {
    pub(super) async fn execute_skills(
        &mut self,
        command: Command,
        cancel: &CancellationToken,
    ) -> Result<CommandResult, BackendError> {
        let root = self.paths.skills_dir();
        match command {
            Command::ListSkills => Ok(CommandResult::Skills {
                skills: public_skills(&root),
            }),
            Command::GetSkill { id } => Ok(CommandResult::SkillLoaded {
                skill: skills::get(&root, &id).map(|skill| PublicSkillDocument {
                    id: skill.id,
                    name: skill.name,
                    description: skill.description,
                    enabled: skill.enabled,
                    source: skill.source,
                    body: skill.body,
                }),
            }),
            Command::SaveSkill {
                id,
                name,
                description,
                body,
            } => {
                let existing = id.as_deref().and_then(|id| skills::get(&root, id));
                let id = match id {
                    Some(id) if !id.trim().is_empty() => skills::slugify(&id),
                    _ => skills::slugify(&name),
                };
                let source = existing
                    .as_ref()
                    .map(|skill| skill.source.clone())
                    .filter(|source| !source.is_empty())
                    .unwrap_or_else(|| "local".to_owned());
                let enabled = existing.as_ref().map(|skill| skill.enabled).unwrap_or(true);
                let skill = Skill {
                    id,
                    name,
                    description,
                    body,
                    enabled,
                    source,
                };
                let saved =
                    skills::save(&root, &skill).map_err(BackendError::InvalidInput)?;
                Ok(CommandResult::SkillSaved {
                    skill: public_skill(saved),
                })
            }
            Command::DeleteSkill { id } => {
                let deleted = skills::remove(&root, &id);
                Ok(CommandResult::SkillDeleted { id, deleted })
            }
            Command::SetSkillEnabled { id, enabled } => {
                let skill = skills::set_enabled(&root, &id, enabled).ok_or_else(|| {
                    BackendError::InvalidInput(format!("no skill with id \"{id}\""))
                })?;
                Ok(CommandResult::SkillSaved {
                    skill: public_skill(skill),
                })
            }
            Command::ListSkillRepositories => Ok(CommandResult::SkillRepositories {
                repositories: repos::known_repositories()
                    .into_iter()
                    .map(|repo| SkillRepositoryInfo {
                        id: repo.id,
                        name: repo.name,
                        url: repo.url,
                        branch: repo.branch,
                        description: repo.description,
                    })
                    .collect(),
            }),
            Command::InstallSkillRepository { repo } => {
                let repository = repos::resolve_repository(&repo);
                if !self.settings.docker_network {
                    return Err(BackendError::InvalidInput(
                        "Downloading skill sets needs network access. Enable network access in Settings → Sandbox first."
                            .to_owned(),
                    ));
                }
                let report = repos::install_repository(&root, &repository, cancel).await?;
                Ok(CommandResult::SkillRepositoryInstalled {
                    report: SkillInstallReport {
                        repository: repository.id,
                        installed: report.installed,
                        skipped: report.skipped,
                    },
                })
            }
            _ => Err(BackendError::InvalidInput(
                "unsupported skills command".to_owned(),
            )),
        }
    }
}

fn public_skill(skill: Skill) -> PublicSkill {
    PublicSkill {
        bytes: skill.body.len(),
        id: skill.id,
        name: skill.name,
        description: skill.description,
        enabled: skill.enabled,
        source: skill.source,
    }
}

fn public_skills(root: &std::path::Path) -> Vec<PublicSkill> {
    skills::list(root).into_iter().map(public_skill).collect()
}
