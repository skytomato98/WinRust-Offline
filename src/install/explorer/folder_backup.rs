//! Check that a registry export belongs to one folder verb before replaying it.
const HEADER: &str = "Windows Registry Editor Version 5.00";

pub(crate) fn retarget(data: &[u8], user: &str, verb: &str) -> Result<Vec<u8>, String> {
    let bytes = data.strip_prefix(&[0xff, 0xfe]).ok_or("expected a UTF-16 registry export")?;
    let (pairs, extra) = bytes.as_chunks::<2>();
    if !extra.is_empty() {
        return Err("truncated registry export".into());
    }
    let words: Vec<_> = pairs.iter().copied().map(u16::from_le_bytes).collect();
    let text = String::from_utf16(&words).map_err(|e| e.to_string())?;

    let old_root = format!(r"HKEY_CURRENT_USER\{verb}");
    let root = format!(r"HKEY_USERS\{user}\{verb}");
    let mut lines = text.lines();
    if lines.next() != Some(HEADER) {
        return Err("invalid registry export header".into());
    }
    let mut output = format!("{HEADER}\r\n");
    let mut found_root = false;
    for line in lines {
        if let Some(section) = line.trim_start().strip_prefix('[') {
            let section = section.trim_end().strip_suffix(']').ok_or("invalid registry key section")?;
            let suffix = [&root, &old_root].iter().find_map(|prefix| {
                let head = section.get(..prefix.len())?;
                let tail = &section[prefix.len()..];
                (head.eq_ignore_ascii_case(prefix) && (tail.is_empty() || tail.starts_with('\\'))).then_some(tail)
            }).ok_or("registry export targets a different account or folder verb")?;
            found_root |= suffix.is_empty();
            output.push_str(&format!("[{root}{suffix}]"));
        } else {
            output.push_str(line);
        }
        output.push_str("\r\n");
    }
    if !found_root {
        return Err("registry export is missing its root key".into());
    }
    Ok([0xff, 0xfe].into_iter().chain(output.encode_utf16().flat_map(u16::to_le_bytes)).collect())
}

pub(crate) enum RegistryString {
    Absent,
    Text(String),
    OtherType,
}

impl RegistryString {
    pub(crate) fn allows_direct_command(&self) -> bool {
        match self {
            Self::Absent => true,
            Self::Text(value) => value.is_empty(),
            Self::OtherType => false,
        }
    }
}

pub(crate) fn uses_executable(command: &str, executable: &str) -> bool {
    let command = command.trim_start_matches([' ', '\t']);
    let path = if let Some(quoted) = command.strip_prefix('"') {
        let Some((path, rest)) = quoted.split_once('"') else { return false };
        if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
            return false;
        }
        path
    } else {
        command.split([' ', '\t']).next().unwrap_or_default()
    };
    path.eq_ignore_ascii_case(executable)
}

pub(crate) fn restore_export<P>(
    data: &[u8],
    user: &str,
    verb: &str,
    stage: impl FnOnce(Vec<u8>) -> Result<P, String>,
    clear: impl FnOnce() -> Result<(), String>,
    import: impl FnOnce(P) -> Result<(), String>,
) -> Result<(), String> {
    // Validate and stage the replacement before removing the current binding.
    let staged = stage(retarget(data, user, verb)?)?;
    clear()?;
    import(staged)
}
