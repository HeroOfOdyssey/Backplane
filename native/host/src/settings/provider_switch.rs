//! One provider preference per hub. Operator exclusions always take precedence.
use std::{collections::BTreeSet, path::Path, sync::Mutex};
use serde_json::{json, Value};
use super::accounts_there::PROVIDERS;

static OFF: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
fn path(home: &Path) -> std::path::PathBuf { home.join("disabled-providers.json") }
fn load(home: &Path) -> std::io::Result<BTreeSet<String>> {
    match std::fs::read(path(home)) {
        Ok(bytes) => {
            let mut ids: BTreeSet<String> = serde_json::from_slice(&bytes)?;
            ids.retain(|id| super::accounts_there::provider(id).is_some());
            Ok(ids)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(e) => Err(e),
    }
}
pub fn start(home: &Path) -> std::io::Result<()> {
    *OFF.lock().unwrap() = load(home)?;
    Ok(())
}
pub fn disabled(id: &str) -> bool {
    let name = if id == "antigravity" { "agy" } else { id };
    OFF.lock().unwrap().contains(name)
}
pub fn rows() -> Value {
    let off = OFF.lock().unwrap();
    Value::Array(PROVIDERS.iter().map(|p| {
        let locked = crate::agents::proc::operator_disabled(p.id);
        json!({"id":p.id, "title":p.title, "enabled":!locked && !off.contains(p.id), "locked":locked})
    }).collect())
}
fn save(home: &Path, current: &mut BTreeSet<String>, id: &str, enabled: bool) -> Result<(), &'static str> {
    if super::accounts_there::provider(id).is_none() { return Err("Unknown provider.") }
    if crate::agents::proc::operator_disabled(id) { return Err("This provider is disabled by the hub administrator.") }
    let mut next = current.clone();
    if enabled { next.remove(id); } else { next.insert(id.to_owned()); }
    if *current != next {
        crate::files::syncsafe::write_atomic(&path(home), &serde_json::to_vec(&next).unwrap())
            .map_err(|_| "Could not save provider settings on the hub.")?;
        *current = next;
    }
    Ok(())
}
pub fn set(home: &Path, r: &Value) -> Result<(), &'static str> {
    let enabled = r["enabled"].as_bool().ok_or("Choose whether to enable this provider.")?;
    save(home, &mut OFF.lock().unwrap(), r["provider"].as_str().unwrap_or(""), enabled)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn native_clients_get_the_switches_and_browser_clients_do_not() {
        let switches = rows();
        let snap = json!({"providerSwitches":switches});
        let page = super::super::accounts_phone::page(&snap, "", 0);
        assert_eq!(page["providerSwitches"], switches);
        assert!(crate::data::ext::for_browser(page).get("providerSwitches").is_none());
    }

    #[test] fn provider_choices_survive_restart_and_are_local_to_one_hub() {
        let a = crate::plat::tmp::dir("switch-a");
        let b = crate::plat::tmp::dir("switch-b");
        let mut state = load(&a).unwrap();
        save(&a, &mut state, "codex", false).unwrap();
        save(&a, &mut state, "claude", false).unwrap();
        save(&a, &mut state, "codex", true).unwrap();
        assert!(save(&a, &mut state, "npm", false).is_err());
        assert_eq!(load(&a).unwrap(), BTreeSet::from(["claude".to_owned()]));
        assert!(load(&b).unwrap().is_empty());
        assert!(save(&path(&a), &mut state, "claude", true).is_err());
        assert_eq!(state, load(&a).unwrap());
    }
}
