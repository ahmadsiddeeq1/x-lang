//! The desktop target on Windows: a window with the web view Windows already has (WebView2, the engine
//! of Edge) showing the app's web screens, which the app serves itself on 127.0.0.1.
//!
//! There is no SDK and no crate here. The runtime's folder is read from the registry, its
//! EmbeddedBrowserWebView.dll is loaded, and the web view is driven through COM. The method slots
//! below are numbered as in WebView2.h: IUnknown takes 0 to 2, and each interface's own methods
//! follow in the order the header declares them.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::OnceLock;

type Hresult = i32;
type Handle = *mut c_void;
type Hwnd = *mut c_void;
type Bool = i32;

#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
struct Guid(u32, u16, u16, [u8; 8]);

const IID_UNKNOWN: Guid = Guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
// ICoreWebView2CreateCoreWebView2EnvironmentCompletedHandler
const IID_ENVIRONMENT_DONE: Guid = Guid(0x4E8A_3389, 0xC9D8, 0x4BD2, [0xB6, 0xB5, 0x12, 0x4F, 0xEE, 0x6C, 0xC1, 0x4D]);
// ICoreWebView2CreateCoreWebView2ControllerCompletedHandler
const IID_CONTROLLER_DONE: Guid = Guid(0x6C48_19F3, 0xC9B7, 0x4260, [0x81, 0x27, 0xC9, 0xF5, 0xBD, 0xE7, 0xF6, 0x8C]);
// ICoreWebView2NavigationStartingEventHandler
const IID_NAVIGATION_STARTING: Guid = Guid(0x9ADB_E429, 0xF36D, 0x432B, [0x9D, 0xDC, 0xF8, 0x88, 0x1F, 0xBD, 0x76, 0xE3]);
// ICoreWebView2NewWindowRequestedEventHandler
const IID_NEW_WINDOW: Guid = Guid(0xD4C1_85FE, 0xC81C, 0x4989, [0x97, 0xAF, 0x2D, 0x3F, 0xA7, 0xAB, 0x56, 0x51]);

const S_OK: Hresult = 0;
const E_NOINTERFACE: Hresult = 0x8000_4002u32 as i32;
const E_POINTER: Hresult = 0x8000_4003u32 as i32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct WndClassExW {
    size: u32,
    style: u32,
    wnd_proc: unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize,
    cls_extra: i32,
    wnd_extra: i32,
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu_name: *const u16,
    class_name: *const u16,
    icon_small: Handle,
}

#[repr(C)]
struct Msg {
    hwnd: Hwnd,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    pt: [i32; 2],
    private: u32,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(c: *const WndClassExW) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Hwnd, menu: Handle, inst: Handle, param: *mut c_void) -> Hwnd;
    fn DefWindowProcW(h: Hwnd, m: u32, w: usize, l: isize) -> isize;
    fn DestroyWindow(h: Hwnd) -> Bool;
    fn ShowWindow(h: Hwnd, cmd: i32) -> Bool;
    fn UpdateWindow(h: Hwnd) -> Bool;
    fn IsWindow(h: Hwnd) -> Bool;
    fn IsIconic(h: Hwnd) -> Bool;
    fn SetForegroundWindow(h: Hwnd) -> Bool;
    fn FindWindowW(class: *const u16, title: *const u16) -> Hwnd;
    fn GetMessageW(m: *mut Msg, h: Hwnd, min: u32, max: u32) -> Bool;
    fn TranslateMessage(m: *const Msg) -> Bool;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn PostQuitMessage(code: i32);
    fn GetClientRect(h: Hwnd, r: *mut Rect) -> Bool;
    fn SetWindowPos(h: Hwnd, after: Hwnd, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> Bool;
    fn LoadCursorW(inst: Handle, name: *const u16) -> Handle;
    fn LoadIconW(inst: Handle, name: *const u16) -> Handle;
    fn CreateIconFromResourceEx(bits: *const u8, size: u32, icon: Bool, version: u32, cx: i32, cy: i32, flags: u32) -> Handle;
    fn GetSystemMetrics(index: i32) -> i32;
    fn SystemParametersInfoW(action: u32, param: u32, out: *mut c_void, ini: u32) -> Bool;
    fn MessageBoxW(h: Hwnd, text: *const u16, caption: *const u16, kind: u32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> Handle;
    fn LoadLibraryW(name: *const u16) -> Handle;
    fn GetProcAddress(module: Handle, name: *const u8) -> *mut c_void;
    fn AttachConsole(pid: u32) -> Bool;
    fn BeginUpdateResourceW(file: *const u16, delete_existing: Bool) -> Handle;
    fn UpdateResourceW(update: Handle, kind: *const u16, name: *const u16, lang: u16, data: *const c_void, size: u32) -> Bool;
    fn EndUpdateResourceW(update: Handle, discard: Bool) -> Bool;
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> Hresult;
    fn CoTaskMemFree(p: *mut c_void);
}

#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(key: Handle, sub: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut c_void, size: *mut u32) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(h: Hwnd, op: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> Handle;
}

const WS_OVERLAPPEDWINDOW: u32 = 0x00CF_0000;
const CW_USEDEFAULT: i32 = i32::MIN;
const SW_SHOWNORMAL: i32 = 1;
const SW_RESTORE: i32 = 9;
const CS_VREDRAW: u32 = 1;
const CS_HREDRAW: u32 = 2;
const COLOR_WINDOW: usize = 5;
const IDC_ARROW: usize = 32512;
const IDI_APPLICATION: usize = 32512;
const WM_DESTROY: u32 = 0x0002;
const WM_SIZE: u32 = 0x0005;
const WM_SETFOCUS: u32 = 0x0007;
const WM_GETMINMAXINFO: u32 = 0x0024;
const WM_DPICHANGED: u32 = 0x02E0;
const SIZE_MINIMIZED: usize = 1;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOACTIVATE: u32 = 0x0010;
const SM_CXICON: i32 = 11;
const SM_CYICON: i32 = 12;
const SM_CXSMICON: i32 = 49;
const SM_CYSMICON: i32 = 50;
const SPI_GETWORKAREA: u32 = 0x0030;
const MB_ICONERROR: u32 = 0x10;
const COINIT_APARTMENTTHREADED: u32 = 0x2;
const RRF_RT_REG_SZ: u32 = 0x2;
const HKEY_CURRENT_USER: usize = 0xFFFF_FFFF_8000_0001;
const HKEY_LOCAL_MACHINE: usize = 0xFFFF_FFFF_8000_0002;
const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;

const NO_RUNTIME: &str = "This app needs the Microsoft Edge WebView2 Runtime, which Windows 11 and up-to-date Windows 10 already have. \
It can be installed from https://developer.microsoft.com/microsoft-edge/webview2/";

// ---------------------------------------------------------------- COM objects of ours

/// A handler WebView2 calls back: a completed handler's Invoke(HRESULT, result) or an event handler's
/// Invoke(sender, args). Both take two register-sized arguments, so one table serves for all.
#[repr(C)]
struct Handler {
    table: *const HandlerTable,
    refs: AtomicU32,
    iid: Guid,
    call: Box<dyn FnMut(usize, *mut c_void) -> Hresult>,
}

#[repr(C)]
struct HandlerTable {
    query_interface: unsafe extern "system" fn(*mut Handler, *const Guid, *mut *mut c_void) -> Hresult,
    add_ref: unsafe extern "system" fn(*mut Handler) -> u32,
    release: unsafe extern "system" fn(*mut Handler) -> u32,
    invoke: unsafe extern "system" fn(*mut Handler, usize, *mut c_void) -> Hresult,
}

static HANDLER_TABLE: HandlerTable = HandlerTable { query_interface: h_query, add_ref: h_add_ref, release: h_release, invoke: h_invoke };

/// A new handler. Its first reference is never released: WebView2 keeps its own while it needs one.
fn handler(iid: Guid, call: impl FnMut(usize, *mut c_void) -> Hresult + 'static) -> *mut Handler {
    Box::into_raw(Box::new(Handler { table: &HANDLER_TABLE, refs: AtomicU32::new(1), iid, call: Box::new(call) }))
}

unsafe extern "system" fn h_query(this: *mut Handler, iid: *const Guid, out: *mut *mut c_void) -> Hresult {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    if *iid == IID_UNKNOWN || *iid == (*this).iid {
        h_add_ref(this);
        *out = this as *mut c_void;
        S_OK
    } else {
        *out = null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn h_add_ref(this: *mut Handler) -> u32 {
    (*this).refs.fetch_add(1, Ordering::SeqCst) + 1
}

unsafe extern "system" fn h_release(this: *mut Handler) -> u32 {
    let n = (*this).refs.fetch_sub(1, Ordering::SeqCst) - 1;
    if n == 0 {
        drop(Box::from_raw(this));
    }
    n
}

unsafe extern "system" fn h_invoke(this: *mut Handler, a: usize, b: *mut c_void) -> Hresult {
    ((*this).call)(a, b)
}

// ---------------------------------------------------------------- calling WebView2's objects

/// The method in slot `i` of a COM object's table.
unsafe fn method<F: Copy>(obj: *mut c_void, i: usize) -> F {
    let table = *(obj as *const *const *const c_void);
    std::mem::transmute_copy(&*table.add(i))
}

type Get = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> Hresult;
type GetText = unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> Hresult;
type PutBool = unsafe extern "system" fn(*mut c_void, Bool) -> Hresult;
type PutBounds = unsafe extern "system" fn(*mut c_void, Rect) -> Hresult;
type Call = unsafe extern "system" fn(*mut c_void) -> Hresult;
type Count = unsafe extern "system" fn(*mut c_void) -> u32;
type AddHandler = unsafe extern "system" fn(*mut c_void, *mut Handler, *mut i64) -> Hresult;
type Navigate = unsafe extern "system" fn(*mut c_void, *const u16) -> Hresult;
type MoveFocus = unsafe extern "system" fn(*mut c_void, i32) -> Hresult;
type CreateController = unsafe extern "system" fn(*mut c_void, Hwnd, *mut Handler) -> Hresult;
// EmbeddedBrowserWebView.dll's entry: (check for a running instance, runtime kind: 0 installed,
// user data folder, environment options, completed handler); the WebView2 loader calls it the same way
type CreateEnvironment = unsafe extern "system" fn(Bool, i32, *const u16, *mut c_void, *mut Handler) -> Hresult;

unsafe fn add_ref(obj: *mut c_void) {
    let f: Count = method(obj, 1);
    f(obj);
}

unsafe fn release(obj: *mut c_void) {
    let f: Count = method(obj, 2);
    f(obj);
}

/// A text getter's value (the text is the caller's to free).
unsafe fn get_text(obj: *mut c_void, slot: usize) -> String {
    let f: GetText = method(obj, slot);
    let mut p: *mut u16 = null_mut();
    if f(obj, &mut p) < 0 || p.is_null() {
        return String::new();
    }
    let mut n = 0;
    while *p.add(n) != 0 {
        n += 1;
    }
    let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
    CoTaskMemFree(p as *mut c_void);
    s
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

// ---------------------------------------------------------------- the window

pub struct Window {
    /// The page the window opens: the app's own server.
    pub url: String,
    pub title: String,
    /// The window's class: one per app, so a second start finds the first window.
    pub class: String,
    /// The web view's own data (storage, cache), apart from the app's.
    pub data: PathBuf,
    pub icon: Option<Vec<u8>>,
    /// `x run windows`: the developer tools open with F12.
    pub dev: bool,
}

thread_local! {
    static CONTROLLER: Cell<*mut c_void> = const { Cell::new(null_mut()) };
    static FAILED: RefCell<Option<String>> = const { RefCell::new(None) };
}

static TITLE: OnceLock<String> = OnceLock::new();

/// Opens the app's window and returns when it is closed.
pub fn open(w: &Window) -> Result<(), String> {
    let dll = runtime_dll().ok_or_else(|| NO_RUNTIME.to_string())?;
    std::fs::create_dir_all(&w.data).map_err(|e| format!("can't create {}: {}", w.data.display(), e))?;
    let _ = TITLE.set(w.title.clone());
    unsafe {
        dpi_aware();
        CoInitializeEx(null_mut(), COINIT_APARTMENTTHREADED);
        let hwnd = make_window(w)?;
        let lib = LoadLibraryW(wide(&dll.to_string_lossy()).as_ptr());
        let entry = if lib.is_null() { null_mut() } else { GetProcAddress(lib, b"CreateWebViewEnvironmentWithOptionsInternal\0".as_ptr()) };
        if entry.is_null() {
            DestroyWindow(hwnd);
            return Err(format!("{} (the runtime in {} can't be used)", NO_RUNTIME, dll.display()));
        }
        let create: CreateEnvironment = std::mem::transmute(entry);
        let (url, dev) = (w.url.clone(), w.dev);
        let done = handler(IID_ENVIRONMENT_DONE, move |hr, env| {
            on_environment(hwnd, hr as Hresult, env, &url, dev);
            S_OK
        });
        let data = wide(&w.data.to_string_lossy());
        let hr = create(1, 0, data.as_ptr(), null_mut(), done);
        if hr < 0 {
            DestroyWindow(hwnd);
            return Err(format!("the web view didn't start (error {:#010x})", hr));
        }
        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    match FAILED.with(|f| f.borrow_mut().take()) {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

unsafe fn fail(hwnd: Hwnd, msg: String) {
    FAILED.with(|f| *f.borrow_mut() = Some(msg));
    DestroyWindow(hwnd);
}

unsafe fn on_environment(hwnd: Hwnd, hr: Hresult, env: *mut c_void, url: &str, dev: bool) {
    if IsWindow(hwnd) == 0 {
        return;
    }
    if hr < 0 || env.is_null() {
        return fail(hwnd, format!("the web view didn't start (error {:#010x})", hr));
    }
    let url = url.to_string();
    let done = handler(IID_CONTROLLER_DONE, move |hr, controller| {
        on_controller(hwnd, hr as Hresult, controller, &url, dev);
        S_OK
    });
    // ICoreWebView2Environment::CreateCoreWebView2Controller
    let create: CreateController = method(env, 3);
    let hr = create(env, hwnd, done);
    if hr < 0 {
        fail(hwnd, format!("the web view didn't open (error {:#010x})", hr));
    }
}

unsafe fn on_controller(hwnd: Hwnd, hr: Hresult, controller: *mut c_void, url: &str, dev: bool) {
    if IsWindow(hwnd) == 0 {
        return;
    }
    if hr < 0 || controller.is_null() {
        return fail(hwnd, format!("the web view didn't open (error {:#010x})", hr));
    }
    add_ref(controller);
    CONTROLLER.with(|c| c.set(controller));
    fit(hwnd);
    // ICoreWebView2Controller::get_CoreWebView2
    let get: Get = method(controller, 25);
    let mut view = null_mut();
    if get(controller, &mut view) < 0 || view.is_null() {
        return fail(hwnd, "the web view didn't open".into());
    }
    // ICoreWebView2::get_Settings, then ICoreWebView2Settings::put_IsStatusBarEnabled (10) and
    // put_AreDevToolsEnabled (12): no link preview in the corner; developer tools in x run only
    let get: Get = method(view, 3);
    let mut settings = null_mut();
    if get(view, &mut settings) >= 0 && !settings.is_null() {
        let put: PutBool = method(settings, 10);
        put(settings, 0);
        let put: PutBool = method(settings, 12);
        put(settings, dev as Bool);
        release(settings);
    }
    let origin = origin_of(url);
    let mut token = 0i64;
    // pages of other sites open in the browser, not in the app's window
    let own = origin.clone();
    let starting = handler(IID_NAVIGATION_STARTING, move |_, args| {
        // ICoreWebView2NavigationStartingEventArgs: get_Uri (3), put_Cancel (8)
        let uri = get_text(args, 3);
        if !inside(&uri, &own) {
            let cancel: PutBool = method(args, 8);
            cancel(args, 1);
            open_outside(&uri);
        }
        S_OK
    });
    // ICoreWebView2::add_NavigationStarting
    let add: AddHandler = method(view, 7);
    add(view, starting, &mut token);
    let own = origin;
    let new_window = handler(IID_NEW_WINDOW, move |_, args| {
        // ICoreWebView2NewWindowRequestedEventArgs: get_Uri (3), put_Handled (6). No second window:
        // the app's own pages open in this one, others in the browser
        let uri = get_text(args, 3);
        let handled: PutBool = method(args, 6);
        handled(args, 1);
        if inside(&uri, &own) {
            let go: Navigate = method(view, 5);
            let u = wide(&uri);
            go(view, u.as_ptr());
        } else {
            open_outside(&uri);
        }
        S_OK
    });
    // ICoreWebView2::add_NewWindowRequested
    let add: AddHandler = method(view, 44);
    add(view, new_window, &mut token);
    // ICoreWebView2::Navigate
    let go: Navigate = method(view, 5);
    let u = wide(url);
    let hr = go(view, u.as_ptr());
    if hr < 0 {
        fail(hwnd, format!("the web view can't open {} (error {:#010x})", url, hr));
    }
}

/// `http://127.0.0.1:1234` from a page's address.
fn origin_of(url: &str) -> String {
    match url.find("://") {
        Some(i) => match url[i + 3..].find('/') {
            Some(j) => url[..i + 3 + j].to_string(),
            None => url.to_string(),
        },
        None => url.to_string(),
    }
}

/// The app's own pages, and the page-made kinds a web view opens itself.
fn inside(uri: &str, origin: &str) -> bool {
    uri == origin
        || uri.strip_prefix(origin).map_or(false, |r| r.starts_with('/') || r.starts_with('?') || r.starts_with('#'))
        || ["about:", "data:", "blob:", "javascript:"].iter().any(|p| uri.starts_with(p))
}

/// Web and mail links go to the person's browser or mail app; other kinds are dropped.
fn open_outside(uri: &str) {
    let lower = uri.to_ascii_lowercase();
    if !["http://", "https://", "mailto:", "tel:"].iter().any(|p| lower.starts_with(p)) {
        return;
    }
    let (op, u) = (wide("open"), wide(uri));
    unsafe {
        ShellExecuteW(null_mut(), op.as_ptr(), u.as_ptr(), null(), null(), SW_SHOWNORMAL);
    }
}

/// The web view fills the window.
unsafe fn fit(hwnd: Hwnd) {
    let c = CONTROLLER.with(|c| c.get());
    if c.is_null() {
        return;
    }
    let mut r = Rect::default();
    GetClientRect(hwnd, &mut r);
    // ICoreWebView2Controller::put_Bounds
    let put: PutBounds = method(c, 6);
    put(c, r);
}

unsafe extern "system" fn wndproc(h: Hwnd, m: u32, w: usize, l: isize) -> isize {
    match m {
        WM_SIZE => {
            let c = CONTROLLER.with(|c| c.get());
            if !c.is_null() {
                // ICoreWebView2Controller::put_IsVisible: a minimized window's page rests
                let put: PutBool = method(c, 4);
                put(c, (w != SIZE_MINIMIZED) as Bool);
                fit(h);
            }
            0
        }
        WM_SETFOCUS => {
            // the page takes the keys when the window comes to the front
            let c = CONTROLLER.with(|c| c.get());
            if !c.is_null() {
                // ICoreWebView2Controller::MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
                let f: MoveFocus = method(c, 12);
                f(c, 0);
            }
            0
        }
        WM_GETMINMAXINFO => {
            // MINMAXINFO is five points; the fourth is the smallest size the window can be dragged to
            let dpi = window_dpi(h);
            let info = l as *mut i32;
            *info.add(6) = 360 * dpi / 96;
            *info.add(7) = 480 * dpi / 96;
            0
        }
        WM_DPICHANGED => {
            // moved to a screen of another scale: take the size Windows suggests
            let r = &*(l as *const Rect);
            SetWindowPos(h, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            0
        }
        WM_DESTROY => {
            let c = CONTROLLER.with(|c| c.replace(null_mut()));
            if !c.is_null() {
                // ICoreWebView2Controller::Close
                let close: Call = method(c, 24);
                close(c);
                release(c);
            }
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

unsafe fn make_window(w: &Window) -> Result<Hwnd, String> {
    let inst = GetModuleHandleW(null());
    let class = wide(&w.class);
    let (big, small) = icons(w.icon.as_deref());
    let wc = WndClassExW {
        size: std::mem::size_of::<WndClassExW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        wnd_proc: wndproc,
        cls_extra: 0,
        wnd_extra: 0,
        instance: inst,
        icon: big,
        cursor: LoadCursorW(null_mut(), IDC_ARROW as *const u16),
        background: (COLOR_WINDOW + 1) as Handle,
        menu_name: null(),
        class_name: class.as_ptr(),
        icon_small: small,
    };
    if RegisterClassExW(&wc) == 0 {
        return Err("can't open a window".into());
    }
    let (x, y, cx, cy) = placement();
    let title = wide(&w.title);
    let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), WS_OVERLAPPEDWINDOW, x, y, cx, cy, null_mut(), null_mut(), inst, null_mut());
    if hwnd.is_null() {
        return Err("can't open a window".into());
    }
    ShowWindow(hwnd, SW_SHOWNORMAL);
    UpdateWindow(hwnd);
    Ok(hwnd)
}

/// The window's icons: icon.png, else the program's own icon, else Windows' plain one.
unsafe fn icons(png: Option<&[u8]>) -> (Handle, Handle) {
    if let Some(p) = png {
        let make = |cx: i32, cy: i32| CreateIconFromResourceEx(p.as_ptr(), p.len() as u32, 1, 0x0003_0000, cx, cy, 0);
        let big = make(GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON));
        let small = make(GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        if !big.is_null() && !small.is_null() {
            return (big, small);
        }
    }
    let own = LoadIconW(GetModuleHandleW(null()), 1 as *const u16);
    if !own.is_null() {
        return (own, own);
    }
    let plain = LoadIconW(null_mut(), IDI_APPLICATION as *const u16);
    (plain, plain)
}

/// A window of 1024 by 760 points, centred in the screen's free area and at most nine tenths of it.
unsafe fn placement() -> (i32, i32, i32, i32) {
    let dpi = system_dpi();
    let (w, h) = (1024 * dpi / 96, 760 * dpi / 96);
    let mut work = Rect::default();
    if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut Rect as *mut c_void, 0) == 0 || work.right <= work.left {
        return (CW_USEDEFAULT, CW_USEDEFAULT, w, h);
    }
    let (ww, wh) = (work.right - work.left, work.bottom - work.top);
    let (w, h) = (w.min(ww * 9 / 10), h.min(wh * 9 / 10));
    (work.left + (ww - w) / 2, work.top + (wh - h) / 2, w, h)
}

unsafe fn user32(name: &[u8]) -> *mut c_void {
    let m = GetModuleHandleW(wide("user32.dll").as_ptr());
    if m.is_null() {
        null_mut()
    } else {
        GetProcAddress(m, name.as_ptr())
    }
}

/// Sharp text on scaled screens (Windows 10 1703 and later; a no-op where a manifest said so already).
unsafe fn dpi_aware() {
    let f = user32(b"SetProcessDpiAwarenessContext\0");
    if !f.is_null() {
        let set: unsafe extern "system" fn(isize) -> Bool = std::mem::transmute(f);
        set(-4); // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
    }
}

unsafe fn system_dpi() -> i32 {
    let f = user32(b"GetDpiForSystem\0");
    if f.is_null() {
        return 96;
    }
    let get: unsafe extern "system" fn() -> u32 = std::mem::transmute(f);
    (get() as i32).max(96)
}

unsafe fn window_dpi(h: Hwnd) -> i32 {
    let f = user32(b"GetDpiForWindow\0");
    if f.is_null() {
        return system_dpi();
    }
    let get: unsafe extern "system" fn(Hwnd) -> u32 = std::mem::transmute(f);
    match get(h) {
        0 => system_dpi(),
        d => d as i32,
    }
}

// ---------------------------------------------------------------- the runtime

unsafe fn reg_text(root: usize, key: &str, value: &str) -> Option<String> {
    let (k, v) = (wide(key), wide(value));
    let mut size: u32 = 0;
    if RegGetValueW(root as Handle, k.as_ptr(), v.as_ptr(), RRF_RT_REG_SZ, null_mut(), null_mut(), &mut size) != 0 || size < 2 {
        return None;
    }
    let mut buf = vec![0u16; size as usize / 2 + 1];
    if RegGetValueW(root as Handle, k.as_ptr(), v.as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr() as *mut c_void, &mut size) != 0 {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]))
}

/// EmbeddedBrowserWebView.dll of the installed WebView2 runtime, where Edge's updater records it:
/// for all users or for this one.
fn runtime_dll() -> Option<PathBuf> {
    const RUNTIME: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else if cfg!(target_arch = "x86") {
        "x86"
    } else {
        "x64"
    };
    let dll = |dir: &Path| dir.join("EBWebView").join(arch).join("EmbeddedBrowserWebView.dll");
    let places = [
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate"),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\Microsoft\\EdgeUpdate"),
        (HKEY_CURRENT_USER, "Software\\Microsoft\\EdgeUpdate"),
    ];
    unsafe {
        for (root, key) in places {
            if let Some(dir) = reg_text(root, &format!("{}\\ClientState\\{}", key, RUNTIME), "EBWebView") {
                let p = dll(Path::new(&dir));
                if p.is_file() {
                    return Some(p);
                }
            }
            let client = format!("{}\\Clients\\{}", key, RUNTIME);
            if let (Some(at), Some(version)) = (reg_text(root, &client, "location"), reg_text(root, &client, "pv")) {
                let p = dll(&Path::new(&at).join(version));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------- for main

/// A built app that is open already: its window comes to the front instead of a second one opening.
pub fn focus_running(class: &str) -> bool {
    let c = wide(class);
    unsafe {
        let h = FindWindowW(c.as_ptr(), null());
        if h.is_null() {
            return false;
        }
        if IsIconic(h) != 0 {
            ShowWindow(h, SW_RESTORE);
        }
        SetForegroundWindow(h);
    }
    true
}

/// A desktop app has no console: its errors show in a message box.
pub fn message(text: &str) {
    let t = wide(TITLE.get().map(|s| s.as_str()).unwrap_or("X"));
    let m = wide(text);
    unsafe {
        MessageBoxW(null_mut(), m.as_ptr(), t.as_ptr(), MB_ICONERROR);
    }
}

pub fn set_title(t: &str) {
    let _ = TITLE.set(t.to_string());
}

/// Started from a terminal (`app admin ...`): print there.
pub fn attach_console() {
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// Where a desktop app keeps its data: %LOCALAPPDATA%\<app id>.
pub fn data_dir(id: &str) -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join(id)
}

/// The port a desktop app asks for first, the same at every start so that its page keeps its origin, and
/// with it the sign-in and the offline copies it stored: 20000 to 39999, below the ports Windows hands out.
pub fn port_for(id: &str) -> u16 {
    let mut h: u32 = 0x811C_9DC5;
    for b in id.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    20000 + (h % 20000) as u16
}

/// icon.png as the program's icon, for Explorer, shortcuts and the taskbar. Windows reads PNG icons;
/// one at 256 by 256 or less is used as it is, a larger one is scaled.
pub fn set_exe_icon(exe: &Path, png: &[u8]) -> Result<(), String> {
    if png.len() < 24 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("icon.png isn't a PNG image".into());
    }
    let side = |at: usize| match u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]) {
        n if n < 256 => n as u8,
        _ => 0, // 0 means 256 or more
    };
    // GRPICONDIR and its one GRPICONDIRENTRY, naming the RT_ICON resource 1
    let mut group: Vec<u8> = Vec::new();
    for v in [0u16, 1, 1] {
        group.extend_from_slice(&v.to_le_bytes());
    }
    group.extend_from_slice(&[side(16), side(20), 0, 0]);
    group.extend_from_slice(&1u16.to_le_bytes());
    group.extend_from_slice(&32u16.to_le_bytes());
    group.extend_from_slice(&(png.len() as u32).to_le_bytes());
    group.extend_from_slice(&1u16.to_le_bytes());
    let path = wide(&exe.to_string_lossy());
    unsafe {
        let h = BeginUpdateResourceW(path.as_ptr(), 0);
        if h.is_null() {
            return Err(format!("can't add the icon to {}", exe.display()));
        }
        // RT_ICON is 3 and RT_GROUP_ICON 14; both named 1, in no particular language
        let ok = UpdateResourceW(h, 3 as *const u16, 1 as *const u16, 0, png.as_ptr() as *const c_void, png.len() as u32) != 0
            && UpdateResourceW(h, 14 as *const u16, 1 as *const u16, 0, group.as_ptr() as *const c_void, group.len() as u32) != 0;
        if EndUpdateResourceW(h, (!ok) as Bool) == 0 || !ok {
            return Err(format!("can't add the icon to {}", exe.display()));
        }
    }
    Ok(())
}
