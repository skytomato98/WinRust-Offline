//! Mods: small text files in %APPDATA%\WinRust\mods\*.txt that add hotkeys, search-card commands and programs to start
//! at logon. The mod store (in the search card, type `mods`) lists `mods/index.txt` of the GitHub repository and installs
//! a mod by downloading its file into that folder; anyone can add a mod with a pull request.
//!
//! ```text
//! # Quick terminal
//! hotkey Win+Shift+T = wt.exe
//! command Restart Wi-Fi = netsh interface set interface "Wi-Fi" disable
//! startup Clipboard tool = ditto.exe
//! ```
//!
//! rs-launcher reads them (with the user's own rights, never elevated) each time the card opens.
use std::path::PathBuf;

#[derive(Debug, PartialEq, Clone)]
pub enum Mod {
    /// RegisterHotKey modifiers (MOD_ALT 1, MOD_CONTROL 2, MOD_SHIFT 4, MOD_WIN 8), virtual key, command line.
    Hotkey { mods: u32, vk: u32, cmd: String },
    Command { name: String, cmd: String },
    /// Started once when the search card starts (at logon), and right after the mod is installed.
    Startup { name: String, cmd: String },
}

pub fn dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"WinRust\mods"))
}

/// External command mods are disabled in the offline build.
pub fn load() -> Vec<Mod> { vec![] }

pub fn parse(text: &str) -> Vec<Mod> {
    text.lines().filter_map(line).collect()
}

fn line(l: &str) -> Option<Mod> {
    let l = l.trim().trim_start_matches('\u{FEFF}');
    let (kind, rest) = l.split_once(char::is_whitespace)?;
    let (what, cmd) = rest.split_once('=')?;
    let (what, cmd) = (what.trim(), cmd.trim());
    if cmd.is_empty() || what.is_empty() {
        return None;
    }
    match kind.to_ascii_lowercase().as_str() {
        "hotkey" => combo(what).map(|(mods, vk)| Mod::Hotkey { mods, vk, cmd: cmd.into() }),
        "command" => Some(Mod::Command { name: what.into(), cmd: cmd.into() }),
        "startup" => Some(Mod::Startup { name: what.into(), cmd: cmd.into() }),
        _ => None,
    }
}

/// "Win+Shift+T" → (MOD_WIN | MOD_SHIFT, 'T'). At least one modifier: a bare key would be taken from every app.
pub fn combo(s: &str) -> Option<(u32, u32)> {
    let (mut mods, mut vk) = (0, None);
    for p in s.split('+').map(str::trim) {
        match p.to_ascii_lowercase().as_str() {
            "win" => mods |= 8,
            "ctrl" | "control" => mods |= 2,
            "alt" => mods |= 1,
            "shift" => mods |= 4,
            k if vk.is_none() => vk = Some(key(k)?),
            _ => return None,
        }
    }
    (mods != 0).then_some(())?;
    Some((mods, vk?))
}

fn key(k: &str) -> Option<u32> {
    let b = k.as_bytes();
    if b.len() == 1 && b[0].is_ascii_alphanumeric() {
        return Some(b[0].to_ascii_uppercase() as u32);
    }
    if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).filter(|n| (1..=24).contains(n)) {
        return Some(0x6F + n);
    }
    Some(match k {
        "space" => 0x20,
        "enter" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "home" => 0x24,
        "end" => 0x23,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        "delete" | "del" => 0x2E,
        "insert" | "ins" => 0x2D,
        _ => return None,
    })
}

// ---------- the store ----------

// Legacy catalog callers fail closed; this build has no remote store URL.
pub const STORE: &str = "";
pub const HOWTO: &str = "";

/// One line of `mods/index.txt`: `file.txt | Name | What it does | Author` (author optional).
#[derive(Debug, PartialEq, Clone, Default)]
pub struct Entry {
    pub file: String,
    pub name: String,
    pub desc: String,
    pub author: String,
}

pub fn parse_index(text: &str) -> Vec<Entry> {
    text.lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter_map(|l| {
            let mut p = l.splitn(4, '|').map(str::trim);
            let (file, name, desc, author) = (p.next()?, p.next()?, p.next().unwrap_or(""), p.next().unwrap_or(""));
            (safe_file(file) && !name.is_empty()).then(|| Entry { file: file.into(), name: name.into(), desc: desc.into(), author: author.into() })
        })
        .collect()
}

/// A plain `name.txt` (command mod) or `name.rhai` (script mod): the file name from the catalog becomes a path, so no
/// folders, no `..`.
pub fn safe_file(f: &str) -> bool {
    f.strip_suffix(".txt").or_else(|| f.strip_suffix(".rhai")).is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
}

/// No downloader is available in the offline build, including script-host fetch calls.
pub fn fetch(_url: &str) -> Option<String> { None }

pub fn catalog() -> Option<Vec<Entry>> {
    fetch(&format!("{STORE}index.txt")).map(|t| parse_index(&t))
}

pub fn installed(file: &str) -> bool {
    safe_file(file) && dir().is_some_and(|d| d.join(file).is_file())
}

/// Saves a downloaded mod. A command mod is refused when it has no line a mod can use (a 404 page, a typo); a script mod
/// is checked by the caller (it compiles it) before this.
pub fn install(file: &str, text: &str) -> Result<Vec<Mod>, String> {
    let mods = parse(text);
    if !safe_file(file) || (mods.is_empty() && !file.ends_with(".rhai")) {
        return Err(format!("{file}: not a mod"));
    }
    let d = dir().ok_or("no APPDATA")?;
    std::fs::create_dir_all(&d).and_then(|_| std::fs::write(d.join(file), text)).map_err(|e| e.to_string())?;
    Ok(mods)
}

pub fn remove(file: &str) -> Result<(), String> {
    let d = dir().filter(|_| safe_file(file)).ok_or("bad name")?;
    std::fs::remove_file(d.join(file)).map_err(|e| e.to_string())
}
