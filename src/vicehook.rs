use std::ffi::{CString, c_char, c_void};
use std::sync::OnceLock;

struct Api {
    script_register: unsafe extern "C" fn(*mut c_void, extern "C" fn()),
    script_unregister: unsafe extern "C" fn(*mut c_void),
    script_wait: unsafe extern "C" fn(u32),
    native_init: unsafe extern "C" fn(u64),
    native_push64: unsafe extern "C" fn(u64),
    native_call: unsafe extern "C" fn() -> *const u64,
    get_game_base: Option<unsafe extern "C" fn() -> *mut c_void>,
    log_line: unsafe extern "C" fn(*const c_char),
    show_notification: Option<unsafe extern "C" fn(*const c_char)>,
    keyboard_register: Option<unsafe extern "C" fn(KeyHandler)>,
    keyboard_unregister: Option<unsafe extern "C" fn(KeyHandler)>,
}

pub type KeyHandler = extern "C" fn(u32, u16, u8, i32, i32, i32, i32);

static API: OnceLock<Option<Api>> = OnceLock::new();

pub fn register(module: *mut c_void, main: extern "C" fn()) -> bool {
    let Some(api) = api() else {
        return false;
    };
    unsafe { (api.script_register)(module, main) };
    true
}

pub fn unregister(module: *mut c_void) {
    let Some(api) = api() else {
        return;
    };
    unsafe { (api.script_unregister)(module) };
}

pub fn on_keys(handler: KeyHandler) -> bool {
    let Some(register) = api().and_then(|a| a.keyboard_register) else {
        return false;
    };
    unsafe { register(handler) };
    true
}

pub fn off_keys(handler: KeyHandler) {
    if let Some(unregister) = api().and_then(|a| a.keyboard_unregister) {
        unsafe { unregister(handler) };
    }
}

pub fn wait(ms: u32) {
    let Some(api) = api() else {
        return;
    };
    unsafe { (api.script_wait)(ms) };
}

pub fn call(id: u64, args: &[u64]) -> [u64; 2] {
    let Some(api) = api() else {
        return [0; 2];
    };
    unsafe {
        (api.native_init)(id);
        for &cell in args {
            (api.native_push64)(cell);
        }
        let ret = (api.native_call)();
        if ret.is_null() {
            return [0; 2];
        }
        [*ret, *ret.add(1)]
    }
}

pub fn game_base() -> Option<u64> {
    let base = unsafe { api()?.get_game_base?() } as u64;
    (base != 0).then_some(base)
}

pub fn notify(text: &str) {
    let (Some(show), Some(text)) = (api().and_then(|api| api.show_notification), c_text(text)) else {
        return;
    };
    unsafe { show(text.as_ptr()) };
}

pub fn log(text: &str) {
    let (Some(api), Some(text)) = (api(), c_text(&format!("viceradio: {text}"))) else {
        return;
    };
    unsafe { (api.log_line)(text.as_ptr()) };
}

fn api() -> Option<&'static Api> {
    API.get_or_init(resolve).as_ref()
}

fn resolve() -> Option<Api> {
    let name: Vec<u16> = "ViceHook.dll\0".encode_utf16().collect();
    let module = unsafe { GetModuleHandleW(name.as_ptr()) };
    if module.is_null() {
        return None;
    }
    let find = |symbol: &str| -> Option<*mut c_void> {
        let symbol = CString::new(symbol).ok()?;
        let address = unsafe { GetProcAddress(module, symbol.as_ptr()) };
        (!address.is_null()).then_some(address)
    };
    unsafe {
        Some(Api {
            script_register: cast(find("scriptRegister")?),
            script_unregister: cast(find("scriptUnregister")?),
            script_wait: cast(find("scriptWait")?),
            native_init: cast(find("nativeInit")?),
            native_push64: cast(find("nativePush64")?),
            native_call: cast(find("nativeCall")?),
            get_game_base: find("getGameBase").map(|a| cast(a)),
            log_line: cast(find("logLine")?),
            show_notification: find("showNotification").map(|a| cast(a)),
            keyboard_register: find("keyboardHandlerRegister").map(|a| cast(a)),
            keyboard_unregister: find("keyboardHandlerUnregister").map(|a| cast(a)),
        })
    }
}

unsafe fn cast<F: Copy>(address: *mut c_void) -> F {
    unsafe { std::mem::transmute_copy(&address) }
}

fn c_text(text: &str) -> Option<CString> {
    CString::new(text.replace('\0', " ")).ok()
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
}
