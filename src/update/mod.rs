//! Offline installation bookkeeping. This build never checks, downloads or applies remote updates.
//! Keep the Installed apps entry and local uninstaller; remove the legacy SYSTEM updater task on every install/remove.
use crate::*;
const TASK: &str = "WinRust-update";
const ARP: &str = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\WinRust";

fn home() -> PathBuf { program_files().join("WinRust") }
fn self_exe() -> PathBuf { home().join("WinRust.exe") }

pub(crate) fn current() -> &'static str { concat!("v", env!("CARGO_PKG_VERSION"), " · Offline") }

/// Legacy task/CLI calls are harmless even before the old task has been removed.
pub(crate) fn autoupdate() -> Result<String, String> {
    Ok(t!("Автообновление отключено в локальной сборке.", "Automatic updates are disabled in this offline build.", zh: "纯本地版本已禁用自动更新，请使用本地安装包更新。").into())
}

pub(crate) fn updater_sync() {
    let _ = run("schtasks", &["/delete", "/tn", TASK, "/f"]);
    if PLUGINS.iter().any(|p| (p.installed)()) {
        soft(t!("ошибка регистрации локального удаления", "could not register the offline uninstaller", zh: "无法注册本地卸载程序"), register());
        soft(t!("ошибка локальных правил сети", "could not apply offline firewall rules", zh: "无法应用本地版本的联网拦截规则"), sync_firewall());
    } else {
        let _ = run("reg", &["delete", ARP, "/f"]);
        let _ = run("powershell", &["-NoProfile", "-NonInteractive", "-Command", "Get-NetFirewallRule -Group 'WinRust Offline' -ErrorAction SilentlyContinue | Remove-NetFirewallRule"]);
        let _ = fs::remove_dir_all(home());
    }
}

/// Defense in depth: deny outbound traffic from each installed product executable, including the local installer.
fn sync_firewall() -> Result<(), String> {
    let pf = program_files();
    let dirs = [home(), prog_dir(), tm_dir(), bar_dir(), rx_dir(), files_dir(), db_dir(), pf.join("wiztree"), pf.join("photoview"), pf.join("rust-settings"), pf.join("purge")];
    let mut paths: Vec<String> = dirs.iter().flat_map(|d| fs::read_dir(d).into_iter().flatten().flatten())
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")))
        .map(|e| format!("'{}'", e.path().display().to_string().replace('\'', "''"))).collect();
    paths.sort();
    paths.dedup();
    let script = format!(
        "$ErrorActionPreference='Stop'; $paths=@({}); foreach($p in $paths) {{ \
         $name='WinRustOffline-'+[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($p)); \
         $rule=Get-NetFirewallRule -Name $name -ErrorAction SilentlyContinue; \
         if($rule) {{ Set-NetFirewallRule -Name $name -Enabled True -Direction Outbound -Action Block -Profile Any }} \
         else {{ New-NetFirewallRule -Name $name -DisplayName ('WinRust Offline: '+[IO.Path]::GetFileName($p)) -Group 'WinRust Offline' -Program $p -Direction Outbound -Action Block -Profile Any -Enabled True | Out-Null }} }}",
        paths.join(",")
    );
    run("powershell", &["-NoProfile", "-NonInteractive", "-Command", &script])
}

fn register() -> Result<(), String> {
    let me = env::current_exe().map_err(|e| e.to_string())?;
    fs::create_dir_all(home()).map_err(|e| e.to_string())?;
    let same = me.canonicalize().ok().zip(self_exe().canonicalize().ok()).is_some_and(|(a, b)| a == b);
    if !same { put(&me, &self_exe())?; }
    let exe = self_exe().display().to_string();
    let uninstall = format!("\"{exe}\" rollback --yes");
    let vals = [("DisplayName", "REG_SZ", "WinRust Offline"), ("DisplayVersion", "REG_SZ", env!("CARGO_PKG_VERSION")), ("Publisher", "REG_SZ", "Local build"), ("DisplayIcon", "REG_SZ", &exe), ("UninstallString", "REG_SZ", &uninstall), ("NoModify", "REG_DWORD", "1"), ("NoRepair", "REG_DWORD", "1")];
    for (name, kind, data) in vals {
        run("reg", &["add", ARP, "/v", name, "/t", kind, "/d", data, "/f"])?;
    }
    fs::write(home().join("version.txt"), current()).map_err(|e| e.to_string())
}
