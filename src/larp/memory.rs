use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};

const COMMIT: u32 = 0x3000;
const READ_WRITE: u32 = 0x04;
const EXECUTE_READ_WRITE: u32 = 0x40;
const JUMP_TO_ITSELF: u16 = 0xFEEB;
const NOP: u8 = 0x90;
const TRAMPOLINE: usize = 64;

static BASE: AtomicU64 = AtomicU64::new(0);

pub fn set_base(base: u64) {
    BASE.store(base, Ordering::SeqCst);
}

pub fn image(offset: u64) -> u64 {
    BASE.load(Ordering::Relaxed) + offset
}

pub fn game<F: Copy>(offset: u64) -> F {
    function(image(offset))
}

pub fn function<F: Copy>(address: u64) -> F {
    const { assert!(size_of::<F>() == size_of::<u64>()) };
    unsafe { std::mem::transmute_copy(&address) }
}

pub fn read<T: Copy + Default>(at: u64) -> Option<T> {
    let mut value = [T::default()];
    read_into(at, &mut value).then_some(value[0])
}

pub fn peek<T: Copy>(at: u64) -> T {
    unsafe { (at as *const T).read_unaligned() }
}

pub fn read_all<T: Copy + Default>(at: u64, count: usize) -> Option<Vec<T>> {
    let mut values = vec![T::default(); count];
    read_into(at, &mut values).then_some(values)
}

pub fn write<T: Copy>(at: u64, value: T) -> bool {
    write_all(at, &[value])
}

pub fn write_all<T: Copy>(at: u64, values: &[T]) -> bool {
    let size = size_of_val(values);
    let mut done = 0usize;
    unsafe { WriteProcessMemory(GetCurrentProcess(), at as *mut c_void, values.as_ptr().cast(), size, &mut done) != 0 && done == size }
}

pub fn matches(at: u64, code: &[u8]) -> bool {
    read_all::<u8>(at, code.len()).is_some_and(|found| found == code)
}

pub fn allocate(size: usize) -> Option<u64> {
    reserve(size, READ_WRITE)
}

pub fn allocate_code(size: usize) -> Option<u64> {
    reserve(size, EXECUTE_READ_WRITE)
}

pub fn hook(at: u64, prologue: &[u8], detour: u64, trampoline: &AtomicU64) -> bool {
    if !matches(at, prologue) {
        return false;
    }
    let Some(original) = allocate_code(TRAMPOLINE) else {
        return false;
    };
    if !write_all(original, prologue) || !write(original + prologue.len() as u64, jump(at + prologue.len() as u64)) {
        return false;
    }
    let mut patch = jump(detour).to_vec();
    patch.resize(prologue.len(), NOP);
    trampoline.store(original, Ordering::SeqCst);
    if !patch_code(at, &patch) {
        trampoline.store(0, Ordering::SeqCst);
        return false;
    }
    true
}

pub fn patch_code(at: u64, code: &[u8]) -> bool {
    let mut old = 0u32;
    unsafe {
        if VirtualProtect(at as *mut c_void, code.len(), EXECUTE_READ_WRITE, &mut old) == 0 {
            return false;
        }
        (at as *mut u16).write_volatile(JUMP_TO_ITSELF);
        std::ptr::copy_nonoverlapping(code[2..].as_ptr(), (at + 2) as *mut u8, code.len() - 2);
        (at as *mut u16).write_volatile(u16::from_le_bytes([code[0], code[1]]));
        VirtualProtect(at as *mut c_void, code.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const c_void, code.len());
    }
    true
}

fn read_into<T: Copy>(at: u64, out: &mut [T]) -> bool {
    let size = size_of_val(out);
    let mut done = 0usize;
    unsafe { ReadProcessMemory(GetCurrentProcess(), at as *const c_void, out.as_mut_ptr().cast(), size, &mut done) != 0 && done == size }
}

fn reserve(size: usize, protect: u32) -> Option<u64> {
    let memory = unsafe { VirtualAlloc(std::ptr::null_mut(), size, COMMIT, protect) } as u64;
    (memory != 0).then_some(memory)
}

fn jump(to: u64) -> [u8; 14] {
    let mut code = [0xFF, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    code[6..].copy_from_slice(&to.to_le_bytes());
    code
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualProtect(at: *mut c_void, size: usize, protect: u32, old: *mut u32) -> i32;
    fn VirtualAlloc(at: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
    fn ReadProcessMemory(process: *mut c_void, at: *const c_void, out: *mut c_void, size: usize, done: *mut usize) -> i32;
    fn WriteProcessMemory(process: *mut c_void, at: *mut c_void, data: *const c_void, size: usize, done: *mut usize) -> i32;
    fn GetCurrentProcess() -> *mut c_void;
    fn FlushInstructionCache(process: *mut c_void, at: *const c_void, size: usize) -> i32;
}
