//! Open at login (`SMAppService`) and notifications (`UNUserNotificationCenter`)
//! through the Objective-C runtime. No extra crates: the frameworks ship with macOS 13+.

use crate::native::{Owned, cf_string};
use std::ffi::{CStr, c_char, c_void};
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

type Id = *mut c_void;
type Sel = *mut c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}
#[link(name = "ServiceManagement", kind = "framework")]
unsafe extern "C" {}
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}
#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVMediaTypeAudio: Id;
}
#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {
    static _NSConcreteGlobalBlock: c_void;
}

unsafe extern "C" {
    fn flock(fd: i32, operation: i32) -> i32;
}
const LOCK_EX: i32 = 2;
const LOCK_NB: i32 = 4;

/// Holds the lock for as long as the app runs; the system drops it when the process ends,
/// also after a crash.
static INSTANCE: OnceLock<File> = OnceLock::new();

/// Locks `path` for this process. `None` means another process holds it. The file is opened
/// close-on-exec, so the `ssh` and shell children never inherit (and outlive) the lock.
fn try_lock(path: &Path) -> std::io::Result<Option<File>> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    if unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) } == 0 {
        return Ok(Some(file));
    }
    let error = std::io::Error::last_os_error();
    if error.kind() == std::io::ErrorKind::WouldBlock {
        Ok(None)
    } else {
        Err(error)
    }
}

/// `try_lock`, again and again until `limit` is over.
fn wait_for_lock(path: &Path, limit: std::time::Duration) -> std::io::Result<Option<File>> {
    let started = std::time::Instant::now();
    loop {
        let lock = try_lock(path)?;
        if lock.is_some() || started.elapsed() >= limit {
            return Ok(lock);
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// One OrbitBot app at a time: a second copy would start a second tunnel and could not start
/// its bridge. `Ok(false)` means another app already runs. One that is just quitting (`QUIT_STOP` in
/// `host.rs`) gets a moment: opened again right then, OrbitBot starts instead of doing nothing.
pub fn claim_instance(path: &Path) -> Result<bool, String> {
    // The end of an app may take 2 s for its commands, 2 s for `ssh` and 1 s for its server.
    let free = wait_for_lock(path, std::time::Duration::from_secs(6));
    match free.map_err(|error| format!("{}: {error}", path.display()))? {
        Some(file) => {
            let _ = INSTANCE.set(file);
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Brings the app that already runs to the front (LaunchServices activates a running app).
pub fn show_running_app(bundle_id: &str) {
    let _ = std::process::Command::new("/usr/bin/open")
        .args(["-b", bundle_id])
        .status();
}

fn class(name: &CStr) -> Result<Id, String> {
    let class = unsafe { objc_getClass(name.as_ptr()) };
    if class.is_null() {
        Err(format!(
            "{} ist auf diesem Mac nicht verfügbar",
            name.to_string_lossy()
        ))
    } else {
        Ok(class)
    }
}

fn sel(name: &CStr) -> Sel {
    unsafe { sel_registerName(name.as_ptr()) }
}

fn send(receiver: Id, selector: &CStr) -> Id {
    unsafe {
        let call = std::mem::transmute::<unsafe extern "C" fn(), unsafe extern "C" fn(Id, Sel) -> Id>(
            objc_msgSend,
        );
        call(receiver, sel(selector))
    }
}

fn send_int(receiver: Id, selector: &CStr) -> isize {
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, Sel) -> isize,
        >(objc_msgSend);
        call(receiver, sel(selector))
    }
}

fn send_with(receiver: Id, selector: &CStr, argument: *const c_void) -> Id {
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, Sel, *const c_void) -> Id,
        >(objc_msgSend);
        call(receiver, sel(selector), argument)
    }
}

fn send_two(receiver: Id, selector: &CStr, first: *const c_void, second: *const c_void) -> Id {
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, Sel, *const c_void, *const c_void) -> Id,
        >(objc_msgSend);
        call(receiver, sel(selector), first, second)
    }
}

fn send_three(receiver: Id, selector: &CStr, arguments: [*const c_void; 3]) -> Id {
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, Sel, *const c_void, *const c_void, *const c_void) -> Id,
        >(objc_msgSend);
        call(
            receiver,
            sel(selector),
            arguments[0],
            arguments[1],
            arguments[2],
        )
    }
}

fn send_bytes(receiver: Id, selector: &CStr, bytes: *const u8, length: usize) -> Id {
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, Sel, *const u8, usize) -> Id,
        >(objc_msgSend);
        call(receiver, sel(selector), bytes, length)
    }
}

fn send_options(receiver: Id, selector: &CStr, options: usize, block: *const c_void) {
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, Sel, usize, *const c_void),
        >(objc_msgSend);
        call(receiver, sel(selector), options, block)
    }
}

/// The current macOS control tint in sRGB.
pub fn accent_color() -> Option<String> {
    let color = send(class(c"NSColor").ok()?, c"controlAccentColor");
    let space = send(class(c"NSColorSpace").ok()?, c"sRGBColorSpace");
    let color = send_with(color, c"colorUsingColorSpace:", space);
    if color.is_null() {
        return None;
    }
    let mut components = [0.0; 4];
    // SAFETY: conversion above ensures an RGB color with four CGFloat components (RGBA).
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, Sel, *mut f64),
        >(objc_msgSend);
        call(color, sel(c"getComponents:"), components.as_mut_ptr());
    }
    let rgb = components.map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8);
    Some(format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]))
}

/// Dock and app-switcher icon while the app runs (`NSApplication.applicationIconImage`).
/// It does not change the icon Finder and Launchpad show: that one is part of the signed
/// app bundle and stays as built. Main thread only.
pub fn set_app_icon(png: &'static [u8]) -> Result<(), String> {
    let data = send_bytes(
        class(c"NSData")?,
        c"dataWithBytes:length:",
        png.as_ptr(),
        png.len(),
    );
    let image = send(class(c"NSImage")?, c"alloc");
    let image = send_with(image, c"initWithData:", data);
    if image.is_null() {
        return Err("Das Symbol konnte nicht gelesen werden".into());
    }
    let image = Released(image);
    let app = send(class(c"NSApplication")?, c"sharedApplication");
    send_with(app, c"setApplicationIconImage:", image.0);
    Ok(())
}

/// Sends `release` when dropped (for objects created with `alloc`/`init`).
struct Released(Id);

impl Drop for Released {
    fn drop(&mut self) {
        send(self.0, c"release");
    }
}

fn send_error(receiver: Id, selector: &CStr, error: &mut Id) -> bool {
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, Sel, *mut Id) -> i8,
        >(objc_msgSend);
        call(receiver, sel(selector), error) != 0
    }
}

fn text(string: Id) -> Option<String> {
    if string.is_null() {
        return None;
    }
    let pointer = send(string, c"UTF8String") as *const c_char;
    (!pointer.is_null()).then(|| {
        unsafe { CStr::from_ptr(pointer) }
            .to_string_lossy()
            .into_owned()
    })
}

fn error_text(error: Id, fallback: &str) -> String {
    if error.is_null() {
        return fallback.into();
    }
    text(send(error, c"localizedDescription")).unwrap_or_else(|| fallback.into())
}

/// Login items and notifications need the installed `.app` bundle; a bare binary would crash
/// `UNUserNotificationCenter`.
fn bundled() -> bool {
    let Ok(bundle_class) = class(c"NSBundle") else {
        return false;
    };
    let bundle = send(bundle_class, c"mainBundle");
    !bundle.is_null()
        && !send(bundle, c"bundleIdentifier").is_null()
        && text(send(bundle, c"bundlePath")).is_some_and(|path| path.ends_with(".app"))
}

fn require_bundle() -> Result<(), String> {
    if bundled() {
        Ok(())
    } else {
        Err("Nur in der installierten OrbitBot-App verfügbar".into())
    }
}

// SMAppServiceStatus: 0 not registered, 1 enabled, 2 requires approval, 3 not found.
const ENABLED: isize = 1;
const REQUIRES_APPROVAL: isize = 2;

fn main_app_service() -> Result<Id, String> {
    require_bundle()?;
    let service = send(class(c"SMAppService")?, c"mainAppService");
    if service.is_null() {
        Err("Anmeldeobjekte sind auf diesem Mac nicht verfügbar".into())
    } else {
        Ok(service)
    }
}

/// Whether OrbitBot opens at login (approval pending counts as on).
pub fn open_at_login() -> bool {
    main_app_service()
        .map(|service| matches!(send_int(service, c"status"), ENABLED | REQUIRES_APPROVAL))
        .unwrap_or(false)
}

pub fn set_open_at_login(enabled: bool) -> Result<bool, String> {
    let service = main_app_service()?;
    let selector = if enabled {
        c"registerAndReturnError:"
    } else {
        c"unregisterAndReturnError:"
    };
    let mut error = null_mut();
    if !send_error(service, selector, &mut error) && enabled != open_at_login() {
        return Err(error_text(
            error,
            "Das Anmeldeobjekt konnte nicht geändert werden",
        ));
    }
    if send_int(service, c"status") == REQUIRES_APPROVAL {
        send(class(c"SMAppService")?, c"openSystemSettingsLoginItems");
    }
    Ok(open_at_login())
}

#[repr(C)]
struct BlockDescriptor {
    reserved: usize,
    size: usize,
}

/// A global Objective-C block without captures, as the completion handler macOS requires.
#[repr(C)]
struct Block<F> {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: F,
    descriptor: *const BlockDescriptor,
}

unsafe impl<F: Sync> Sync for Block<F> {}

type AuthorizationBlock = Block<unsafe extern "C" fn(*const c_void, i8, Id)>;
type AudioBlock = Block<unsafe extern "C" fn(*const c_void, i8)>;
type NotificationSettingsBlock = Block<unsafe extern "C" fn(*const c_void, Id)>;

// The macOS completion handler updates this without blocking the webview.
// 0 not read yet, 1 asked, 2 allowed, 3 refused, 4 macOS has yet to ask.
static NOTIFY_ANSWER: AtomicU8 = AtomicU8::new(0);

unsafe extern "C" fn authorization_done(_block: *const c_void, granted: i8, _error: Id) {
    NOTIFY_ANSWER.store(if granted != 0 { 2 } else { 3 }, Ordering::Relaxed);
}

unsafe extern "C" fn notification_settings(_block: *const c_void, settings: Id) {
    let answer = match send_int(settings, c"authorizationStatus") {
        1 => 3,     // denied
        2..=4 => 2, // authorized, provisional or ephemeral
        _ => 4,     // macOS has yet to ask
    };
    NOTIFY_ANSWER.store(answer, Ordering::Relaxed);
}

/// Returns the last completed read and refreshes it against macOS in the background. The very first
/// read waits briefly for the answer, so the page does not show "not allowed" before it is known.
pub fn notification_answer() -> Option<bool> {
    let first = NOTIFY_ANSWER.load(Ordering::Relaxed) == 0;
    if let Ok(center) = notification_center() {
        // SAFETY: this selector takes a static Objective-C block and returns void.
        unsafe {
            let call = std::mem::transmute::<
                unsafe extern "C" fn(),
                unsafe extern "C" fn(Id, Sel, *const c_void),
            >(objc_msgSend);
            call(
                center,
                sel(c"getNotificationSettingsWithCompletionHandler:"),
                (&raw const NOTIFICATION_SETTINGS).cast(),
            );
        }
        // The handler runs on a macOS queue, not this thread: waiting cannot block it.
        let until = std::time::Instant::now() + std::time::Duration::from_millis(500);
        while first
            && NOTIFY_ANSWER.load(Ordering::Relaxed) == 0
            && std::time::Instant::now() < until
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    match NOTIFY_ANSWER.load(Ordering::Relaxed) {
        2 => Some(true),
        3 => Some(false),
        _ => None,
    }
}

static DESCRIPTOR: BlockDescriptor = BlockDescriptor {
    reserved: 0,
    size: size_of::<AuthorizationBlock>(),
};
static AUTHORIZATION_DONE: AuthorizationBlock = Block {
    isa: &raw const _NSConcreteGlobalBlock,
    flags: 1 << 28, // BLOCK_IS_GLOBAL
    reserved: 0,
    invoke: authorization_done,
    descriptor: &DESCRIPTOR,
};
static NOTIFICATION_SETTINGS: NotificationSettingsBlock = Block {
    isa: &raw const _NSConcreteGlobalBlock,
    flags: 1 << 28,
    reserved: 0,
    invoke: notification_settings,
    descriptor: &DESCRIPTOR,
};

pub fn microphone_answer() -> Option<bool> {
    let device = class(c"AVCaptureDevice").ok()?;
    // SAFETY: AVMediaTypeAudio is the framework's process-lifetime NSString.
    let status = unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, Sel, Id) -> isize,
        >(objc_msgSend);
        call(
            device,
            sel(c"authorizationStatusForMediaType:"),
            AVMediaTypeAudio,
        )
    };
    match status {
        1 | 2 => Some(false),
        3 => Some(true),
        _ => None,
    }
}

pub fn request_microphone() -> Result<(), String> {
    require_bundle()?;
    unsafe extern "C" fn done(_block: *const c_void, _granted: i8) {}
    static COMPLETION: AudioBlock = Block {
        isa: &raw const _NSConcreteGlobalBlock,
        flags: 1 << 28,
        reserved: 0,
        invoke: done,
        descriptor: &DESCRIPTOR,
    };
    let device = class(c"AVCaptureDevice")?;
    // SAFETY: the media type and no-capture completion block both have static lifetimes.
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, Sel, Id, *const c_void),
        >(objc_msgSend);
        call(
            device,
            sel(c"requestAccessForMediaType:completionHandler:"),
            AVMediaTypeAudio,
            (&raw const COMPLETION).cast(),
        );
    }
    Ok(())
}

fn notification_center() -> Result<Id, String> {
    require_bundle()?;
    let center = send(
        class(c"UNUserNotificationCenter")?,
        c"currentNotificationCenter",
    );
    if center.is_null() {
        Err("Mitteilungen sind auf diesem Mac nicht verfügbar".into())
    } else {
        Ok(center)
    }
}

/// Shows the macOS notification prompt once; later calls return silently.
pub fn request_notifications() -> Result<(), String> {
    let center = notification_center()?;
    NOTIFY_ANSWER.store(1, Ordering::SeqCst);
    // UNAuthorizationOptionSound | UNAuthorizationOptionAlert
    send_options(
        center,
        c"requestAuthorizationWithOptions:completionHandler:",
        6,
        (&raw const AUTHORIZATION_DONE).cast(),
    );
    Ok(())
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub fn notify(title: &str, body: &str) -> Result<(), String> {
    let center = notification_center()?;
    let content = send(
        send(class(c"UNMutableNotificationContent")?, c"alloc"),
        c"init",
    );
    if content.is_null() {
        return Err("Die Mitteilung konnte nicht erstellt werden".into());
    }
    let content = Released(content);
    let id = format!("orbitbot-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed));
    let (title, body, id): (Owned, Owned, Owned) =
        unsafe { (cf_string(title)?, cf_string(body)?, cf_string(&id)?) };
    send_with(content.0, c"setTitle:", title.0);
    send_with(content.0, c"setBody:", body.0);
    let sound = send(class(c"UNNotificationSound")?, c"defaultSound");
    send_with(content.0, c"setSound:", sound.cast_const());
    let request = send_three(
        class(c"UNNotificationRequest")?,
        c"requestWithIdentifier:content:trigger:",
        [id.0, content.0.cast_const(), std::ptr::null()],
    );
    if request.is_null() {
        return Err("Die Mitteilung konnte nicht erstellt werden".into());
    }
    send_two(
        center,
        c"addNotificationRequest:withCompletionHandler:",
        request.cast_const(),
        std::ptr::null(),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{try_lock, wait_for_lock};

    #[test]
    fn an_app_opened_while_the_old_one_quits_gets_its_turn() {
        let path = std::env::temp_dir().join(format!("orbitbot-quitting-{}", std::process::id()));
        let quitting = try_lock(&path).unwrap().unwrap();
        let limit = std::time::Duration::from_millis(100);
        assert!(wait_for_lock(&path, limit).unwrap().is_none());
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            drop(quitting);
        });
        let limit = std::time::Duration::from_secs(10);
        assert!(wait_for_lock(&path, limit).unwrap().is_some());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_second_claim_fails_until_the_first_is_dropped() {
        let path = std::env::temp_dir().join(format!("orbitbot-instance-{}", std::process::id()));
        let first = try_lock(&path).unwrap();
        assert!(first.is_some(), "the first claim gets the lock");
        assert!(
            try_lock(&path).unwrap().is_none(),
            "the second one is refused"
        );
        drop(first);
        // Parallel tests fork children; between fork and exec a child still shares the lock.
        let free = (0..100).any(|_| {
            try_lock(&path).unwrap().is_some() || {
                std::thread::sleep(std::time::Duration::from_millis(10));
                false
            }
        });
        assert!(free, "free again after the first ended");
        let _ = std::fs::remove_file(&path);
    }
}
