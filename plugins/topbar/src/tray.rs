//! topbar: tray (split out of main.rs; shares its items through `super::*`).
use super::*;
use windows_sys::Win32::UI::Controls::WM_MOUSEHOVER;

/// First top-level window of the class that is not our own tray host (explorer's real taskbar).
pub(crate) unsafe fn find_other(class: &str) -> HWND {
    let (c, mut h) = (wide(class), null_mut());
    loop {
        h = FindWindowExW(null_mut(), h, c.as_ptr(), null());
        if h.is_null() || h != HOST.get() {
            return h;
        }
    }
}

/// Explorer's taskbars: the primary first (may be null), then one per other monitor. All of them: a second monitor's taskbar
/// left visible made every tick re-hide the others, which explorer then showed again (5 Hz flicker, #252).
pub(crate) unsafe fn tray() -> Vec<HWND> {
    let (c, mut h, mut v) = (wide("Shell_SecondaryTrayWnd"), null_mut(), vec![find_other("Shell_TrayWnd")]);
    loop {
        h = FindWindowExW(null_mut(), h, c.as_ptr(), null());
        if h.is_null() {
            return v;
        }
        if h != HOST.get() {
            v.push(h);
        }
    }
}

/// Tells every app to re-register its tray icon with whichever Shell_TrayWnd is found first.
pub(crate) unsafe fn announce() {
    PostMessageW(HWND_BROADCAST, RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), 0, 0);
}

pub(crate) fn hide_onedrive() -> bool {
    // topbar.cfg sits next to the exe (the launcher writes it); no file or no line = OneDrive hidden
    std::env::current_exe().ok().and_then(|e| std::fs::read_to_string(e.with_file_name("topbar.cfg")).ok()).is_none_or(|c| !c.contains("hide_onedrive=0"))
}

/// Explorer's volume, network and power icons ({7820AE73/74/75-23E3-4229-82C1-E41CB67D5B9C}): the bar draws those itself.
/// Its other icons (printer queue, Safely Remove Hardware, microphone in use) stay (#127).
fn own_icon(guid: &[u8; 16]) -> bool {
    matches!(guid[0], 0x73..=0x75) && guid[1..] == [0xAE, 0x20, 0x78, 0xE3, 0x23, 0x29, 0x42, 0x82, 0xC1, 0xE4, 0x1C, 0xB6, 0x7D, 0x5B, 0x9C]
}

/// WM_COPYDATA (dwData 1) from Shell_NotifyIcon: u32 magic, u32 NIM_*, then the platform-neutral NOTIFYICONDATA
/// (32-bit handles): hWnd@12 uID@16 uFlags@20 callback@24 hIcon@28 dwState@288 mask@292 version@808 guid@944.
pub(crate) unsafe fn tray_msg(d: &[u8]) {
    let u = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
    let (op, flags, uid) = (u(4), u(20), u(16));
    let h = u(12) as i32 as isize as HWND;
    let guid: [u8; 16] = if flags & 0x20 != 0 { d[944..960].try_into().unwrap() } else { [0; 16] };
    TAPPS.with_borrow_mut(|t| {
        let pos = t.iter().position(|x| x.hwnd == h && x.uid == uid && x.guid == guid);
        match (op, pos) {
            (2, Some(i)) => {
                DestroyIcon(t.remove(i).icon);
            }
            (4, Some(i)) => t[i].ver = u(808),
            (0 | 1, _) => {
                let i = match pos {
                    Some(i) => i,
                    None if op == 1 => return, // modify of an icon we never saw
                    None => {
                        let exe = exe_of(h);
                        let n = exe.rsplit('\\').next().unwrap_or("");
                        if (n == "explorer.exe" && own_icon(&guid)) || n == "topbar.exe" || (n == "onedrive.exe" && hide_onedrive()) {
                            return; // the system's own icons are drawn by the bar itself
                        }
                        t.push(TIcon { hwnd: h, uid, guid, icon: null_mut(), cb: 0, ver: 0, hidden: false, tip: String::new(), key: n.to_string() });
                        t.len() - 1
                    }
                };
                let x = &mut t[i];
                if flags & 1 != 0 {
                    x.cb = u(24);
                }
                if flags & 2 != 0 {
                    let ic = CopyIcon(u(28) as i32 as isize as HICON);
                    if !ic.is_null() {
                        if !x.icon.is_null() {
                            DestroyIcon(x.icon);
                        }
                        x.icon = ic;
                    }
                }
                if flags & 4 != 0 {
                    let w: Vec<u16> = d[32..288].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&c| c != 0).collect();
                    x.tip = String::from_utf16_lossy(&w);
                }
                if flags & 8 != 0 && u(292) & 1 != 0 {
                    x.hidden = u(288) & 1 != 0; // NIS_HIDDEN
                }
            }
            _ => {}
        }
    });
    ICON_HOSTS.with_borrow_mut(|hosts| hosts.retain(|&(hwnd, uid), _| TAPPS.with_borrow(|t|
        t.iter().any(|x| !x.hidden && x.hwnd as usize == hwnd && x.uid == uid))));
    KNOWN_POPUPS.with_borrow_mut(|popups| popups.retain(|&(hwnd, uid), _| TAPPS.with_borrow(|t|
        t.iter().any(|x| !x.hidden && x.hwnd as usize == hwnd && x.uid == uid))));
    if let Some(hover) = HOVERED_ICON.get() {
        let present = TAPPS.with_borrow(|t| t.iter().any(|x| !x.hidden && (x.hwnd, x.uid, x.cb, x.ver) == hover.target));
        if !present { finish_tray_leave(hover.host); }
    }
}

/// WM_COPYDATA (dwData 3) from Shell_NotifyIconGetRect: u32 magic, u32 op, size, pad, hWnd@16 uID@20 guid@24.
/// Op 1 wants the icon's left / top, op 2 its width / height, packed in one LRESULT.
fn icon_query(d: &[u8]) -> Option<(u32, isize, u32, [u8; 16])> {
    let u = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
    (d.len() >= 40).then(|| (u(4), u(16) as i32 as isize, u(20), d[24..40].try_into().unwrap()))
}

/// A tray location belongs to its icon and host, not to the pointer. Electron/QQ may
/// query asynchronously, after WM_MOUSELEAVE or while the pointer is over its popup.
unsafe fn icon_rect(d: &[u8]) -> Option<LRESULT> {
    let (op, h, uid, guid) = icon_query(d)?;
    if !matches!(op, 1 | 2) { return None; }
    let (index, key) = TAPPS.with_borrow(|t| t.iter().enumerate().find(|(_, x)| !x.hidden && if guid != [0; 16] {
        x.guid == guid
    } else { x.hwnd as isize == h && x.uid == uid }).map(|(i, x)| (i, (x.hwnd as usize, x.uid))))?;
    let last = ICON_HOSTS.with_borrow(|hosts| hosts.get(&key).copied());
    let primary = BAR.load(Relaxed) as HWND;
    let hosts = last.into_iter().chain([primary, TRAYFLY.get()]).chain(second::tray_hosts());
    let mut bounds = None;
    for host in hosts {
        if let Some(r) = drawn_icon_rect(host, index) {
            bounds = Some(r);
            break;
        }
    }
    // A closed overflow has no drawn icon. Anchor it to the primary chevron until opened.
    let r = bounds.or_else(|| primary_tray_rect(primary, 0))?;
    let (a, b) = if op == 1 { (r.left, r.top) } else { (r.right - r.left, r.bottom - r.top) };
    Some(((a as u32 & 0xffff) | (b as u32) << 16) as i32 as LRESULT)
}

unsafe fn screen_rect(host: HWND, mut r: RECT) -> RECT {
    MapWindowPoints(host, null_mut(), &mut r as *mut RECT as *mut POINT, 2);
    r
}

unsafe fn primary_tray_rect(host: HWND, slot: usize) -> Option<RECT> {
    if host.is_null() || IsWindowVisible(host) == 0 { return None; }
    let pos = bar_layout(host).apps.0 + slot as i32 * sc(24);
    let size = icon_sc(16);
    let (left, top) = if vert() { ((bar_h() - size) / 2, pos + (sc(24) - size) / 2) }
        else { (pos + (sc(24) - size) / 2, (bar_h() - size) / 2) };
    Some(screen_rect(host, RECT { left, top, right: left + size, bottom: top + size }))
}

unsafe fn drawn_icon_rect(host: HWND, index: usize) -> Option<RECT> {
    if host.is_null() || IsWindowVisible(host) == 0 { return None; }
    if host == BAR.load(Relaxed) as HWND {
        return primary_tray_rect(host, bar_idx().iter().position(|&i| i == index)? + 1);
    }
    let r = if host == TRAYFLY.get() {
        let slot = over_idx().iter().position(|&i| i == index)?;
        let (cols, _, _) = fly_size();
        let left = sc(8) + (slot % cols) as i32 * sc(FCELL) + sc(19) - sc(16) / 2;
        let top = sc(8) + (slot / cols) as i32 * sc(FCELL) + sc(18) - sc(16) / 2;
        RECT { left, top, right: left + sc(16), bottom: top + sc(16) }
    } else { second::icon_bounds(host, index)? };
    Some(screen_rect(host, r))
}

/// What ITaskbarList asks of the task band, applied to `skip`: DeleteTab (HSHELL_WINDOWDESTROYED for a window that lives
/// on) takes the window's button away, AddTab (HSHELL_WINDOWCREATED) gives it back. Closed windows are forgotten.
/// true = the window's button comes or goes.
fn taskband(skip: &mut Vec<HWND>, code: WPARAM, w: HWND, alive: impl Fn(HWND) -> bool) -> bool {
    skip.retain(|&x| alive(x));
    let had = skip.contains(&w);
    match code {
        2 if !had && alive(w) => skip.push(w),
        1 if had => skip.retain(|&x| x != w),
        _ => return false,
    }
    true
}

pub(crate) unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg != 0 && msg == SH_MSG.get() {
        // ITaskbarList on the task band we named in TaskbandHWND. Tauri's skipTaskbar works this way, and Tauri sends it again
        // when the bar announces itself (TaskbarCreated), so a restarted bar learns it too.
        if SKIP.with_borrow_mut(|s| taskband(s, wp, lp as HWND, |x| IsWindow(x) != 0)) {
            let bar = BAR.load(Relaxed) as HWND;
            if !bar.is_null() && !WIN_DIRTY.replace(true) {
                SetTimer(bar, 8, 30, None);
            }
        }
        return 0;
    }
    if msg == WM_COPYDATA {
        let c = &*(lp as *const Cds);
        if c.dw == 1 && c.cb >= 964 {
            tray_msg(std::slice::from_raw_parts(c.p, c.cb as usize));
            second::invalidate(); // the icons kept on the other monitors' bars
            return 1;
        }
        if c.dw == 3 && c.cb >= 40 {
            if let Some(r) = icon_rect(std::slice::from_raw_parts(c.p, c.cb as usize)) {
                return r;
            }
        }
        // SHAppBarMessage (our own bar's work-area reservation, ABM_SETSTATE...) also goes to "Shell_TrayWnd": hand it to explorer's
        // with a timeout: a hung explorer must not freeze the bar
        let mut r = 0usize;
        SendMessageTimeoutW(find_other("Shell_TrayWnd"), msg, wp, lp, SMTO_ABORTIFHUNG, 2000, &mut r);
        return r as LRESULT;
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

thread_local! {
    static LAST_CLICK: Cell<(usize, u32, u32)> = const { Cell::new((0, 0, 0)) }; // (icon window, icon id, tick) of the last left click
    static HOVERED_ICON: Cell<Option<TrayHover>> = const { Cell::new(None) };
    static ICON_HOSTS: RefCell<HashMap<(usize, u32), HWND>> = RefCell::new(HashMap::new());
    static POPUP_WATCH: RefCell<Option<TrayPopupWatch>> = const { RefCell::new(None) };
    static KNOWN_POPUPS: RefCell<HashMap<(usize, u32), HWND>> = RefCell::new(HashMap::new());
}

type TrayTarget = (HWND, u32, u32, u32);
#[derive(Clone, Copy)]
struct TrayHover {
    host: HWND,
    target: TrayTarget,
    bounds: RECT,
    point: POINT,
    opened: bool,
}
pub(crate) const TRAY_HOVER_TIMER: usize = 42;
pub(crate) const TRAY_POPUP_TIMER: usize = 43;

struct TrayPopupWatch {
    host: HWND,
    target: TrayTarget,
    pid: u32,
    before: Vec<HWND>,
    popup: HWND,
    corrected: bool,
    left: Option<std::time::Instant>,
    started: std::time::Instant,
    masked: bool,
    revealed: bool,
    settled: Option<((i32, i32, i32, i32), std::time::Instant)>,
}

/// Keep a pending QQ panel out of composition while its asynchronous layout settles.
/// Unlike alpha changes this does not interfere with Electron's layered-window renderer.
struct PopupMask {
    hwnd: HWND,
    pid: u32,
    saved: HRGN,
}

// USER window/region APIs accept cross-thread handles. The mutex owns each saved
// region until it is restored; a raw handle is never dereferenced by Rust.
unsafe impl Send for PopupMask {}

impl Drop for PopupMask {
    fn drop(&mut self) {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(self.hwnd, &mut pid);
            if pid != self.pid || SetWindowRgn(self.hwnd, self.saved, 1) == 0 {
                if !self.saved.is_null() { DeleteObject(self.saved); }
            }
        }
    }
}

unsafe fn mask_popup(hwnd: HWND, pid: u32) -> Option<PopupMask> {
    let mut saved = CreateRectRgn(0, 0, 0, 0);
    if saved.is_null() { return None; }
    if GetWindowRgn(hwnd, saved) == 0 { DeleteObject(saved); saved = null_mut(); }
    let empty = CreateRectRgn(0, 0, 0, 0);
    if empty.is_null() || SetWindowRgn(hwnd, empty, 0) == 0 {
        if !empty.is_null() { DeleteObject(empty); }
        if !saved.is_null() { DeleteObject(saved); }
        return None;
    }
    Some(PopupMask { hwnd, pid, saved })
}

struct PopupGate {
    pid: u32,
    min_width: i32,
    max_width: i32,
    min_height: i32,
    pool_size: (i32, i32),
    before: Vec<usize>,
    masks: HashMap<usize, PopupMask>,
    revealed: Vec<usize>,
    until: std::time::Instant,
}

fn popup_gate() -> &'static std::sync::Mutex<Option<PopupGate>> {
    static GATE: std::sync::OnceLock<std::sync::Mutex<Option<PopupGate>>> = std::sync::OnceLock::new();
    GATE.get_or_init(|| std::sync::Mutex::new(None))
}

unsafe fn gate_panel(hwnd: HWND) {
    let Ok(mut gate) = popup_gate().lock() else { return; };
    let Some(gate) = gate.as_mut() else { return; };
    let key = hwnd as usize;
    if std::time::Instant::now() > gate.until || gate.before.contains(&key) || gate.revealed.contains(&key) {
        return;
    }
    let panel = qq_panel_sized(hwnd, gate.pid, gate.min_width, gate.max_width, gate.min_height);
    if gate.masks.contains_key(&key) {
        // QQ reuses an initially resizable BrowserWindow from a hidden pool. If it
        // becomes a normal window instead, restore it immediately without moving it.
        if IsWindowVisible(hwnd) != 0 && !panel {
            gate.masks.remove(&key);
            gate.revealed.push(key);
        }
        return;
    }
    if !panel && !qq_pool_window(hwnd, gate.pid, gate.pool_size) { return; }
    if let Some(mask) = mask_popup(hwnd, gate.pid) { gate.masks.insert(key, mask); }
}

fn popup_gate_start(pid: u32, before: &[HWND]) {
    static WORKER: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    WORKER.get_or_init(|| {
        let (ready, wait) = std::sync::mpsc::sync_channel(0);
        std::thread::spawn(move || unsafe {
            use windows_sys::Win32::UI::Accessibility::*;
            windows_sys::Win32::System::Threading::SetThreadPriority(
                windows_sys::Win32::System::Threading::GetCurrentThread(), 2);
            unsafe extern "system" fn event(_: HWINEVENTHOOK, ev: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
                if object == 0 && child == 0 && !hwnd.is_null() && matches!(ev, 0x8000 | 0x8002 | 0x800B) { gate_panel(hwnd); }
            }
            // Separate message loop: painting/layout on the taskbar must not delay a pre-show mask.
            let hook = SetWinEventHook(0x8000, 0x800B, null_mut(), Some(event), 0, 0, 2);
            let _ = ready.send(());
            if hook.is_null() { return; }
            let mut msg: MSG = zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 { TranslateMessage(&msg); DispatchMessageW(&msg); }
            UnhookWinEvent(hook);
        });
        let _ = wait.recv();
    });
    if let Ok(mut gate) = popup_gate().lock() {
        *gate = Some(PopupGate { pid, min_width: sc(80), max_width: sc(480), min_height: sc(60), pool_size: (sc(800), sc(600)),
            before: before.iter().map(|&h| h as usize).collect(), masks: HashMap::new(), revealed: Vec::new(),
            until: std::time::Instant::now() + std::time::Duration::from_millis(1500) });
    }
    // A pooled HWND may predate this hover, so a create event alone is insufficient.
    for hwnd in unsafe { all_process_windows(pid) } { unsafe { gate_panel(hwnd); } }
}

fn popup_masked(hwnd: HWND) -> bool {
    popup_gate().lock().ok().is_some_and(|gate| gate.as_ref().is_some_and(|gate| gate.masks.contains_key(&(hwnd as usize))))
}

fn popup_reveal(hwnd: HWND) {
    if let Ok(mut gate) = popup_gate().lock() {
        if let Some(gate) = gate.as_mut() {
            gate.revealed.push(hwnd as usize);
            gate.masks.clear();
        }
    }
}

unsafe fn popup_gate_stop() {
    if let Ok(mut gate) = popup_gate().lock() {
        if let Some(gate) = gate.take() {
            for mask in gate.masks.values() { if IsWindow(mask.hwnd) != 0 { ShowWindow(mask.hwnd, SW_HIDE); } }
            drop(gate);
        }
    }
}

unsafe fn qq_pool_window(hwnd: HWND, pid: u32, size: (i32, i32)) -> bool {
    let mut owner = 0;
    GetWindowThreadProcessId(hwnd, &mut owner);
    if owner != pid || IsWindowVisible(hwnd) != 0 { return false; }
    let mut r: RECT = zeroed();
    GetWindowRect(hwnd, &mut r);
    if (r.right - r.left, r.bottom - r.top) != size { return false; }
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if ex & WS_EX_APPWINDOW != 0 { return false; }
    let mut class = [0u16; 64];
    let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
    String::from_utf16_lossy(&class[..len.max(0) as usize]) == "Chrome_WidgetWin_1"
}

unsafe fn qq_panel(hwnd: HWND, pid: u32) -> bool {
    qq_panel_sized(hwnd, pid, sc(80), sc(480), sc(60))
}

unsafe fn qq_panel_sized(hwnd: HWND, pid: u32, min_width: i32, max_width: i32, min_height: i32) -> bool {
    let mut owner = 0;
    GetWindowThreadProcessId(hwnd, &mut owner);
    if owner != pid || hwnd == GetForegroundWindow() { return false; }
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    let mut class = [0u16; 64];
    let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
    let mut r: RECT = zeroed();
    GetWindowRect(hwnd, &mut r);
    ex & WS_EX_APPWINDOW == 0 && style & (WS_THICKFRAME | WS_SYSMENU) == 0
        && String::from_utf16_lossy(&class[..len.max(0) as usize]) == "Chrome_WidgetWin_1"
        && r.right - r.left >= min_width && r.right - r.left <= max_width && r.bottom - r.top >= min_height
}

pub(crate) unsafe fn tray_popup_event(event: u32, hwnd: HWND) {
    if !matches!(event, 0x8000 | 0x8002 | 0x800B) { return; }
    gate_panel(hwnd);
    POPUP_WATCH.with_borrow_mut(|watch| {
        let Some(watch) = watch else { return; };
        if watch.started.elapsed().as_millis() > 1500 || watch.revealed
            || !watch.popup.is_null() && watch.popup != hwnd && IsWindowVisible(watch.popup) != 0 && qq_panel(watch.popup, watch.pid)
            || watch.before.contains(&hwnd)
            || !qq_panel(hwnd, watch.pid) { return; }
        if !popup_masked(hwnd) { return; }
        watch.popup = hwnd;
        watch.masked = true;
    });
    tray_popup_tick();
}

unsafe fn all_process_windows(pid: u32) -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> i32 {
        let (pid, windows) = &mut *(data as *mut (u32, Vec<HWND>));
        let mut owner = 0;
        GetWindowThreadProcessId(hwnd, &mut owner);
        if owner == *pid { windows.push(hwnd); }
        1
    }
    let mut data = (pid, Vec::new());
    EnumWindows(Some(collect), &mut data as *mut _ as LPARAM);
    data.1
}

unsafe fn popup_windows(pid: u32) -> Vec<HWND> {
    all_process_windows(pid).into_iter().filter(|&hwnd| IsWindowVisible(hwnd) != 0).collect()
}

unsafe fn watch_tray_popup(host: HWND, target: TrayTarget) {
    // QQ NT clamps its hover panel to the primary display even when getBounds()
    // reports the secondary icon correctly. Observe only this hover's new panel.
    let qq = TAPPS.with_borrow(|t| t.iter().any(|t| (t.hwnd, t.uid, t.cb, t.ver) == target
        && matches!(t.key.as_str(), "qq.exe" | "qqnt.exe")));
    if !qq { return; }
    let mut pid = 0;
    GetWindowThreadProcessId(target.0, &mut pid);
    if pid == 0 { return; }
    let popup = KNOWN_POPUPS.with_borrow(|popups| popups.get(&(target.0 as usize, target.1)).copied())
        .filter(|&hwnd| { let mut owner = 0; GetWindowThreadProcessId(hwnd, &mut owner); owner == pid })
        .unwrap_or(null_mut());
    let secondary = MonitorFromWindow(host, MONITOR_DEFAULTTONEAREST)
        != MonitorFromWindow(BAR.load(Relaxed) as HWND, MONITOR_DEFAULTTONEAREST);
    let before = popup_windows(pid);
    if secondary { popup_gate_start(pid, &before); }
    if secondary && !popup.is_null() && IsWindowVisible(popup) == 0 { gate_panel(popup); }
    POPUP_WATCH.set(Some(TrayPopupWatch { host, target, pid, before, popup,
        corrected: false, left: None, started: std::time::Instant::now(), masked: popup_masked(popup), revealed: false, settled: None }));
    SetTimer(BAR.load(Relaxed) as HWND, TRAY_POPUP_TIMER, 40, None);
}

pub(crate) unsafe fn tray_popup_tick() {
    let mut close = None;
    POPUP_WATCH.with_borrow_mut(|watch| {
        let Some(watch) = watch else { return; };
        if IsWindowVisible(watch.host) == 0 || watch.left.is_some_and(|left| left.elapsed().as_millis() > 220)
            && !popup_contains_pointer(watch.popup) {
            close = Some(watch.host);
            return;
        }
        if watch.started.elapsed().as_millis() > 1500 { popup_reveal(watch.popup); watch.masked = false; watch.revealed = true; }
        if watch.popup.is_null() && watch.started.elapsed().as_millis() > 1500 {
            KillTimer(BAR.load(Relaxed) as HWND, TRAY_POPUP_TIMER);
            return;
        }
        let candidates = if watch.popup.is_null() || IsWindowVisible(watch.popup) == 0 {
            popup_windows(watch.pid)
        } else { vec![watch.popup] };
        for hwnd in candidates {
            if watch.before.contains(&hwnd) && watch.popup != hwnd || IsWindowVisible(hwnd) == 0 || hwnd == GetForegroundWindow() { continue; }
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
            let mut class = [0u16; 64];
            let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
            if ex & WS_EX_TOPMOST == 0 || ex & WS_EX_APPWINDOW != 0 || style & (WS_THICKFRAME | WS_SYSMENU) != 0
                || String::from_utf16_lossy(&class[..len.max(0) as usize]) != "Chrome_WidgetWin_1" { continue; }
            let mut r: RECT = zeroed();
            GetWindowRect(hwnd, &mut r);
            let (width, height) = (r.right - r.left, r.bottom - r.top);
            if width < sc(80) || width > sc(480) || height < sc(80) { continue; }
            let monitor = MonitorFromWindow(watch.host, MONITOR_DEFAULTTONEAREST);
            watch.popup = hwnd;
            KNOWN_POPUPS.with_borrow_mut(|popups| { popups.insert((watch.target.0 as usize, watch.target.1), hwnd); });
            watch.masked = popup_masked(hwnd);
            if !watch.corrected && !watch.masked && MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) == monitor { break; }
            let mut mi: MONITORINFO = zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            if GetMonitorInfoW(monitor, &mut mi) == 0 || width > mi.rcWork.right - mi.rcWork.left
                || height > mi.rcWork.bottom - mi.rcWork.top { continue; }
            let index = TAPPS.with_borrow(|t| t.iter().position(|t| (t.hwnd, t.uid, t.cb, t.ver) == watch.target));
            let Some(icon) = index.and_then(|i| drawn_icon_rect(watch.host, i)) else { continue; };
            let mut host: RECT = zeroed();
            GetWindowRect(watch.host, &mut host);
            let (cx, cy, gap) = ((icon.left + icon.right) / 2, (icon.top + icon.bottom) / 2, sc(6));
            let (x, y) = if watch.host == BAR.load(Relaxed) as HWND && vert() {
                (if host.left <= mi.rcMonitor.left { host.right + gap } else { host.left - width - gap }, cy - height / 2)
            } else { (cx - width / 2, if at_top() { host.bottom + gap } else { host.top - height - gap }) };
            let x = x.clamp(mi.rcWork.left, mi.rcWork.right - width);
            let y = y.clamp(mi.rcWork.top, mi.rcWork.bottom - height);
            let geometry = (x, y, width, height);
            if (r.left, r.top) != (x, y) {
                SetWindowPos(hwnd, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                watch.settled = Some((geometry, std::time::Instant::now()));
            } else if watch.settled.as_ref().is_none_or(|(last, _)| *last != geometry) {
                watch.settled = Some((geometry, std::time::Instant::now()));
            }
            if watch.settled.as_ref().is_some_and(|(_, since)| since.elapsed().as_millis() >= 120) {
                popup_reveal(hwnd);
                watch.masked = false;
                watch.revealed = true;
            }
            watch.popup = hwnd;
            watch.corrected = true;
            break;
        }
    });
    if let Some(host) = close { finish_tray_leave(host); }
}

unsafe fn popup_contains_pointer(popup: HWND) -> bool {
    if popup.is_null() || IsWindowVisible(popup) == 0 { return false; }
    let mut point: POINT = zeroed();
    let mut r: RECT = zeroed();
    GetCursorPos(&mut point);
    GetWindowRect(popup, &mut r);
    point.x >= r.left && point.x < r.right && point.y >= r.top && point.y < r.bottom
}

const NIN_POPUPOPEN: u32 = WM_USER + 6;
const NIN_POPUPCLOSE: u32 = WM_USER + 7;

/// Version 4 packs screen coordinates in wParam and the icon id in lParam; older icons use uid/event.
unsafe fn tray_event(t: TrayTarget, event: u32, point: POINT) {
    let (hwnd, uid, cb, ver) = t;
    if cb == 0 || IsWindow(hwnd) == 0 { return; }
    let (wp, lp) = if ver >= 4 {
        (((point.x as u32 & 0xffff) | (point.y as u32) << 16) as usize, (event | (uid & 0xffff) << 16) as isize)
    } else { (uid as usize, event as isize) };
    PostMessageW(hwnd, cb, wp, lp);
}

/// Forward native tray hover notifications. QQ and other IM clients own and render their unread-message popups.
/// Keep the identity, rather than its changing slot index: flashing/reordered/deleted icons must not notify another app.
pub(crate) unsafe fn tray_hover(host: HWND, target: Option<TrayTarget>, bounds: RECT) {
    let Some(target) = target.filter(|t| t.2 != 0 && IsWindow(t.0) != 0) else { tray_leave(host); return };
    let previous = HOVERED_ICON.get();
    let same = previous.is_some_and(|h| h.host == host && h.target == target);
    if !same {
        if let Some(old) = previous { finish_tray_leave(old.host); }
        watch_tray_popup(host, target);
    } else {
        POPUP_WATCH.with_borrow_mut(|watch| { if let Some(watch) = watch { watch.left = None; } });
    }
    let mut point: POINT = zeroed();
    GetCursorPos(&mut point);
    ICON_HOSTS.with_borrow_mut(|hosts| { hosts.insert((target.0 as usize, target.1), host); });
    HOVERED_ICON.set(Some(TrayHover { host, target, bounds, point, opened: same && previous.is_some_and(|h| h.opened) }));
    tray_event(target, WM_MOUSEMOVE, point);
    if !same {
        let bar = BAR.load(Relaxed) as HWND;
        if !bar.is_null() { SetTimer(bar, TRAY_HOVER_TIMER, 400, None); }
    }
}

/// Route a drawn client rectangle and current icon index to the shared hover state.
pub(crate) unsafe fn tray_hover_slot(host: HWND, index: Option<usize>, mut bounds: RECT) {
    let target = index.and_then(|i| TAPPS.with_borrow(|t| t.get(i).map(|t| (t.hwnd, t.uid, t.cb, t.ver))));
    MapWindowPoints(host, null_mut(), &mut bounds as *mut RECT as *mut POINT, 2);
    tray_hover(host, target, bounds);
}

pub(crate) unsafe fn tray_hover_open() {
    KillTimer(BAR.load(Relaxed) as HWND, TRAY_HOVER_TIMER);
    let Some(mut hover) = HOVERED_ICON.get().filter(|h| !h.opened) else { return };
    if IsWindowVisible(hover.host) == 0 || IsWindow(hover.target.0) == 0 {
        tray_leave(hover.host);
        return;
    }
    let mut point: POINT = zeroed();
    GetCursorPos(&mut point);
    let r = hover.bounds;
    if point.x < r.left || point.x >= r.right || point.y < r.top || point.y >= r.bottom {
        tray_leave(hover.host);
        return;
    }
    hover.point = point;
    hover.opened = true;
    HOVERED_ICON.set(Some(hover));
    tray_event(hover.target, WM_MOUSEHOVER, point);
    let anchor = TAPPS.with_borrow(|t| t.iter().position(|t| (t.hwnd, t.uid, t.cb, t.ver) == hover.target))
        .and_then(|i| drawn_icon_rect(hover.host, i))
        .map_or(point, |r| POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 });
    if hover.target.3 >= 4 { tray_event(hover.target, NIN_POPUPOPEN, anchor); }
}

pub(crate) unsafe fn tray_leave(host: HWND) {
    // Let the pointer cross the small gap from the QQ icon into its own hover panel.
    // Closing NIN_POPUPCLOSE immediately made a correctly moved panel flash and vanish.
    let delayed = POPUP_WATCH.with_borrow_mut(|watch| {
        if let Some(watch) = watch.as_mut().filter(|watch| watch.host == host && !watch.popup.is_null()
            && IsWindowVisible(watch.popup) != 0 && IsWindowVisible(host) != 0) {
            watch.left.get_or_insert_with(std::time::Instant::now);
            true
        } else { false }
    });
    if !delayed { finish_tray_leave(host); }
}

unsafe fn finish_tray_leave(host: HWND) {
    let Some(old) = HOVERED_ICON.get().filter(|h| h.host == host) else { return };
    HOVERED_ICON.set(None);
    popup_gate_stop();
    POPUP_WATCH.set(None);
    KillTimer(BAR.load(Relaxed) as HWND, TRAY_POPUP_TIMER);
    KillTimer(BAR.load(Relaxed) as HWND, TRAY_HOVER_TIMER);
    tray_event(old.target, WM_MOUSELEAVE, old.point);
    if old.opened && old.target.3 >= 4 { tray_event(old.target, NIN_POPUPCLOSE, old.point); }
}

pub(crate) unsafe fn tray_shutdown() {
    if let Some(hover) = HOVERED_ICON.get() { finish_tray_leave(hover.host); }
}

pub(crate) fn tray_popup_open(host: HWND) -> bool {
    HOVERED_ICON.get().is_some_and(|h| h.host == host && h.opened && (h.target.3 >= 4 || TAPPS.with_borrow(|t|
        t.iter().any(|t| (t.hwnd, t.uid, t.cb, t.ver) == h.target && matches!(t.key.as_str(), "qq.exe" | "qqnt.exe" | "tim.exe")))))
}

/// Posts the same messages explorer would for a click on the icon; the app shows its own window or menu.
pub(crate) unsafe fn tray_click(t: (HWND, u32, u32, u32), left: bool) {
    let (hwnd, uid, _, ver) = t;
    if t.2 == 0 {
        return;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    AllowSetForegroundWindow(pid); // so the app can bring its popup menu to the front
    let mut pt: POINT = zeroed();
    GetCursorPos(&mut pt);
    let post = |ev: u32| tray_event(t, ev, pt);
    // what Explorer sends: the raw button messages always, plus NIN_SELECT / WM_CONTEXTMENU for version 4. Many apps open
    // only on the button-up or the double click (Steam), so NIN_SELECT alone left them dead (#115).
    let now = windows_sys::Win32::System::SystemInformation::GetTickCount();
    let prev = if left { LAST_CLICK.replace((hwnd as usize, uid, now)) } else { (0, 0, 0) };
    let double = left && (prev.0, prev.1) == (hwnd as usize, uid) && now.wrapping_sub(prev.2) <= GetDoubleClickTime();
    if double {
        LAST_CLICK.set((0, 0, 0)); // a third click starts a new pair
    }
    match (left, ver >= 4) {
        (true, v4) => {
            [WM_LBUTTONDOWN, WM_LBUTTONUP].into_iter().for_each(post);
            if v4 { post(0x400); } // NIN_SELECT
            if double { post(WM_LBUTTONDBLCLK); }
        }
        (false, v4) => {
            [WM_RBUTTONDOWN, WM_RBUTTONUP].into_iter().for_each(post);
            if v4 { post(WM_CONTEXTMENU); }
        }
    }
}

/// Indices into TAPPS of the icons kept on the bar; the rest live in the chevron flyout.
pub(crate) fn bar_idx() -> Vec<usize> {
    let shown = SHOWN.with_borrow(|s| s.clone());
    TAPPS.with_borrow(|t| t.iter().enumerate().filter(|(_, x)| !x.hidden && shown.as_ref().is_some_and(|s| s.contains(&x.key))).map(|(i, _)| i).collect())
}
/// Bar slots of the tray: the chevron plus the icons kept on the bar.
pub(crate) fn tray_count() -> usize {
    bar_idx().len() + 1
}

/// Indices into TAPPS of the icons only the flyout shows (everything not kept on the bar).
pub(crate) fn over_idx() -> Vec<usize> {
    let bar = bar_idx();
    TAPPS.with_borrow(|t| (0..t.len()).filter(|i| !t[*i].hidden && !bar.contains(i)).collect())
}

pub(crate) fn toggle_shown(key: &str) {
    let mut cur = SHOWN.with_borrow(|s| s.clone()).unwrap_or_else(|| TAPPS.with_borrow(|t| bar_idx().into_iter().map(|i| t[i].key.clone()).collect()));
    match cur.iter().position(|k| k == key) {
        Some(p) => drop(cur.remove(p)),
        None => cur.push(key.to_string()),
    }
    let _ = std::fs::write(appdata_file("topbar-tray.txt"), cur.join("\n"));
    SHOWN.set(Some(cur));
}

// ---------- tray overflow flyout (the chevron): every icon, click / right click work as in the real tray ----------
