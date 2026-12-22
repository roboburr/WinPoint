//! Explicit review for downloaded source scripts and AppImages. Installation
//! packages are passed to the existing App Installer window.
use super::{ApiError, ApiResult, Context, abs_in, io_error, launch_gio, launch_own, with_data};
use crate::downloaded_program::{extension, installation_package, read_candidate};
use crate::i18n::{self, Lang, NO_PARAMS};
use serde_json::{Value, json};
use std::path::Path;

fn error(code: &str, lang: Lang, key: &str) -> ApiError {
    ApiError::tr(code, lang, key, NO_PARAMS)
}

pub(super) fn offer(path: &Path, ctx: &Context) -> Option<ApiResult> {
    let ext = extension(path);
    if !matches!(ext.as_str(), "sh" | "bash" | "appimage") && !installation_package(&ext) {
        return None;
    }
    if !path.is_file() {
        return None;
    }
    let lang = ctx.lang();
    match read_candidate(path).map_err(|cause| io_error(cause, path, lang)) {
        Ok(Some(candidate)) => {
            let (can_run, needs_permission, reason) = candidate.permission();
            let error = error("run_confirmation", lang, "files_launch.runConfirmation");
            let data = json!({
                "path":path, "name":path.file_name().unwrap_or_default().to_string_lossy(),
                "kind":candidate.kind.name(), "identity":candidate.identity(),
                "canRun":can_run, "needsExecutePermission":needs_permission,
                "runBlockedReason":reason.map(|key| i18n::tr(lang, key))
            });
            Some(Err(with_data(error, data)))
        }
        Ok(None) if installation_package(&ext) => Some(install(path, ctx)),
        Ok(None) => None,
        Err(error) => Some(Err(error)),
    }
}

pub(super) fn install(path: &Path, ctx: &Context) -> ApiResult {
    if path.is_file() && installation_package(&extension(path)) {
        // This only starts the inspection/review window. The App Installer
        // validates the package and asks separately before any installation.
        launch_own("installer", &json!({"path":path}), ctx.lang())
    } else {
        Err(error(
            "bad_args",
            ctx.lang(),
            "files_launch.notInstallationPackage",
        ))
    }
}

pub(super) fn run(args: &Value, ctx: &Context) -> ApiResult {
    let lang = ctx.lang();
    let path = abs_in(&args["path"], lang)?;
    let Some(candidate) = read_candidate(&path).map_err(|cause| io_error(cause, &path, lang))?
    else {
        return Err(error("bad_args", lang, "files_launch.notRunnableProgram"));
    };
    let actual = candidate.identity();
    if args["identity"].as_str() != Some(&actual) || !candidate.unchanged() {
        return Err(error("stale", lang, "files_launch.programChanged"));
    }
    let (can_run, needs_permission, reason) = candidate.permission();
    if !can_run {
        return Err(error(
            "no_access",
            lang,
            reason.unwrap_or("files_launch.notRunnableProgram"),
        ));
    }
    if needs_permission && args["allowExecute"] != true {
        return Err(error(
            "no_access",
            lang,
            "files_launch.executePermissionRequired",
        ));
    }
    if crate::backend::dry_run() {
        return Ok(super::super::dry::result(json!({})));
    }
    let request = json!({
        "action":"run-program", "path":path, "identity":actual,
        "allowExecute":args["allowExecute"] == true,
    });
    launch_gio(request, None, lang).map_err(|cause| {
        with_data(
            error("launch_failed", lang, "files_launch.programFailed"),
            json!(cause),
        )
    })?;
    Ok(json!({}))
}
