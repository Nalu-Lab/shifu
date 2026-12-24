//! "Show Team mode and the daily analysis" (Appearance; app/src/teamdaily.ts has the rule). What `shifu::launch`
//! decided or stored is kept here for the run, so the page and the Shifu menu's Team Mode… never disagree.

use crate::computerwatch;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use tauri::{AppHandle, menu::{MenuItemBuilder, MenuItemKind}};

pub static SHOWN: AtomicBool = AtomicBool::new(false);

#[tauri::command]
pub fn show_team_daily_get() -> bool {
    SHOWN.load(Relaxed)
}

/// Saved first: a choice that cannot be saved changes nothing.
#[tauri::command]
pub fn show_team_daily_set(app: AppHandle, on: bool) -> Result<(), String> {
    shifu::launch::save_show_team_daily(on)?;
    SHOWN.store(on, Relaxed);
    mark_menu(&app);
    Ok(())
}

/// Where Team Mode… goes into the Shifu menu (above Computer Use…) or comes out of it; `None`: it is right already.
fn change_at(ids: &[&str], on: bool) -> Option<usize> {
    let at = |id: &str| ids.iter().position(|i| *i == id);
    if on == at("team-mode").is_some() { None } else { at(if on { computerwatch::MENU_ID } else { "team-mode" }) }
}

/// Team Mode… opens the pop-up that says what it adds and turns it on (teamintro.ts).
pub fn mark_menu(app: &AppHandle) {
    let on = SHOWN.load(Relaxed);
    let Some(MenuItemKind::Submenu(menu)) = app.menu().and_then(|menu| menu.get("shifu")) else { return };
    let marked = menu.items().and_then(|items| match change_at(&items.iter().map(|i| i.id().as_ref()).collect::<Vec<_>>(), on) {
        Some(at) if on => menu.insert(&MenuItemBuilder::with_id("team-mode", crate::tr("团队模式…", "Team Mode…")).build(app)?, at),
        Some(at) => menu.remove_at(at).map(drop),
        None => Ok(()),
    });
    if let Err(e) = marked { eprintln!("shifu-app: Team Mode… in the menu: {e}"); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shifu_menu_has_team_mode_above_computer_use_exactly_while_it_is_shown() {
        let plain = ["about", "appearance", "setup-check", computerwatch::MENU_ID, "quit"];
        let with = ["about", "appearance", "setup-check", "team-mode", computerwatch::MENU_ID, "quit"];
        let mut ids = plain.to_vec();
        // The first is the start's, before anything was put in; the same choice twice changes nothing.
        for on in [false, true, true, false, false, true, false] {
            // As `mark_menu` does to the real menu.
            match change_at(&ids, on) {
                Some(at) if on => ids.insert(at, "team-mode"),
                Some(at) => drop(ids.remove(at)),
                None => {}
            }
            assert_eq!(ids, if on { &with[..] } else { &plain[..] }, "{on}");
        }
    }
}
