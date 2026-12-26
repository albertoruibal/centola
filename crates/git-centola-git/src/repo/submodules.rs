use super::*;

pub async fn submodules(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<Vec<SubmoduleInfo>, BackendError> {
    let output =
        run_git_checked(path, &["submodule".to_owned(), "status".to_owned()], cancel).await?;
    Ok(parse_submodules(&output.stdout))
}

pub async fn update_submodule(
    path: impl AsRef<Path>,
    submodule_path: Option<&str>,
    remote: bool,
    init: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let mut args = vec!["submodule".to_owned(), "update".to_owned()];
    if init {
        args.push("--init".to_owned());
    }
    if remote {
        args.push("--remote".to_owned());
    }
    if let Some(submodule_path) = submodule_path {
        validate_relative_path(submodule_path)?;
        args.push("--".to_owned());
        args.push(submodule_path.to_owned());
    }
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn sync_submodules(
    path: impl AsRef<Path>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    run_git_checked(
        path,
        &[
            "submodule".to_owned(),
            "sync".to_owned(),
            "--recursive".to_owned(),
        ],
        cancel,
    )
    .await?;
    Ok(())
}

pub async fn add_submodule(
    path: impl AsRef<Path>,
    url: &str,
    submodule_path: Option<&str>,
    branch: Option<&str>,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    let url = url.trim();
    if url.is_empty() {
        return Err(BackendError::InvalidInput("missing URL".to_owned()));
    }
    if url.starts_with('-') {
        return Err(BackendError::InvalidInput(format!(
            "{url:?} is not a valid submodule URL"
        )));
    }
    let local_source = url.starts_with("file://")
        || Path::new(url).is_absolute()
        || url.starts_with("./")
        || url.starts_with("../");
    let mut args = vec!["submodule".to_owned(), "add".to_owned(), "-q".to_owned()];
    if local_source {
        args.insert(0, "protocol.file.allow=always".to_owned());
        args.insert(0, "-c".to_owned());
    }
    if let Some(branch) = branch.map(str::trim).filter(|value| !value.is_empty()) {
        validate_ref_name(branch)?;
        args.push("-b".to_owned());
        args.push(branch.to_owned());
    }
    args.push("--".to_owned());
    args.push(url.to_owned());
    if let Some(submodule_path) = submodule_path
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        validate_relative_path(submodule_path)?;
        args.push(submodule_path.to_owned());
    }
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn deinit_submodule(
    path: impl AsRef<Path>,
    submodule_path: &str,
    force: bool,
    cancel: &CancellationToken,
) -> Result<(), BackendError> {
    validate_relative_path(submodule_path)?;
    let mut args = vec!["submodule".to_owned(), "deinit".to_owned()];
    if force {
        args.push("-f".to_owned());
    }
    args.push("--".to_owned());
    args.push(submodule_path.to_owned());
    run_git_checked(path, &args, cancel).await?;
    Ok(())
}

pub async fn submodule_log(
    path: impl AsRef<Path>,
    submodule_path: &str,
    limit: usize,
    cancel: &CancellationToken,
) -> Result<Vec<Commit>, BackendError> {
    validate_relative_path(submodule_path)?;
    let root = fs::canonicalize(path.as_ref())?;
    let submodule_root = fs::canonicalize(root.join(submodule_path))?;
    if !submodule_root.starts_with(&root) {
        return Err(BackendError::InvalidInput(format!(
            "{submodule_path} is outside the repository"
        )));
    }

    let inside = run_git(
        &submodule_root,
        &["rev-parse".to_owned(), "--is-inside-work-tree".to_owned()],
        cancel,
    )
    .await?;
    if !inside.status.success() || inside.stdout.trim() != "true" {
        return Err(BackendError::InvalidInput(format!(
            "{submodule_path} is not an initialized submodule"
        )));
    }
    let top = run_git(
        &submodule_root,
        &["rev-parse".to_owned(), "--show-toplevel".to_owned()],
        cancel,
    )
    .await?;
    let top = if top.status.success() {
        fs::canonicalize(top.stdout.trim()).ok()
    } else {
        None
    };
    if top.as_deref() != Some(submodule_root.as_path()) {
        return Err(BackendError::InvalidInput(format!(
            "{submodule_path} is not an initialized submodule"
        )));
    }

    log(&submodule_root, limit, cancel).await
}
