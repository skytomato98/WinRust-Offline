//! Restore the saved running state in the order Windows allows.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ServiceState {
    Stopped = 1,
    Running = 4,
}

impl ServiceState {
    pub(crate) fn from_status(value: u32) -> Option<Self> {
        match value {
            1 => Some(Self::Stopped),
            4 => Some(Self::Running),
            _ => None,
        }
    }
}

pub(crate) fn restore_start_and_state(
    start: u32,
    state: ServiceState,
    needs_temporary_enable: impl FnOnce() -> Result<bool, String>,
    set_start: impl Fn(u32) -> Result<(), String>,
    set_state: impl FnOnce(ServiceState) -> Result<(), String>,
) -> Result<(), String> {
    // Changing a running service to disabled does not stop it, but a disabled
    // service cannot be started. This can occur when someone disabled a service
    // without stopping it before installing rust-explorer.
    const DISABLED: u32 = 4;
    if start == DISABLED && state == ServiceState::Running {
        let started = needs_temporary_enable().and_then(|enable| {
            if enable {
                const MANUAL: u32 = 3;
                set_start(MANUAL)?;
            }
            set_state(state)
        });
        let disabled = set_start(DISABLED);
        return match (started, disabled) {
            (Err(start), Err(mode)) => Err(format!("{start}; {mode}")),
            (result, mode) => result.and(mode),
        };
    }

    set_start(start)?;
    set_state(state)
}
