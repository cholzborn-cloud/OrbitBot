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

pub(crate) type Id = *mut c_void;
type Sel = *mut c_void;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn object_getClass(object: Id) -> Id;
    fn sel_registerName(name: *const c_char) -> Sel;
    fn objc_msgSend();
    fn objc_allocateClassPair(superclass: Id, name: *const c_char, extra: usize) -> Id;
    fn objc_registerClassPair(class: Id);
    fn class_addMethod(
        class: Id,
        name: Sel,
        method: unsafe extern "C" fn(),
        types: *const c_char,
    ) -> i8;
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
#[link(name = "EventKit", kind = "framework")]
unsafe extern "C" {}
#[link(name = "Contacts", kind = "framework")]
unsafe extern "C" {}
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
    let mut file = OpenOptions::new();
    let file = crate::folder::keep(file.create(true).truncate(false).write(true), path)?;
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

pub(crate) fn class(name: &CStr) -> Result<Id, String> {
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

pub(crate) fn sel(name: &CStr) -> Sel {
    unsafe { sel_registerName(name.as_ptr()) }
}

pub(crate) fn send(receiver: Id, selector: &CStr) -> Id {
    unsafe {
        let call = std::mem::transmute::<unsafe extern "C" fn(), unsafe extern "C" fn(Id, Sel) -> Id>(
            objc_msgSend,
        );
        call(receiver, sel(selector))
    }
}

pub(crate) fn send_int(receiver: Id, selector: &CStr) -> isize {
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, Sel) -> isize,
        >(objc_msgSend);
        call(receiver, sel(selector))
    }
}

pub(crate) fn send_with(receiver: Id, selector: &CStr, argument: *const c_void) -> Id {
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

/// Sends `release` when dropped (for objects created with `alloc`/`init`).
pub(crate) struct Released(pub(crate) Id);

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

pub(crate) fn text(string: Id) -> Option<String> {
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

pub(crate) fn error_text(error: Id, fallback: &str) -> String {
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

pub(crate) fn require_bundle() -> Result<(), String> {
    if bundled() {
        Ok(())
    } else {
        Err(crate::lang::t(
            "Nur in der installierten OrbitBot-App verfügbar",
            "Only available in the installed OrbitBot app",
        )
        .into())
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
pub(crate) struct BlockDescriptor {
    pub(crate) reserved: usize,
    pub(crate) size: usize,
}

/// A global Objective-C block without captures, as the completion handler macOS requires.
#[repr(C)]
pub(crate) struct Block<F> {
    pub(crate) isa: *const c_void,
    pub(crate) flags: i32,
    pub(crate) reserved: i32,
    pub(crate) invoke: F,
    pub(crate) descriptor: *const BlockDescriptor,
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

/// Between the number of a notification and the chat it is about. In the identifier, so a click
/// still finds the chat after OrbitBot was started again.
const CHAT_MARK: char = '|';

/// Whether this is a chat as the page names it (`bot:<id>`, `group:<id>`).
fn is_chat(chat: &str) -> bool {
    chat.split_once(':').is_some_and(|(kind, id)| {
        matches!(kind, "bot" | "group")
            && (1..=64).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    })
}

fn notification_id(number: u64, chat: Option<&str>) -> String {
    match chat.filter(|chat| is_chat(chat)) {
        Some(chat) => format!("orbitbot-{number}{CHAT_MARK}{chat}"),
        None => format!("orbitbot-{number}"),
    }
}

fn chat_of(notification_id: &str) -> Option<&str> {
    let (_, chat) = notification_id.split_once(CHAT_MARK)?;
    is_chat(chat).then_some(chat)
}

type OnClick = Box<dyn Fn(Option<String>) + Send + Sync>;
static ON_CLICK: OnceLock<OnClick> = OnceLock::new();

/// `userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:`
unsafe extern "C" fn notification_clicked(
    _this: Id,
    _selector: Sel,
    _center: Id,
    response: Id,
    done: *const c_void,
) {
    let request = send(send(response, c"notification"), c"request");
    let id = text(send(request, c"identifier")).unwrap_or_default();
    if let Some(on_click) = ON_CLICK.get() {
        on_click(chat_of(&id).map(String::from));
    }
    if !done.is_null() {
        // SAFETY: macOS hands over a block without arguments and waits for this call.
        unsafe {
            let block = done.cast::<Block<unsafe extern "C" fn(*const c_void)>>();
            ((*block).invoke)(done);
        }
    }
}

/// Calls `on_click` with the chat of a clicked notification. Once, before the app has finished
/// starting, so the click that opened OrbitBot counts, too.
pub fn watch_notification_clicks(
    on_click: impl Fn(Option<String>) + Send + Sync + 'static,
) -> Result<(), String> {
    let center = notification_center()?;
    if ON_CLICK.set(Box::new(on_click)).is_err() {
        return Ok(());
    }
    let parent = class(c"NSObject")?;
    // SAFETY: a new class with one method whose signature matches the type string (three objects,
    // the last one a block, no result).
    let delegate = unsafe {
        let own = objc_allocateClassPair(parent, c"OrbitBotNotificationClicks".as_ptr(), 0);
        if own.is_null() {
            return Err("Klicks auf Mitteilungen sind nicht verfügbar".into());
        }
        class_addMethod(
            own,
            sel(c"userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:"),
            std::mem::transmute::<
                unsafe extern "C" fn(Id, Sel, Id, Id, *const c_void),
                unsafe extern "C" fn(),
            >(notification_clicked),
            c"v@:@@@?".as_ptr(),
        );
        objc_registerClassPair(own);
        send(send(own, c"alloc"), c"init")
    };
    // The center does not keep it: this one object lives as long as the app.
    send_with(center, c"setDelegate:", delegate);
    Ok(())
}

type OnPdfSave = Box<dyn Fn(String) + Send + Sync>;
static ON_PDF_SAVE: OnceLock<OnPdfSave> = OnceLock::new();
const SAVE_PDF: &CStr = c"_webView:saveDataToFile:suggestedFilename:mimeType:originatingURL:";

unsafe extern "C" fn pdf_saved(
    _this: Id,
    _selector: Sel,
    _web_view: Id,
    _data: Id,
    _name: Id,
    _kind: Id,
    url: Id,
) {
    if let (Some(on_save), Some(url)) = (ON_PDF_SAVE.get(), text(send(url, c"absoluteString"))) {
        on_save(url);
    }
}

/// Teaches the class of a web view's UI delegate to save a PDF.
fn add_pdf_save(delegate: Id) -> bool {
    // SAFETY: the method's signature matches the type string (five objects, no result).
    unsafe {
        class_addMethod(
            object_getClass(delegate),
            sel(SAVE_PDF),
            std::mem::transmute::<
                unsafe extern "C" fn(Id, Sel, Id, Id, Id, Id, Id),
                unsafe extern "C" fn(),
            >(pdf_saved),
            c"v@:@@@@@".as_ptr(),
        ) != 0
    }
}

/// An empty page that counts as the one at `address`, with the storage of that address. Loads nothing from there.
/// Main thread only.
pub fn show_empty_page(web_view: Id, address: &str) -> Result<(), String> {
    // SAFETY: both are released after the calls; WebKit copies what it keeps.
    let (page, address): (Owned, Owned) =
        unsafe { (cf_string("<!doctype html>")?, cf_string(address)?) };
    let url = send_with(class(c"NSURL")?, c"URLWithString:", address.0);
    if url.is_null() {
        return Err("The address is none".into());
    }
    send_two(web_view, c"loadHTMLString:baseURL:", page.0, url);
    Ok(())
}

/// Calls `on_save` with the address of a PDF whose arrow in WebKit's own bar was clicked. WebKit leaves
/// the saving to the app and does nothing at all if the UI delegate has no method for it; wry has none.
/// Main thread only, once.
pub fn watch_pdf_saves(
    web_view: Id,
    on_save: impl Fn(String) + Send + Sync + 'static,
) -> Result<(), String> {
    let delegate = send(web_view, c"UIDelegate");
    if delegate.is_null() || ON_PDF_SAVE.set(Box::new(on_save)).is_err() || !add_pdf_save(delegate)
    {
        return Err("The PDF bar cannot save".into());
    }
    // WebKit looks up what a delegate can do only when it is set. wry keeps the object itself.
    send_with(web_view, c"setUIDelegate:", null_mut());
    send_with(web_view, c"setUIDelegate:", delegate);
    Ok(())
}

pub fn notify(title: &str, body: &str, chat: Option<&str>) -> Result<(), String> {
    let center = notification_center()?;
    let content = send(
        send(class(c"UNMutableNotificationContent")?, c"alloc"),
        c"init",
    );
    if content.is_null() {
        return Err("Die Mitteilung konnte nicht erstellt werden".into());
    }
    let content = Released(content);
    let id = notification_id(NEXT_ID.fetch_add(1, Ordering::Relaxed), chat);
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

/// The personal data macOS guards by kind. A command of an Orbi counts as OrbitBot there.
#[derive(Clone, Copy)]
pub enum Personal {
    Calendar,
    Reminders,
    Contacts,
}

impl Personal {
    pub fn named(kind: &str) -> Option<Self> {
        match kind {
            "calendar" => Some(Self::Calendar),
            "reminders" => Some(Self::Reminders),
            "contacts" => Some(Self::Contacts),
            _ => None,
        }
    }

    /// The class to ask, and its number for this kind (`EKEntityType`, `CNEntityType`).
    fn store(self) -> (&'static CStr, usize) {
        match self {
            Self::Calendar => (c"EKEventStore", 0),
            Self::Reminders => (c"EKEventStore", 1),
            Self::Contacts => (c"CNContactStore", 0),
        }
    }

    /// What the user answered; `None` as long as macOS has not asked. Only reads.
    pub fn answer(self) -> Option<bool> {
        let (store, entity) = self.store();
        let store = class(store).ok()?;
        // SAFETY: a class method that takes and returns an integer.
        let status = unsafe {
            let call = std::mem::transmute::<
                unsafe extern "C" fn(),
                unsafe extern "C" fn(Id, Sel, usize) -> isize,
            >(objc_msgSend);
            call(store, sel(c"authorizationStatusForEntityType:"), entity)
        };
        personal_answer(status)
    }

    /// Shows the question of macOS, once; the answer comes with a later `answer`.
    pub fn request(self) -> Result<(), String> {
        require_bundle()?;
        unsafe extern "C" fn done(_block: *const c_void, _granted: i8, _error: Id) {}
        static COMPLETION: AuthorizationBlock = Block {
            isa: &raw const _NSConcreteGlobalBlock,
            flags: 1 << 28,
            reserved: 0,
            invoke: done,
            descriptor: &DESCRIPTOR,
        };
        let block = (&raw const COMPLETION).cast();
        let (name, entity) = self.store();
        // Never released: it has to outlive the question, and a run has a few of them at most.
        let store = send(send(class(name)?, c"alloc"), c"init");
        if store.is_null() {
            return Err(crate::lang::t(
                "macOS kann gerade nicht fragen",
                "macOS cannot ask right now",
            )
            .into());
        }
        let full = match self {
            Self::Calendar => c"requestFullAccessToEventsWithCompletion:",
            Self::Reminders => c"requestFullAccessToRemindersWithCompletion:",
            Self::Contacts => {
                let ask = c"requestAccessForEntityType:completionHandler:";
                send_options(store, ask, entity, block);
                return Ok(());
            }
        };
        // From macOS 14 on the older call no longer asks for reading.
        if responds(store, full) {
            send_with(store, full, block);
        } else {
            let ask = c"requestAccessToEntityType:completion:";
            send_options(store, ask, entity, block);
        }
        Ok(())
    }
}

/// `EKAuthorizationStatus` and `CNAuthorizationStatus`: 0 not asked, 1 restricted, 2 denied, 3 full
/// access, 4 only a part (adding events), which is not enough to read.
fn personal_answer(status: isize) -> Option<bool> {
    match status {
        1 | 2 | 4 => Some(false),
        3 => Some(true),
        _ => None,
    }
}

pub(crate) fn responds(receiver: Id, selector: &CStr) -> bool {
    // SAFETY: every object takes `respondsToSelector:` and answers with a BOOL.
    unsafe {
        let call = std::mem::transmute::<
            unsafe extern "C" fn(),
            unsafe extern "C" fn(Id, Sel, Sel) -> i8,
        >(objc_msgSend);
        call(receiver, sel(c"respondsToSelector:"), sel(selector)) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Id, ON_PDF_SAVE, Personal, Released, SAVE_PDF, Sel, add_pdf_save, chat_of, class,
        notification_id, objc_allocateClassPair, objc_msgSend, objc_registerClassPair,
        personal_answer, responds, sel, send, send_with, try_lock, wait_for_lock,
    };
    use crate::native::cf_string;
    use std::ptr::null_mut;

    #[test]
    fn the_arrow_in_the_pdf_bar_reaches_the_app() {
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(
            ON_PDF_SAVE
                .set(Box::new(move |url| tx.send(url).unwrap()))
                .is_ok()
        );
        let address = "http://127.0.0.1:7630/api/attachments/a1";
        // SAFETY: a class of its own stands in for wry's delegate; the call has the method's signature.
        unsafe {
            let parent = class(c"NSObject").unwrap();
            let own = objc_allocateClassPair(parent, c"OrbitBotTestDelegate".as_ptr(), 0);
            objc_registerClassPair(own);
            let delegate = Released(send(send(own, c"alloc"), c"init"));
            assert!(!responds(delegate.0, SAVE_PDF));
            assert!(add_pdf_save(delegate.0));
            assert!(responds(delegate.0, SAVE_PDF));
            let text = cf_string(address).unwrap();
            let url = send_with(class(c"NSURL").unwrap(), c"URLWithString:", text.0);
            let call = std::mem::transmute::<
                unsafe extern "C" fn(),
                unsafe extern "C" fn(Id, Sel, Id, Id, Id, Id, Id),
            >(objc_msgSend);
            let none = null_mut();
            call(delegate.0, sel(SAVE_PDF), none, none, none, none, url);
        }
        assert_eq!(rx.try_recv().unwrap(), address);
    }

    #[test]
    fn a_notification_keeps_its_chat_in_its_identifier() {
        for chat in ["bot:ce02d909", "group:g_1-a"] {
            assert_eq!(chat_of(&notification_id(7, Some(chat))), Some(chat));
        }
        for other in ["pair:a", "bot:", "bot:a'b", "bot:a|b", "bot:ä", "x"] {
            assert_eq!(notification_id(7, Some(other)), "orbitbot-7", "{other}");
        }
        assert_eq!(notification_id(7, None), "orbitbot-7");
        assert_eq!(chat_of("orbitbot-7"), None);
        assert_eq!(chat_of("orbitbot-7|javascript:1"), None);
    }

    #[test]
    fn only_full_access_to_personal_data_counts_as_allowed() {
        let answers = [0, 1, 2, 3, 4].map(personal_answer);
        assert_eq!(
            answers,
            [None, Some(false), Some(false), Some(true), Some(false)]
        );
        for kind in ["calendar", "reminders", "contacts"] {
            let personal = Personal::named(kind).unwrap();
            let store = class(personal.store().0).unwrap();
            assert!(responds(store, c"authorizationStatusForEntityType:"));
            // Only looks: a test must not make macOS ask.
            let _ = personal.answer();
        }
        assert!(Personal::named("screen").is_none());
    }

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
