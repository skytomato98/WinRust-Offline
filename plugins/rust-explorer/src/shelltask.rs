//! Shell actions run in their own OLE apartment. Only completion messages touch the UI.
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const DONE: u32 = WM_APP + 11;
static PENDING: AtomicUsize = AtomicUsize::new(0);

pub struct Completion {
    pub refresh: bool,
    pub error: Option<String>,
}

pub fn busy() -> bool { PENDING.load(Relaxed) != 0 }

/// Each action owns its arguments and COM objects. Keep the window alive until DONE
/// so closing it cannot terminate a file operation or invalidate its owner HWND.
pub fn spawn(h: isize, refresh: bool, f: impl FnOnce() -> Result<(), String> + Send + 'static) {
    PENDING.fetch_add(1, Relaxed);
    let run = std::thread::Builder::new().name("explorer-shell".into()).spawn(move || {
        let result = unsafe { OleInitialize(None) };
        let error = match result {
            Ok(()) => {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
                    .unwrap_or_else(|_| Err("The file operation stopped unexpectedly.".into()));
                unsafe { OleUninitialize() };
                result.err()
            }
            Err(e) => Some(e.to_string()),
        };
        let msg = Box::into_raw(Box::new(Completion { refresh, error }));
        if unsafe { PostMessageW(h as _, DONE, msg as usize, 0) } == 0 {
            unsafe { drop(Box::from_raw(msg)); }
            PENDING.fetch_sub(1, Relaxed);
        }
    });
    if let Err(e) = run {
        PENDING.fetch_sub(1, Relaxed);
        super::warn(h as _, &e.to_string());
    }
}

/// Called by the UI before displaying any completion error.
pub unsafe fn complete(wp: usize) -> Completion {
    let result = unsafe { *Box::from_raw(wp as *mut Completion) };
    PENDING.fetch_sub(1, Relaxed);
    result
}

pub fn can_close(h: isize) -> bool {
    if !busy() { return true; }
    super::warn(h as _, winrust_common::t!("Дождитесь завершения операции с файлами.", "Please wait for the file operation to finish.", ja: "ファイル操作が完了するまでお待ちください。", pt: "Aguarde a conclusão da operação de arquivos.", zh: "文件操作仍在进行，请完成或取消操作后再关闭窗口。"));
    false
}
