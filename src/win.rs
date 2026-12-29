//! Windows API（自己宣告 extern，不用第三方套件）。
use std::ffi::{c_void, OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

type Handle = *mut c_void;

#[repr(C)]
struct BasicLimit {
    per_process_user_time: i64,
    per_job_user_time: i64,
    limit_flags: u32,
    min_working_set: usize,
    max_working_set: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}
#[repr(C)]
struct ExtendedLimit {
    basic: BasicLimit,
    io: [u64; 6],
    process_memory: usize,
    job_memory: usize,
    peak_process: usize,
    peak_job: usize,
}
#[repr(C)]
struct MemoryStatus {
    length: u32,
    load: u32,
    total_phys: u64,
    avail_phys: u64,
    rest: [u64; 5],
}
#[repr(C)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    ms: u16,
}
#[repr(C)]
struct OsVersion {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
    csd: [u16; 128],
}
#[repr(C)]
struct DisplayDevice {
    cb: u32,
    name: [u16; 32],
    string: [u16; 128],
    flags: u32,
    id: [u16; 128],
    key: [u16; 128],
}
#[repr(C)]
struct Guid {
    a: u32,
    b: u16,
    c: u16,
    d: [u8; 8],
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateJobObjectW(attr: *const c_void, name: *const u16) -> Handle;
    fn SetInformationJobObject(job: Handle, class: i32, info: *const c_void, len: u32) -> i32;
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
    fn GetCurrentProcess() -> Handle;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn GetDiskFreeSpaceExW(dir: *const u16, avail: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
    fn GetLocalTime(time: *mut SystemTime);
    fn FileTimeToSystemTime(file: *const [u32; 2], system: *mut SystemTime) -> i32;
    fn SystemTimeToTzSpecificLocalTime(zone: *const c_void, utc: *const SystemTime, local: *mut SystemTime) -> i32;
    fn GlobalLock(mem: Handle) -> *const u16;
    fn GlobalUnlock(mem: Handle) -> i32;
    fn GlobalSize(mem: Handle) -> usize;
    fn CreateFileW(name: *const u16, access: u32, share: u32, security: *const c_void, disposition: u32, flags: u32, template: Handle) -> Handle;
    fn GetFileInformationByHandle(file: Handle, info: *mut [u32; 13]) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
}
#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(key: isize, sub: *const u16, value: *const u16, flags: u32, kind: *mut u32, data: *mut c_void, len: *mut u32) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn EnumDisplayDevicesW(device: *const u16, index: u32, out: *mut DisplayDevice, flags: u32) -> i32;
    fn OpenClipboard(owner: Handle) -> i32;
    fn GetClipboardData(format: u32) -> Handle;
    fn CloseClipboard() -> i32;
}
#[link(name = "ntdll")]
extern "system" {
    fn RtlGetVersion(info: *mut OsVersion) -> i32;
}
#[link(name = "shell32")]
extern "system" {
    fn SHGetKnownFolderPath(id: *const Guid, flags: u32, token: Handle, path: *mut *mut u16) -> i32;
}
#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(p: *mut c_void);
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}
fn from_wide(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

/// 讓本行程和它之後開的子行程（ffmpeg）在本行程結束時一起結束。
pub fn kill_children_on_exit() -> Result<(), String> {
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return Err("建立 Job Object 失敗".into());
        }
        let mut info: ExtendedLimit = std::mem::zeroed();
        info.basic.limit_flags = 0x2000; // KILL_ON_JOB_CLOSE
        let len = std::mem::size_of::<ExtendedLimit>() as u32;
        if SetInformationJobObject(job, 9, &info as *const _ as *const c_void, len) == 0 {
            return Err("設定 Job Object 失敗".into());
        }
        if AssignProcessToJobObject(job, GetCurrentProcess()) == 0 {
            return Err("加入 Job Object 失敗".into());
        }
        // handle 刻意不關：行程結束時系統關閉它，子行程跟著結束。
    }
    Ok(())
}

/// 改名；replace=false 時目的已存在就失敗。
pub fn move_file(from: &Path, to: &Path, replace: bool) -> std::io::Result<()> {
    let flags = if replace { 1 } else { 0 };
    let ok = unsafe { MoveFileExW(wide(from.as_os_str()).as_ptr(), wide(to.as_os_str()).as_ptr(), flags) };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// 資料夾或檔案的身分（磁碟區序號、檔案編號、建立時間）；同一個東西用不同路徑打開也一樣。
pub fn identity(path: &Path) -> Option<[u32; 5]> {
    unsafe {
        // 只問屬性；0x02000000 才打得開資料夾。
        let h = CreateFileW(wide(path.as_os_str()).as_ptr(), 0, 7, std::ptr::null(), 3, 0x0200_0000, std::ptr::null_mut());
        if h as isize == -1 {
            return None;
        }
        let mut i = [0u32; 13];
        let ok = GetFileInformationByHandle(h, &mut i);
        CloseHandle(h);
        // 7：磁碟區序號；11、12：檔案編號；1、2：建立時間
        (ok != 0 && (i[11] | i[12]) != 0).then_some([i[7], i[11], i[12], i[1], i[2]])
    }
}

pub fn free_space(dir: &Path) -> std::io::Result<u64> {
    let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
    let ok = unsafe { GetDiskFreeSpaceExW(wide(dir.as_os_str()).as_ptr(), &mut avail, &mut total, &mut free) };
    if ok == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(avail)
    }
}

pub fn total_memory() -> u64 {
    unsafe {
        let mut m: MemoryStatus = std::mem::zeroed();
        m.length = std::mem::size_of::<MemoryStatus>() as u32;
        if GlobalMemoryStatusEx(&mut m) == 0 {
            0
        } else {
            m.total_phys
        }
    }
}

/// (年,月,日,時,分,秒)
pub fn local_time() -> (u16, u16, u16, u16, u16, u16) {
    unsafe {
        let mut t: SystemTime = std::mem::zeroed();
        GetLocalTime(&mut t);
        (t.year, t.month, t.day, t.hour, t.minute, t.second)
    }
}

/// UTC 秒（1970 起）→ 這台電腦時區的 (年,月,日,時,分,秒)；照那一天的日光節約規則。
pub fn to_local(epoch: i64) -> Option<(u16, u16, u16, u16, u16, u16)> {
    let ticks = u64::try_from(epoch.checked_add(11_644_473_600)?).ok()?.checked_mul(10_000_000)?;
    let file = [ticks as u32, (ticks >> 32) as u32];
    unsafe {
        let mut utc: SystemTime = std::mem::zeroed();
        let mut t: SystemTime = std::mem::zeroed();
        if FileTimeToSystemTime(&file, &mut utc) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut t) == 0 {
            return None;
        }
        Some((t.year, t.month, t.day, t.hour, t.minute, t.second))
    }
}

pub fn windows_version() -> String {
    unsafe {
        let mut v: OsVersion = std::mem::zeroed();
        v.size = std::mem::size_of::<OsVersion>() as u32;
        if RtlGetVersion(&mut v) != 0 {
            return "查不到".into();
        }
        let name = if v.major == 10 && v.build >= 22000 { 11 } else { v.major };
        format!("Windows {} (build {})", name, v.build)
    }
}

pub fn cpu_name() -> String {
    let sub = wide(OsStr::new("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"));
    let value = wide(OsStr::new("ProcessorNameString"));
    let mut buf = [0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    let hklm = 0x8000_0002u32 as i32 as isize;
    let rc = unsafe { RegGetValueW(hklm, sub.as_ptr(), value.as_ptr(), 2, std::ptr::null_mut(), buf.as_mut_ptr() as *mut c_void, &mut len) };
    if rc == 0 {
        from_wide(&buf).trim().to_string()
    } else {
        "查不到".into()
    }
}

pub fn display_names() -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for i in 0..16 {
        unsafe {
            let mut d: DisplayDevice = std::mem::zeroed();
            d.cb = std::mem::size_of::<DisplayDevice>() as u32;
            if EnumDisplayDevicesW(std::ptr::null(), i, &mut d, 0) == 0 {
                break;
            }
            let s = from_wide(&d.string);
            if !s.is_empty() && !names.contains(&s) {
                names.push(s);
            }
        }
    }
    names
}

pub fn videos_folder() -> Option<PathBuf> {
    let id = Guid { a: 0x18989B1D, b: 0x99B5, c: 0x455B, d: [0x84, 0x1C, 0xAB, 0x7C, 0x74, 0xE4, 0xDD, 0xFC] };
    unsafe {
        let mut p: *mut u16 = std::ptr::null_mut();
        let rc = SHGetKnownFolderPath(&id, 0, std::ptr::null_mut(), &mut p);
        let result = if rc == 0 && !p.is_null() {
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            Some(PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(p, n))))
        } else {
            None
        };
        CoTaskMemFree(p as *mut c_void);
        result
    }
}

pub fn clipboard_text() -> Result<String, String> {
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("打不開剪貼簿".into());
        }
        let handle = GetClipboardData(13); // CF_UNICODETEXT
        let result = if handle.is_null() {
            Err("剪貼簿裡沒有文字".into())
        } else {
            let p = GlobalLock(handle);
            if p.is_null() {
                Err("讀不到剪貼簿".into())
            } else {
                let max = GlobalSize(handle) / 2;
                let s = from_wide(std::slice::from_raw_parts(p, max));
                GlobalUnlock(handle);
                Ok(s)
            }
        };
        CloseClipboard();
        result
    }
}
