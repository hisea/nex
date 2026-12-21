//! Where a server says how to reach it, and where clients keep their files.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What a running server writes for local clients: the address to connect
/// to and the token that admits them. Only the user can read the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Endpoint {
    pub address: String,
    pub token: String,
    pub pid: u32,
    pub version: String,
    /// Rex control endpoints the server listens on, when enabled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rex_listeners: Vec<String>,
    /// Where clients on other machines reach the server, when enabled
    /// ([`RemoteConfig`]); they present the remote token instead.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote_listeners: Vec<String>,
}

/// Access from other machines (`remote.json`): the addresses to listen on,
/// such as this machine's Tailscale address. Off when empty. The traffic
/// is not encrypted: listen only where the network is (Tailscale, a VPN).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RemoteConfig {
    #[serde(default)]
    pub listen: Vec<String>,
}

pub fn remote_file() -> PathBuf {
    home().join("remote.json")
}

pub fn read_remote() -> RemoteConfig {
    std::fs::read_to_string(remote_file())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn write_remote(config: &RemoteConfig) -> std::io::Result<()> {
    write_private(&remote_file(), &serde_json::to_vec_pretty(config).map_err(std::io::Error::other)?)
}

pub fn remote_token_file() -> PathBuf {
    home().join("remote-token")
}

/// The token clients on other machines present: made once and kept, so a
/// phone set up once keeps connecting after the server restarts.
pub fn remote_token() -> std::io::Result<String> {
    match read_remote_token() {
        Some(t) => Ok(t),
        None => reset_remote_token(),
    }
}

/// The remote token kept, if there is a good one.
pub fn read_remote_token() -> Option<String> {
    let t = std::fs::read_to_string(remote_token_file()).ok()?;
    let t = t.trim();
    (t.len() >= 32).then(|| t.to_owned())
}

/// A new remote token: clients holding the old one are refused from the
/// next connection on.
pub fn reset_remote_token() -> std::io::Result<String> {
    let token = crate::server::random_token();
    write_private(&remote_token_file(), token.as_bytes())?;
    Ok(token)
}

/// Writes a file only the user may read, in place at once.
fn write_private(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(home())?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(tmp, path)
}

/// `NEX_HOME`, else the platform's local data directory, `rex-nsh`.
pub fn home() -> PathBuf {
    if let Some(dir) = std::env::var_os("NEX_HOME") {
        return PathBuf::from(dir);
    }
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("nex")
}

pub fn endpoint_file() -> PathBuf {
    home().join("server.json")
}

pub fn read_endpoint() -> Option<Endpoint> {
    let text = std::fs::read_to_string(endpoint_file()).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_endpoint(ep: &Endpoint) -> std::io::Result<()> {
    std::fs::create_dir_all(home())?;
    let tmp = home().join("server.json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(ep).map_err(std::io::Error::other)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(tmp, endpoint_file())
}

pub fn remove_endpoint_if(pid: u32) {
    if read_endpoint().is_some_and(|e| e.pid == pid) {
        let _ = std::fs::remove_file(endpoint_file());
    }
}

/// The shell the user chose in the app, kept so the next server starts it
/// too (`None`: the platform's default).
pub fn shell_file() -> PathBuf {
    home().join("shell.json")
}

pub fn read_shell() -> Option<Vec<String>> {
    let text = std::fs::read_to_string(shell_file()).ok()?;
    serde_json::from_str::<Vec<String>>(&text).ok().filter(|c| !c.is_empty())
}

pub fn write_shell(command: Option<&[String]>) -> std::io::Result<()> {
    match command {
        Some(c) if !c.is_empty() => {
            std::fs::create_dir_all(home())?;
            std::fs::write(shell_file(), serde_json::to_vec(c).map_err(std::io::Error::other)?)
        }
        _ => match std::fs::remove_file(shell_file()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
    }
}

/// Where the app's plugin runtime says how to reach it (`rex do`): written
/// by the app, read by `nexd rex`. Only the user can read the file.
pub fn plugins_file() -> PathBuf {
    home().join("plugins.json")
}

/// The folder that holds Nex's `rex` command. Panes and the programs
/// plugins run get it first on their PATH; it is never added to the
/// system's PATH, so a real Rex elsewhere is unaffected.
pub fn rex_bin_dir() -> PathBuf {
    home().join("bin")
}

/// `nexd`: this program when it is `nexd`, else the one beside it (the app
/// bundles both).
pub fn nexd_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let stem = exe.file_stem()?.to_string_lossy().to_lowercase();
    if stem == "nexd" {
        return Some(exe);
    }
    let sibling = exe.with_file_name(if cfg!(windows) { "nexd.exe" } else { "nexd" });
    sibling.is_file().then_some(sibling)
}

/// Makes `rex` in [`rex_bin_dir`] run `nexd rex` and returns the folder,
/// or `None` when there is no `nexd` to run.
pub fn install_rex_command() -> Option<PathBuf> {
    install_rex_command_in(&rex_bin_dir(), &nexd_exe()?).ok()
}

pub fn install_rex_command_in(
    dir: &std::path::Path,
    nexd: &std::path::Path,
) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    #[cfg(windows)]
    {
        let script = format!("@\"{}\" rex %*\r\n", nexd.display().to_string().replace('%', "%%"));
        let path = dir.join("rex.cmd");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(script.as_str()) {
            std::fs::write(&path, script)?;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // A script, not a link: `nexd` moves when the app updates, and the
        // script names it by its path each time it is written.
        let script = format!(
            "#!/bin/sh\nexec '{}' rex \"$@\"\n",
            nexd.display().to_string().replace('\'', r"'\''")
        );
        let path = dir.join("rex");
        if std::fs::read_to_string(&path).ok().as_deref() != Some(script.as_str()) {
            let tmp = dir.join(format!(".rex.{}", std::process::id()));
            std::fs::write(&tmp, &script)?;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
            std::fs::rename(tmp, &path)?;
        }
    }
    Ok(dir.to_path_buf())
}

/// `PATH` with `dir` first (once).
pub fn path_with_first(dir: &std::path::Path) -> std::ffi::OsString {
    let mut parts = vec![dir.to_path_buf()];
    if let Some(path) = std::env::var_os("PATH") {
        parts.extend(std::env::split_paths(&path).filter(|p| p != dir));
    }
    std::env::join_paths(parts).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn rex_command_runs_nexd_rex() {
        let dir = std::env::temp_dir().join(format!("nex-rex-bin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        install_rex_command_in(&dir, std::path::Path::new("/bin/echo")).unwrap();
        let out = std::process::Command::new(dir.join("rex"))
            .args(["do", "a b"])
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(String::from_utf8_lossy(&out.stdout), "rex do a b\n");
    }

    #[test]
    fn path_puts_the_folder_first_once() {
        let dir = std::path::Path::new("/opt/nex-test-bin");
        let path = path_with_first(dir);
        let parts: Vec<_> = std::env::split_paths(&path).collect();
        assert_eq!(parts[0], dir);
        assert_eq!(parts.iter().filter(|p| *p == dir).count(), 1);
    }
}
