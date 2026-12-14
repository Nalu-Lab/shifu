//! Only native confirmation can save a folder. The WebView supplies an agent
//! name, never a path or a permission rule.
use crate::tr;
use shifu::{
    agent::{self, Kind},
    read_grants::{self, Grant},
    status::Status,
};
use std::path::Path;
use tauri::WebviewWindow;
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons as Buttons, MessageDialogResult as Choice,
};

fn pending_folder(approval: &str) -> Option<&Path> {
    // Structured hook data, not the displayed (possibly truncated) terminal text.
    let path = approval.strip_prefix("\u{1f}Read\u{1f}")?;
    let file = Path::new(path);
    if !file.is_absolute() || path.chars().any(char::is_control) {
        return None;
    }
    // A symlink read may be asking about its destination, not the visible parent.
    if file.is_symlink() {
        return None;
    }
    file.parent()
}

#[tauri::command]
pub async fn claude_read_folders(
    window: WebviewWindow,
    name: String,
    review: bool,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || manage(&window, &name, review))
        .await
        .map_err(|e| e.to_string())?
}

fn manage(window: &WebviewWindow, name: &str, review: bool) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Open the local Shifu window.".into());
    }
    let agent = agent::load(name)?
        .filter(|a| a.kind == Kind::Claude)
        .ok_or_else(|| {
            tr(
                "请先选择 Claude Code 对话。",
                "Select a Claude Code conversation first.",
            )
            .to_string()
        })?;
    let project = Path::new(&agent.cwd);
    let home = agent::shifu_home();
    let title = tr("Claude Code 只读目录", "Claude Code read access");
    let cancel = tr("取消", "Cancel");
    let saved = read_grants::list(&home, project)?;
    if review {
        if saved.is_empty() {
            window
                .dialog()
                .message(tr(
                    "此项目还没有记住的目录。",
                    "No folders remembered for this project.",
                ))
                .parent(window)
                .title(title)
                .blocking_show();
        }
        for (index, grant) in saved.iter().enumerate() {
            let remove = tr("忘记目录", "Forget Folder");
            let next = tr("下一个", "Next");
            let done = tr("完成", "Done");
            let buttons = if index + 1 < saved.len() {
                Buttons::YesNoCancelCustom(next.into(), remove.into(), done.into())
            } else {
                Buttons::OkCancelCustom(remove.into(), done.into())
            };
            let body = format!(
                "{}\n{}\n\n{}\n{}\n\n{}",
                tr("项目", "Project"),
                project.display(),
                tr("允许读取", "Read access"),
                grant.folder().display(),
                tr(
                    "忘记后，新建和恢复的对话不再使用这条规则。要让现有对话生效，请在工作保存后重启该对话。",
                    "Forgetting applies to new and resumed chats. Save work and restart any running chats to drop the rule."
                )
            );
            let choice = window
                .dialog()
                .message(body)
                .parent(window)
                .title(format!("{title} ({}/{})", index + 1, saved.len()))
                .buttons(buttons)
                .blocking_show_with_result();
            match choice {
                Choice::Custom(s) if s == remove => {
                    if window
                        .dialog()
                        .message(grant.folder().display().to_string())
                        .parent(window)
                        .title(tr("忘记此目录？", "Forget this folder?"))
                        .buttons(Buttons::OkCancelCustom(remove.into(), cancel.into()))
                        .blocking_show()
                    {
                        read_grants::set(&home, grant, false)?;
                    }
                    break;
                }
                Choice::Custom(s) if s == next => continue,
                _ => break,
            }
        }
        return Ok(());
    }
    if shifu::launch::permissions() == shifu::launch::Permissions::Bypass {
        window.dialog().message(tr("当前使用「免确认（全权）」。请先在新建对话的权限中选择「按 Agent 自己的设置」，再设置只读目录。",
          "Full access is enabled. Choose Agent’s own settings in New Conversation before adding read-only folders.")).parent(window).title(title).blocking_show();
        return Ok(());
    }
    let pending = agent
        .approval
        .as_deref()
        .filter(|_| agent.status == Status::NeedsApproval)
        .and_then(pending_folder);
    let folder = if let Some(folder) = pending {
        folder.to_path_buf()
    } else {
        let Some(folder) = window
            .dialog()
            .file()
            .set_parent(window)
            .set_title(tr(
                "选择允许 Claude Code 读取的目录",
                "Choose a folder Claude Code may read",
            ))
            .blocking_pick_folder()
        else {
            return Ok(());
        };
        folder.into_path().map_err(|e| e.to_string())?
    };
    let grant = Grant::new(project, &folder)?;
    if grant.project() != project {
        return Err(tr(
            "项目路径已更改，请重新打开。",
            "The project path changed. Reopen the project.",
        )
        .into());
    }
    let mut body = format!(
        "{}\n{}\n\n{}\n{}\n\n{}",
        tr("项目", "Project"),
        grant.project().display(),
        tr(
            "允许读取此目录及其子目录",
            "Allow reads in this folder and its subfolders"
        ),
        grant.folder().display(),
        tr(
            "在此工作目录新建或恢复的 Claude Code 对话将使用这条读取规则。写入和命令权限不变。",
            "New and resumed Claude Code chats in this working directory will use this read rule. Write and command approvals stay unchanged."
        )
    );
    if pending.is_some() {
        body.push_str(tr(
            "\n\n当前请求仍需在 Claude 中选择「本会话允许读取」。",
            "\n\nFor this request, choose the session read option in Claude.",
        ));
    }
    let approve = tr("记住目录", "Remember Folder");
    let choice = window
        .dialog()
        .message(body)
        .parent(window)
        .title(title)
        .buttons(Buttons::OkCancelCustom(approve.into(), cancel.into()))
        .blocking_show_with_result();
    if matches!(choice,Choice::Custom(s) if s==approve) {
        read_grants::set(&home, &grant, true)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suggests_only_a_direct_read_of_an_absolute_path() {
        assert_eq!(
            pending_folder("\u{1f}Read\u{1f}/project notes/a.txt"),
            Some(Path::new("/project notes"))
        );
        for input in [
            "Read：/x",
            "child\u{1f}Read\u{1f}/x",
            "\u{1f}Bash\u{1f}/x",
            "\u{1f}Read\u{1f}relative/a",
            "\u{1f}Read\u{1f}/a\nb/c",
        ] {
            assert!(pending_folder(input).is_none());
        }
    }
}
