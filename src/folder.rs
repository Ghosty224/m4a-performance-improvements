use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicPtr, Ordering};

const PATH_MAX: usize = 1024;
const DATA: &str = "viceradio";
const LOGOS: &str = "logos";

static MODULE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

pub fn set_module(module: *mut c_void) {
    MODULE.store(module, Ordering::SeqCst);
}

pub fn plugin() -> PathBuf {
    let mut path = [0u16; PATH_MAX];
    let length = unsafe { GetModuleFileNameW(MODULE.load(Ordering::SeqCst), path.as_mut_ptr(), PATH_MAX as u32) } as usize;
    let file = PathBuf::from(String::from_utf16_lossy(&path[..length.min(PATH_MAX - 1)]));
    file.parent().map(PathBuf::from).unwrap_or_default()
}

pub fn data() -> PathBuf {
    plugin().join(DATA)
}

pub fn logos() -> PathBuf {
    data().join(LOGOS)
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleFileNameW(module: *mut c_void, name: *mut u16, size: u32) -> u32;
}
