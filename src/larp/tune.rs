use super::Signature;
use super::memory::game;
use super::radio::station_of;
use crate::vicehook;

type Body = extern "system" fn(*const [u64; 2]) -> u64;
type Emitter = extern "system" fn(u64, *mut [u64; 2]) -> u8;
type Priority = extern "system" fn(*mut u32, u32, u8) -> *mut u32;
type Request = extern "system" fn(*mut [u64; 8], u64, u32, u32) -> *mut [u64; 8];
type Change = extern "system" fn(*const [u64; 2], *const [u64; 8]);

#[repr(C, align(16))]
struct Aligned<T>(T);

const PLAYER: u64 = 0x6471_F11F_F69D_8A77;
const VEHICLE_OF: u64 = 0xE5D1_5782_9F6B_52FE;
const RADIO_ON: u64 = 0x31B0_1D2D_A84E_FE7B;
const YES: u64 = 1;
const NO: u64 = 0;

const BODY: u64 = 0x0035_0170;
const EMITTER: u64 = 0x0197_7810;
const PRIORITY: u64 = 0x0197_70A0;
const REQUEST: u64 = 0x0017_7370;
const CHANGE: u64 = 0x0246_FB50;
const BY_SCRIPT: u32 = 8;

pub const KNOWN: [Signature; 5] = [
    (BODY, [0x56, 0x48, 0x83, 0xec, 0x20, 0xe8, 0x56, 0x71]),
    (EMITTER, [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57]),
    (PRIORITY, [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xce]),
    (REQUEST, [0x48, 0x89, 0xc8, 0x48, 0x89, 0x11, 0xc7, 0x41]),
    (CHANGE, [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57]),
];

pub fn tune_in(hash: u32) -> bool {
    let ped = vicehook::native(PLAYER, &[]);
    let vehicle = vicehook::native(VEHICLE_OF, &[ped[0], ped[1], NO]);
    let Some(station) = station_of(hash).filter(|_| ped != [0; 2] && vehicle != [0; 2]) else {
        return false;
    };
    vicehook::native(RADIO_ON, &[vehicle[0], vehicle[1], YES]);
    let body: Body = game(BODY);
    let find: Emitter = game(EMITTER);
    let priority: Priority = game(PRIORITY);
    let request: Request = game(REQUEST);
    let change: Change = game(CHANGE);
    let mut emitter = Aligned([0u64; 2]);
    let mut level = 0u32;
    let mut asked = Aligned([0u64; 8]);
    let body = body(&vehicle);
    if body == 0 || find(body, &mut emitter.0) == 0 {
        vicehook::log(&format!("no radio found in the car: body {body:x}"));
        return false;
    }
    priority(&mut level, BY_SCRIPT, 1);
    request(&mut asked.0, station, level, BY_SCRIPT);
    change(&emitter.0, &asked.0);
    true
}
