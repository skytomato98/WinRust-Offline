//! Snapshot and restore the DWORDs changed by rust-explorer.

pub(crate) type Dword<'a> = (&'a str, &'a str);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OriginalDword {
    Present(u32),
    Absent,
}

pub(crate) struct OptionalDwordBackup<'a> {
    pub(crate) target: Dword<'a>,
    pub(crate) saved: Dword<'a>,
    pub(crate) absent: Dword<'a>,
}

impl<'a> OptionalDwordBackup<'a> {
    pub(crate) fn load(&self, read: impl Fn(Dword<'a>) -> Result<Option<u32>, String>) -> Result<Option<OriginalDword>, String> {
        match (read(self.saved)?, read(self.absent)?) {
            (Some(old), None) => Ok(Some(OriginalDword::Present(old))),
            (None, Some(1)) => Ok(Some(OriginalDword::Absent)),
            (None, None) => Ok(None),
            _ => Err(format!("{}: invalid snapshot for {}", self.saved.0, self.target.1)),
        }
    }

    pub(crate) fn capture(
        &self,
        read: impl Fn(Dword<'a>) -> Result<Option<u32>, String>,
        write: impl Fn(Dword<'a>, u32) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.load(&read)?.is_some() {
            return Ok(());
        }
        let original = read(self.target)?;
        // Keep a baseline that was saved while we read the live setting.
        if self.load(&read)?.is_some() {
            return Ok(());
        }
        match original {
            Some(old) => write(self.saved, old),
            None => write(self.absent, 1),
        }
    }

    pub(crate) fn restore(
        &self,
        read: impl Fn(Dword<'a>) -> Result<Option<u32>, String>,
        write: impl Fn(Dword<'a>, u32) -> Result<(), String>,
        remove: impl Fn(Dword<'a>) -> Result<(), String>,
    ) -> Result<bool, String> {
        match self.load(read)? {
            Some(OriginalDword::Present(old)) => write(self.target, old)?,
            Some(OriginalDword::Absent) => remove(self.target)?,
            None => return Ok(false),
        }
        Ok(true)
    }
}

pub(crate) fn backup_and_set<'a>(
    setting: Dword<'a>,
    backup: Dword<'a>,
    new: u32,
    read: impl Fn(Dword<'a>) -> Result<Option<u32>, String>,
    write: impl Fn(Dword<'a>, u32) -> Result<(), String>,
) -> Result<bool, String> {
    let Some(old) = read(setting)? else { return Ok(false) };
    if old == new {
        return Ok(false);
    }
    if read(backup)?.is_none() {
        write(backup, old)?;
    }
    write(setting, new)?;
    Ok(true)
}

pub(crate) fn restore<'a>(
    setting: Dword<'a>,
    backup: Dword<'a>,
    read: impl Fn(Dword<'a>) -> Result<Option<u32>, String>,
    write: impl Fn(Dword<'a>, u32) -> Result<(), String>,
) -> Result<bool, String> {
    let Some(old) = read(backup)? else { return Ok(false) };
    if read(setting)? != Some(old) {
        write(setting, old)?;
    }
    Ok(true)
}
