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
    if let Some(hover) = HOVERED_ICON.get() {
        let present = TAPPS.with_borrow(|t| t.iter().any(|x| !x.hidden && (x.hwnd, x.uid, x.cb, x.ver) == hover.target));
        if !present { tray_leave(hover.host); }
    }
}

/// WM_COPYDATA (dwData 3) from Shell_NotifyIconGetRect: u32 magic, u32 op, size, pad, hWnd@16 uID@20 guid@24.
/// Op 1 wants the icon's left / top, op 2 its width / height, packed in one LRESULT.
fn icon_query(d: &[u8]) -> Option<(u32, isize, u32, [u8; 16])> {
    let u = |o: usize| u32::from_le_bytes(d[o..o + 4].try_into().unwrap());
    (d.len() >= 40).then(|| (u(4), u(16) as i32 as isize, u(20), d[24..40].try_into().unwrap()))
}

/// Tauri's tray library drops a click when Windows cannot say where the icon is (#316). None = not one of ours.
// Hovered icons report their drawn slot (including secondary monitors); other queries fall back to the pointer.
unsafe fn icon_rect(d: &[u8]) -> Option<LRESULT> {
    let (op, h, uid, guid) = icon_query(d)?;
    let ours = TAPPS.with_borrow(|t| t.iter().any(|x| if guid != [0; 16] { x.guid == guid } else { x.hwnd as isize == h && x.uid == uid }));
    if !ours {
        return None;
    }
    let hovered = HOVERED_ICON.get().filter(|x| if guid != [0; 16] {
        TAPPS.with_borrow(|t| t.iter().any(|t| t.guid == guid && (t.hwnd, t.uid, t.cb, t.ver) == x.target))
    } else { x.target.0 as isize == h && x.target.1 == uid });
    if let Some(x) = hovered {
        let r = x.bounds;
        let (a, b) = if op == 1 { (r.left, r.top) } else { (r.right - r.left, r.bottom - r.top) };
        return Some(((a as u32 & 0xffff) | (b as u32) << 16) as i32 as LRESULT);
    }
    let mut p: POINT = zeroed();
    GetCursorPos(&mut p);
    let s = sc(24);
    let (a, b) = if op == 1 { (p.x - s / 2, p.y - s / 2) } else { (s, s) };
    Some(((a as u32 & 0xffff) | (b as u32) << 16) as i32 as LRESULT)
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
        if let Some(old) = previous { tray_leave(old.host); }
    }
    let mut point: POINT = zeroed();
    GetCursorPos(&mut point);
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
    if hover.target.3 >= 4 { tray_event(hover.target, NIN_POPUPOPEN, point); }
}

pub(crate) unsafe fn tray_leave(host: HWND) {
    let Some(old) = HOVERED_ICON.get().filter(|h| h.host == host) else { return };
    HOVERED_ICON.set(None);
    KillTimer(BAR.load(Relaxed) as HWND, TRAY_HOVER_TIMER);
    tray_event(old.target, WM_MOUSELEAVE, old.point);
    if old.opened && old.target.3 >= 4 { tray_event(old.target, NIN_POPUPCLOSE, old.point); }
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
