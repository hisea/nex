//! Teaching coding agents to use `rex` (Rex's Settings ▸ Integrations ▸
//! "Integrate with available agents"): a skill and a session hook for each
//! agent, in the same shape Rex installs them.
//!
//! Both are stubs that run `rex __internal …`, so the content comes from
//! whichever `rex` the agent's terminal has: Nex's in a Nex pane (first on
//! its PATH), Rex's in a Rex pane. An install Rex made already serves Nex,
//! and Nex leaves it alone.
//!
//! - Claude Code: `~/.claude/skills/rex/SKILL.md`, and a `SessionStart`
//!   hook in `~/.claude/settings.json`.
//! - Codex, OpenCode and Pi: `~/.agents/skills/rex/SKILL.md`; Codex also
//!   gets a `SessionStart` hook in `~/.codex/hooks.json`.

use serde_json::{Map, Value as Json, json};
use std::path::{Path, PathBuf};

/// The user's home folder, where agents keep their configuration.
pub fn user_home() -> Option<PathBuf> {
    dirs::home_dir()
}

/// The skill: what agents read to learn when to use `rex`.
pub const SKILL: &str = r#"---
name: rex
description: Use the rex CLI to manage terminal sessions, open tabs, arrange panes, run commands, read terminal output, and talk to agents in other panes.
metadata:
  rex-stub: "2"
---
<!-- Installed by "rex skill setup". Remove it with "rex skill remove". -->

Run `rex __internal skill` and follow the guide it prints. The guide comes from
the `rex` command of the terminal you run in, so it describes the commands that
terminal supports.

If the command fails, start with `rex whoami --json`, then use `rex --help`.
"#;

/// What marks a hook as this integration's (Rex's included).
const HOOK_MARK: &str = "rex __internal session-start";

fn hook_command(agent: &str) -> String {
    format!("/bin/sh -c 'rex __internal session-start --agent {agent} 2>/dev/null || true'")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Agents,
}

struct Place {
    agent: Agent,
    name: &'static str,
    skill: PathBuf,
    hook: Option<(PathBuf, &'static str)>,
}

fn places(home: &Path) -> Vec<Place> {
    vec![
        Place {
            agent: Agent::Claude,
            name: "Claude Code",
            skill: home.join(".claude/skills/rex/SKILL.md"),
            hook: Some((home.join(".claude/settings.json"), "claude")),
        },
        Place {
            agent: Agent::Agents,
            name: "Codex, OpenCode and Pi",
            skill: home.join(".agents/skills/rex/SKILL.md"),
            hook: Some((home.join(".codex/hooks.json"), "codex")),
        },
    ]
}

/// Whether each agent has the skill and hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub agent: Agent,
    pub name: &'static str,
    pub skill: bool,
    /// `None`: the agent has no hooks file to add one to.
    pub hook: Option<bool>,
}

impl Status {
    pub fn installed(&self) -> bool {
        self.skill && self.hook != Some(false)
    }
}

fn read_json(path: &Path) -> Result<Option<Json>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(Some(json!({}))),
        Ok(text) => serde_json::from_str(&text)
            .map(Some)
            .map_err(|e| format!("{} is not valid JSON ({e}); left it alone", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("could not read {}: {e}", path.display())),
    }
}

/// Writes an agent's configuration file in place of the old one at once.
/// A link (settings kept in a dotfiles repository) is followed, so the file
/// it names changes and the link stays; a link to nothing is left alone. The
/// file keeps its permissions (a settings file with keys in it may be the
/// user's alone), and the text is never readable by others on its way.
fn write_json(path: &Path, value: &Json) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())? + "\n";
    let target = match std::fs::canonicalize(path) {
        Ok(real) => real,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
                let to = std::fs::read_link(path).map(|t| t.display().to_string()).unwrap_or_default();
                return Err(format!("{} links to {to}, which isn't there; left it alone", path.display()));
            }
            path.to_path_buf()
        }
        Err(e) => return Err(format!("could not read {}: {e}", path.display())),
    };
    let dir = target.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let old = match std::fs::metadata(&target) {
        Ok(m) => Some(m.permissions()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("could not read {}: {e}", path.display())),
    };
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.nex-{}-{}", std::process::id(), crate::server::random_token()));
    let written = (|| {
        use std::io::Write;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        if let Some(p) = old {
            std::fs::set_permissions(&tmp, p)?;
        }
        std::fs::rename(&tmp, &target)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("could not write {}: {e}", path.display()));
    }
    Ok(())
}

fn is_our_hook(hook: &Json) -> bool {
    hook["command"].as_str().is_some_and(|c| c.contains(HOOK_MARK))
}

fn is_ours(entry: &Json) -> bool {
    entry["hooks"].as_array().is_some_and(|hooks| hooks.iter().any(is_our_hook))
}

fn has_hook(settings: &Json) -> bool {
    settings["hooks"]["SessionStart"].as_array().is_some_and(|entries| entries.iter().any(is_ours))
}

fn has_skill(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|t| t.contains("rex __internal skill"))
}

pub fn status(home: &Path) -> Vec<Status> {
    places(home)
        .into_iter()
        .map(|p| Status {
            agent: p.agent,
            name: p.name,
            skill: has_skill(&p.skill),
            hook: p.hook.as_ref().map(|(file, _)| read_json(file).ok().flatten().is_some_and(|s| has_hook(&s))),
        })
        .collect()
}

/// Installs what is missing; says what it changed. Agents that aren't
/// installed (no `~/.claude`, no `~/.codex`, …) still get the skill, so they
/// find it once they are.
pub fn setup(home: &Path) -> Result<Vec<String>, String> {
    let mut changed = Vec::new();
    let mut errors = Vec::new();
    for p in places(home) {
        if !has_skill(&p.skill) {
            // `exists` is false for a link to nothing: left alone, as the
            // settings files are.
            if p.skill.exists() || std::fs::symlink_metadata(&p.skill).is_ok() {
                errors.push(format!("{} exists and isn't this skill; left it alone", p.skill.display()));
            } else {
                let dir = p.skill.parent().unwrap_or(home);
                match std::fs::create_dir_all(dir).and_then(|_| std::fs::write(&p.skill, SKILL)) {
                    Ok(()) => changed.push(format!("installed the skill at {}", p.skill.display())),
                    Err(e) => errors.push(format!("could not write {}: {e}", p.skill.display())),
                }
            }
        }
        if let Some((file, agent)) = &p.hook {
            // Only into an agent that is there: a hooks file is the agent's
            // own configuration.
            if !file.parent().is_some_and(Path::is_dir) {
                continue;
            }
            match read_json(file) {
                Ok(settings) => {
                    let mut settings = settings.unwrap_or_else(|| json!({}));
                    if has_hook(&settings) {
                        continue;
                    }
                    if let Err(e) = add_hook(&mut settings, agent) {
                        errors.push(format!("{}: {e}", file.display()));
                        continue;
                    }
                    match write_json(file, &settings) {
                        Ok(()) => changed.push(format!("added the session hook to {}", file.display())),
                        Err(e) => errors.push(e),
                    }
                }
                Err(e) => errors.push(e),
            }
        }
    }
    if errors.is_empty() { Ok(changed) } else { Err(errors.join("\n")) }
}

fn add_hook(settings: &mut Json, agent: &str) -> Result<(), String> {
    let root = settings.as_object_mut().ok_or("its top level isn't an object")?;
    let hooks = root.entry("hooks").or_insert_with(|| Json::Object(Map::new()));
    let hooks = hooks.as_object_mut().ok_or("its \"hooks\" isn't an object")?;
    let start = hooks.entry("SessionStart").or_insert_with(|| json!([]));
    let start = start.as_array_mut().ok_or("its \"hooks.SessionStart\" isn't a list")?;
    let mut hook = json!({ "type": "command", "command": hook_command(agent), "timeout": 5 });
    if agent == "codex" {
        hook["statusMessage"] = json!("Loading terminal context");
    }
    start.push(json!({ "hooks": [hook] }));
    Ok(())
}

/// Takes out the skills and hooks (Rex's too: they are the same thing).
pub fn remove(home: &Path) -> Result<Vec<String>, String> {
    let mut changed = Vec::new();
    let mut errors = Vec::new();
    for p in places(home) {
        if has_skill(&p.skill) {
            match std::fs::remove_file(&p.skill) {
                Ok(()) => {
                    if let Some(dir) = p.skill.parent() {
                        let _ = std::fs::remove_dir(dir);
                    }
                    changed.push(format!("removed {}", p.skill.display()));
                }
                Err(e) => errors.push(format!("could not remove {}: {e}", p.skill.display())),
            }
        }
        if let Some((file, _)) = &p.hook {
            match read_json(file) {
                Ok(Some(mut settings)) if has_hook(&settings) => {
                    // Only our hooks: an entry may hold the user's beside
                    // ours, and goes only when nothing is left in it.
                    if let Some(start) = settings["hooks"]["SessionStart"].as_array_mut() {
                        for entry in start.iter_mut() {
                            if let Some(hooks) = entry["hooks"].as_array_mut() {
                                hooks.retain(|h| !is_our_hook(h));
                            }
                        }
                        start.retain(|e| e["hooks"].as_array().is_none_or(|h| !h.is_empty()));
                    }
                    match write_json(file, &settings) {
                        Ok(()) => changed.push(format!("removed the session hook from {}", file.display())),
                        Err(e) => errors.push(e),
                    }
                }
                Ok(_) => {}
                Err(e) => errors.push(e),
            }
        }
    }
    if errors.is_empty() { Ok(changed) } else { Err(errors.join("\n")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nex-agents-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn setup_is_idempotent_and_keeps_other_settings() {
        let home = temp_home("setup");
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        std::fs::write(
            home.join(".claude/settings.json"),
            r#"{"model":"opus","hooks":{"Stop":[{"hooks":[{"type":"command","command":"x"}]}]},"alpha":1}"#,
        )
        .unwrap();
        let first = setup(&home).unwrap();
        assert_eq!(first.len(), 3, "{first:?}"); // two skills, Claude's hook; no ~/.codex
        assert!(setup(&home).unwrap().is_empty());
        let text = std::fs::read_to_string(home.join(".claude/settings.json")).unwrap();
        let settings: Json = serde_json::from_str(&text).unwrap();
        assert_eq!(settings["model"], "opus");
        assert_eq!(settings["hooks"]["Stop"][0]["hooks"][0]["command"], "x");
        assert!(has_hook(&settings));
        // Key order is kept.
        assert!(text.find("\"model\"").unwrap() < text.find("\"alpha\"").unwrap());
        assert!(!home.join(".codex/hooks.json").exists());
        let st = status(&home);
        assert!(st.iter().all(|s| s.skill));
        assert_eq!(st[0].hook, Some(true));

        let removed = remove(&home).unwrap();
        assert_eq!(removed.len(), 3, "{removed:?}");
        let settings: Json = serde_json::from_str(&std::fs::read_to_string(home.join(".claude/settings.json")).unwrap()).unwrap();
        assert!(!has_hook(&settings));
        assert_eq!(settings["hooks"]["Stop"][0]["hooks"][0]["command"], "x");
        assert!(!home.join(".claude/skills/rex").exists());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn remove_keeps_the_users_hooks_beside_ours() {
        let home = temp_home("mixed");
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        let ours = hook_command("claude");
        std::fs::write(
            home.join(".claude/settings.json"),
            format!(r#"{{"hooks":{{"SessionStart":[{{"hooks":[{{"type":"command","command":"mine.sh"}},{{"type":"command","command":"{ours}"}}]}},{{"hooks":[{{"type":"command","command":"{ours}"}}]}}]}}}}"#, ours = ours.replace('\'', "'")),
        )
        .unwrap();
        remove(&home).unwrap();
        let settings: Json = serde_json::from_str(&std::fs::read_to_string(home.join(".claude/settings.json")).unwrap()).unwrap();
        let start = settings["hooks"]["SessionStart"].as_array().unwrap();
        assert_eq!(start.len(), 1);
        assert_eq!(start[0]["hooks"].as_array().unwrap().len(), 1);
        assert_eq!(start[0]["hooks"][0]["command"], "mine.sh");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_private_settings_file_stays_linked_and_private() {
        use std::os::unix::fs::PermissionsExt;
        let home = temp_home("link");
        std::fs::create_dir_all(home.join("dotfiles")).unwrap();
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        let real = home.join("dotfiles/claude-settings.json");
        std::fs::write(&real, r#"{"env":{"KEY":"secret"}}"#).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o600)).unwrap();
        let link = home.join(".claude/settings.json");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        for step in [setup, remove] {
            step(&home).unwrap();
            assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
            assert_eq!(std::fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o600);
            let settings: Json = serde_json::from_str(&std::fs::read_to_string(&real).unwrap()).unwrap();
            assert_eq!(settings["env"]["KEY"], "secret");
        }
        let settings: Json = serde_json::from_str(&std::fs::read_to_string(&real).unwrap()).unwrap();
        assert!(!has_hook(&settings));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_nothing_is_left_alone() {
        let home = temp_home("dangling");
        std::fs::create_dir_all(home.join(".claude")).unwrap();
        let link = home.join(".claude/settings.json");
        std::os::unix::fs::symlink(home.join("unmounted/settings.json"), &link).unwrap();
        std::fs::create_dir_all(home.join(".agents/skills/rex")).unwrap();
        let skill = home.join(".agents/skills/rex/SKILL.md");
        std::os::unix::fs::symlink(home.join("unmounted/SKILL.md"), &skill).unwrap();
        let err = setup(&home).unwrap_err();
        assert!(err.contains("isn't there"), "{err}");
        assert!(err.contains("SKILL.md exists"), "{err}");
        assert!(std::fs::symlink_metadata(&skill).unwrap().file_type().is_symlink());
        assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
        assert!(!home.join("unmounted").exists());
        let leftovers: Vec<_> = std::fs::read_dir(home.join(".claude")).unwrap().flatten().map(|e| e.file_name()).collect();
        assert!(leftovers.iter().all(|n| !n.to_string_lossy().contains(".nex-")), "{leftovers:?}");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn rex_install_counts_and_bad_json_is_left_alone() {
        let home = temp_home("rex");
        std::fs::create_dir_all(home.join(".claude/skills/rex")).unwrap();
        std::fs::write(home.join(".claude/skills/rex/SKILL.md"), "Run `rex __internal skill --feature-session-naming=false`").unwrap();
        std::fs::write(
            home.join(".claude/settings.json"),
            r#"{"hooks":{"SessionStart":[{"hooks":[{"type":"command","command":"/bin/sh -c 'rex __internal session-start --agent claude --feature-session-naming=false 2>/dev/null || true'"}]}]}}"#,
        )
        .unwrap();
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(home.join(".codex/hooks.json"), "{ not json").unwrap();
        let err = setup(&home).unwrap_err();
        assert!(err.contains("hooks.json is not valid JSON"), "{err}");
        assert_eq!(std::fs::read_to_string(home.join(".codex/hooks.json")).unwrap(), "{ not json");
        let st = status(&home);
        assert!(st[0].installed());
        let settings: Json = serde_json::from_str(&std::fs::read_to_string(home.join(".claude/settings.json")).unwrap()).unwrap();
        assert_eq!(settings["hooks"]["SessionStart"].as_array().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&home);
    }
}
