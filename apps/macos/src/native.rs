use std::ffi::c_void;
use std::os::raw::c_ulong;
use std::process::Command;

#[derive(Clone, Copy)]
#[repr(C)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[repr(C)]
struct CGSize {
    width: f64,
    height: f64,
}

#[repr(C)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}

type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFMutableDataRef = *mut c_void;
type CGImageRef = *mut c_void;
type CGEventRef = *mut c_void;
type CGImageDestinationRef = *mut c_void;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: CFTypeRef);
    fn CFStringCreateWithBytes(
        allocator: CFTypeRef,
        bytes: *const u8,
        length: isize,
        encoding: u32,
        external: bool,
    ) -> CFStringRef;
    fn CFDataCreateMutable(allocator: CFTypeRef, capacity: isize) -> CFMutableDataRef;
    fn CFDataGetLength(data: CFMutableDataRef) -> isize;
    fn CFDataGetBytePtr(data: CFMutableDataRef) -> *const u8;
    fn CFArrayGetCount(array: CFTypeRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CFTypeRef, index: isize) -> CFTypeRef;
    fn CFDictionaryGetValue(dictionary: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn CFNumberGetValue(number: CFTypeRef, kind: isize, value: *mut c_void) -> bool;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrustedWithOptions(options: CFTypeRef) -> bool;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayIsMain(display: u32) -> u32;
    fn CGDisplayBounds(display: u32) -> CGRect;
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFTypeRef;
    fn CGWindowListCreateImage(
        bounds: CGRect,
        list_options: u32,
        window_id: u32,
        image_options: u32,
    ) -> CGImageRef;
    fn CGEventCreateMouseEvent(
        source: *const c_void,
        event_type: u32,
        position: CGPoint,
        button: u32,
    ) -> CGEventRef;
    fn CGEventCreateKeyboardEvent(
        source: *const c_void,
        key_code: u16,
        key_down: bool,
    ) -> CGEventRef;
    fn CGEventKeyboardSetUnicodeString(event: CGEventRef, length: c_ulong, string: *const u16);
    fn CGEventPost(tap: u32, event: CGEventRef);
}

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageDestinationCreateWithData(
        data: CFMutableDataRef,
        kind: CFStringRef,
        count: usize,
        options: CFTypeRef,
    ) -> CGImageDestinationRef;
    fn CGImageDestinationAddImage(
        destination: CGImageDestinationRef,
        image: CGImageRef,
        properties: CFTypeRef,
    );
    fn CGImageDestinationFinalize(destination: CGImageDestinationRef) -> bool;
}

pub(crate) struct Owned(pub(crate) CFTypeRef);

impl Owned {
    pub(crate) unsafe fn new(pointer: CFTypeRef) -> Result<Self, String> {
        if pointer.is_null() {
            Err("macOS returned no object".into())
        } else {
            Ok(Self(pointer))
        }
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) }
    }
}

pub fn permission_status() -> (bool, bool) {
    (screen_permission(), input_permission())
}

/// Only checks: no macOS prompt. The setup opens System Settings with the drag helper instead,
/// so the person never gets a prompt and the settings window at the same time.
pub fn request_screen_permission() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// Only checks, like `request_screen_permission`.
pub fn request_input_permission() -> bool {
    unsafe { AXIsProcessTrustedWithOptions(std::ptr::null()) }
}

/// macOS has no API for Full Disk Access, so this tries to open files only it unlocks, read-only and
/// without reading a byte. `None` when none of them exists. Never asks: Full Disk Access has no prompt.
/// The `Containers` folders are left out on purpose: they would ask about "data from other apps".
pub fn full_disk_access() -> Option<bool> {
    let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
    full_disk_answer(
        [
            home.join("Library/Application Support/com.apple.TCC/TCC.db"),
            home.join("Library/Safari"),
            home.join("Library/Mail"),
        ]
        .iter()
        .map(|path| probe(path)),
    )
}

/// Opens a file or lists a folder. Only `stat` would succeed without the permission too.
fn probe(path: &std::path::Path) -> std::io::Result<()> {
    if path.is_dir() {
        std::fs::read_dir(path)?.next().transpose().map(|_| ())
    } else {
        std::fs::File::open(path).map(|_| ())
    }
}

/// The first readable file means allowed, the first refused one not allowed; missing files say nothing.
fn full_disk_answer(results: impl IntoIterator<Item = std::io::Result<()>>) -> Option<bool> {
    for result in results {
        match result {
            Ok(()) => return Some(true),
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                return Some(false);
            }
            Err(_) => {}
        }
    }
    None
}

pub fn open_permission_settings(kind: &str) -> Result<(), String> {
    let pane = match kind {
        "screen" => "com.apple.preference.security?Privacy_ScreenCapture",
        "input" => "com.apple.preference.security?Privacy_Accessibility",
        "notifications" => "com.apple.preference.notifications",
        "microphone" => "com.apple.preference.security?Privacy_Microphone",
        // Older server pages send "full-disk".
        "fullDisk" | "full-disk" => "com.apple.preference.security?Privacy_AllFiles",
        "calendar" => "com.apple.preference.security?Privacy_Calendars",
        "reminders" => "com.apple.preference.security?Privacy_Reminders",
        "contacts" => "com.apple.preference.security?Privacy_Contacts",
        "automation" => "com.apple.preference.security?Privacy_Automation",
        "speech" => "com.apple.preference.security?Privacy_SpeechRecognition",
        "dictation" => "com.apple.Keyboard-Settings.extension?Dictation",
        _ => return Err(crate::lang::t("Unbekannte Berechtigung", "Unknown permission").into()),
    };
    Command::new("open")
        .arg(format!("x-apple.systempreferences:{pane}"))
        .status()
        .map_err(|error| error.to_string())?
        .success()
        .then_some(())
        .ok_or_else(|| {
            crate::lang::t(
                "Die Systemeinstellungen konnten nicht geöffnet werden",
                "System Settings could not be opened",
            )
            .into()
        })
}

/// Opens a web, mail, phone or map link with the app macOS has for it.
pub fn open_external(url: &tauri::Url) -> Result<(), String> {
    if !crate::access::opens_outside(url.scheme()) {
        return Err("Diese Art von Link lässt sich nicht öffnen".into());
    }
    Command::new("open")
        .arg(url.as_str())
        .status()
        .map_err(|error| error.to_string())?
        .success()
        .then_some(())
        .ok_or_else(|| "Der Link konnte nicht geöffnet werden".into())
}

// `CGWindowListCreateImage` arguments. Nominal resolution gives one image pixel per point,
// the unit of `CGDisplayBounds` and of the click coordinates, also on Retina displays. The
// desktop (wallpaper, icons) is part of the shot: "exclude desktop elements" (16) is a
// *list* option and must not be used here.
const WINDOW_LIST_ON_SCREEN_ONLY: u32 = 1 << 0;
const NULL_WINDOW: u32 = 0;
const IMAGE_NOMINAL_RESOLUTION: u32 = 1 << 4;

/// One active display, in points. The origin is in the global coordinate space that clicks use:
/// the main display starts at 0, 0 and others may sit at negative or larger offsets.
#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    id: u32,
    pub main: bool,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Most displays listed; a Mac has a handful.
const MAX_DISPLAYS: usize = 16;

/// The active displays, the main one first (index 0), the others in the system's order.
pub fn displays() -> Result<Vec<Display>, String> {
    let mut ids = [0u32; MAX_DISPLAYS];
    let mut count = 0u32;
    let status =
        unsafe { CGGetActiveDisplayList(MAX_DISPLAYS as u32, ids.as_mut_ptr(), &mut count) };
    if status != 0 {
        return Err("The displays could not be listed".into());
    }
    let mut list: Vec<Display> = ids[..(count as usize).min(MAX_DISPLAYS)]
        .iter()
        .map(|&id| {
            let bounds = unsafe { CGDisplayBounds(id) };
            Display {
                id,
                main: unsafe { CGDisplayIsMain(id) } != 0,
                x: bounds.origin.x,
                y: bounds.origin.y,
                width: bounds.size.width,
                height: bounds.size.height,
            }
        })
        .collect();
    main_first(&mut list);
    Ok(list)
}

fn main_first(list: &mut [Display]) {
    list.sort_by_key(|display| !display.main); // stable: the others keep their order
}

fn pick(list: &[Display], index: usize) -> Result<&Display, String> {
    list.get(index).ok_or_else(|| {
        format!(
            "Display {index} does not exist; there are {} (0 is the main display)",
            list.len()
        )
    })
}

/// PNG of one display (`display` 0 = main display). One image pixel is one point, so pixel
/// (px, py) of the image is the global point (x + px, y + py) of that display.
pub fn screenshot(display: usize) -> Result<Vec<u8>, String> {
    if !request_screen_permission() {
        return Err(
            "Allow OrbitBot under System Settings → Privacy & Security → Screen Recording".into(),
        );
    }
    let list = displays()?;
    let target = pick(&list, display)?;
    unsafe {
        let bounds = CGDisplayBounds(target.id);
        let image = Owned::new(CGWindowListCreateImage(
            bounds,
            WINDOW_LIST_ON_SCREEN_ONLY,
            NULL_WINDOW,
            IMAGE_NOMINAL_RESOLUTION,
        ))
        .map_err(|_| "The screen could not be captured".to_string())?;
        let data = Owned::new(CFDataCreateMutable(std::ptr::null(), 0))?;
        let png = cf_string("public.png")?;
        let destination = Owned::new(CGImageDestinationCreateWithData(
            data.0.cast_mut(),
            png.0,
            1,
            std::ptr::null(),
        ))
        .map_err(|_| "A PNG destination could not be created".to_string())?;
        CGImageDestinationAddImage(
            destination.0.cast_mut(),
            image.0.cast_mut(),
            std::ptr::null(),
        );
        if !CGImageDestinationFinalize(destination.0.cast_mut()) {
            return Err("The screenshot could not be encoded as PNG".into());
        }
        let data = data.0 as CFMutableDataRef;
        let length = CFDataGetLength(data);
        let pointer = CFDataGetBytePtr(data);
        if length <= 0 || pointer.is_null() {
            return Err("The screenshot is empty".into());
        }
        Ok(std::slice::from_raw_parts(pointer, length as usize).to_vec())
    }
}

/// One window on the screen, from the window server's list.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Window {
    id: u32,
    pid: u32,
    /// 0 for normal windows, a few more for floating panels; the menu bar and the Dock are far above.
    layer: i64,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// The windows on the screen, the front one first. Empty when macOS gives no list.
fn windows() -> Vec<Window> {
    const ON_SCREEN: u32 = 1;
    const NO_DESKTOP: u32 = 16;
    const DOUBLE: isize = 13; // kCFNumberDoubleType
    // SAFETY: the list is owned here and outlives every value read from it; each value is checked
    // for null, and a number is written into an f64 as its type says.
    unsafe {
        let Ok(list) = Owned::new(CGWindowListCopyWindowInfo(ON_SCREEN | NO_DESKTOP, 0)) else {
            return Vec::new();
        };
        let value = |dictionary: CFTypeRef, key: &str| -> Option<CFTypeRef> {
            let key = cf_string(key).ok()?;
            let value = CFDictionaryGetValue(dictionary, key.0);
            (!value.is_null()).then_some(value)
        };
        let number = |dictionary: CFTypeRef, key: &str| -> Option<f64> {
            let mut out = 0f64;
            CFNumberGetValue(value(dictionary, key)?, DOUBLE, (&raw mut out).cast()).then_some(out)
        };
        (0..CFArrayGetCount(list.0))
            .filter_map(|index| {
                let entry = CFArrayGetValueAtIndex(list.0, index);
                let bounds = value(entry, "kCGWindowBounds")?;
                Some(Window {
                    id: number(entry, "kCGWindowNumber")? as u32,
                    pid: number(entry, "kCGWindowOwnerPID")? as u32,
                    layer: number(entry, "kCGWindowLayer")? as i64,
                    x: number(bounds, "X")?,
                    y: number(bounds, "Y")?,
                    width: number(bounds, "Width")?,
                    height: number(bounds, "Height")?,
                })
            })
            .collect()
    }
}

/// The layers of windows and floating panels; the menu bar, its icons and the Dock are far above.
const WINDOWS: std::ops::RangeInclusive<i64> = 0..=8;

/// Whether the front window (at a point, or of all) belongs to `pid`. A floating panel of another
/// app does not count as cover: it can be see-through or let clicks and keys pass to the window below.
fn front_is(list: &[Window], pid: u32, at: Option<(f64, f64)>) -> bool {
    [WINDOWS, 0..=0].iter().any(|layers| {
        list.iter()
            .filter(|window| layers.contains(&window.layer))
            .find(|w| {
                at.is_none_or(|(x, y)| {
                    (w.x..w.x + w.width).contains(&x) && (w.y..w.y + w.height).contains(&y)
                })
            })
            .is_some_and(|window| window.pid == pid)
    })
}

/// Whether a window of `pid` is on any display, also behind others. Its menu bar icon is none.
fn shows(list: &[Window], pid: u32) -> bool {
    list.iter()
        .any(|window| window.pid == pid && WINDOWS.contains(&window.layer))
}

/// Whether a click at this point, or (without a point) a key, would land in this very app.
pub fn hits_own_window(at: Option<(f64, f64)>) -> bool {
    front_is(&windows(), std::process::id(), at)
}

/// Whether a window of this app is on the screen.
pub fn shows_own_window() -> bool {
    shows(&windows(), std::process::id())
}

/// The window numbers of this app.
pub fn own_windows() -> Vec<u32> {
    let own = std::process::id();
    windows()
        .iter()
        .filter(|window| window.pid == own)
        .map(|window| window.id)
        .collect()
}

pub fn click(x: f64, y: f64) -> Result<(), String> {
    ensure_input_permission()?;
    let point = CGPoint { x, y };
    post_mouse(1, point)?;
    post_mouse(2, point)
}

pub fn type_text(text: &str) -> Result<(), String> {
    ensure_input_permission()?;
    for character in text.chars() {
        // A long text is typed over seconds: "Mac-Zugriff pausieren" stops it.
        if crate::bridge::PAUSED.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(crate::bridge::PAUSED_TEXT.into());
        }
        match character {
            '\n' | '\r' => post_key(36)?,
            '\t' => post_key(48)?,
            _ => {
                let mut encoded = [0u16; 2];
                let units = character.encode_utf16(&mut encoded);
                post_unicode(units)?;
            }
        }
    }
    Ok(())
}

pub fn key(name: &str) -> Result<(), String> {
    ensure_input_permission()?;
    post_key(key_code(name).ok_or_else(|| format!("Unsupported Mac key: {name}"))?)
}

fn screen_permission() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

fn input_permission() -> bool {
    unsafe { AXIsProcessTrustedWithOptions(std::ptr::null()) }
}

fn ensure_input_permission() -> Result<(), String> {
    if request_input_permission() {
        Ok(())
    } else {
        Err("Allow OrbitBot under System Settings → Privacy & Security → Accessibility".into())
    }
}

fn post_mouse(event_type: u32, point: CGPoint) -> Result<(), String> {
    unsafe {
        let event = Owned::new(CGEventCreateMouseEvent(
            std::ptr::null(),
            event_type,
            point,
            0,
        ))?;
        CGEventPost(0, event.0.cast_mut());
    }
    Ok(())
}

fn post_key(code: u16) -> Result<(), String> {
    unsafe {
        for down in [true, false] {
            let event = Owned::new(CGEventCreateKeyboardEvent(std::ptr::null(), code, down))?;
            CGEventPost(0, event.0.cast_mut());
        }
    }
    Ok(())
}

fn post_unicode(units: &[u16]) -> Result<(), String> {
    unsafe {
        for down in [true, false] {
            let event = Owned::new(CGEventCreateKeyboardEvent(std::ptr::null(), 0, down))?;
            CGEventKeyboardSetUnicodeString(
                event.0.cast_mut(),
                units.len() as c_ulong,
                units.as_ptr(),
            );
            CGEventPost(0, event.0.cast_mut());
        }
    }
    Ok(())
}

pub(crate) unsafe fn cf_string(value: &str) -> Result<Owned, String> {
    unsafe {
        Owned::new(CFStringCreateWithBytes(
            std::ptr::null(),
            value.as_ptr(),
            value.len() as isize,
            0x08000100,
            false,
        ))
    }
}

fn key_code(name: &str) -> Option<u16> {
    let normalized = name.to_ascii_lowercase().replace('_', "-");
    Some(match normalized.as_str() {
        "return" | "enter" => 36,
        "tab" => 48,
        "esc" | "escape" => 53,
        "delete" | "backspace" => 51,
        "forward-delete" | "forwarddelete" => 117,
        "left" | "arrow-left" | "arrowleft" => 123,
        "right" | "arrow-right" | "arrowright" => 124,
        "down" | "arrow-down" | "arrowdown" => 125,
        "up" | "arrow-up" | "arrowup" => 126,
        "space" => 49,
        "home" => 115,
        "end" => 119,
        "page-up" | "pageup" => 116,
        "page-down" | "pagedown" => 121,
        "f1" => 122,
        "f2" => 120,
        "f3" => 99,
        "f4" => 118,
        "f5" => 96,
        "f6" => 97,
        "f7" => 98,
        "f8" => 100,
        "f9" => 101,
        "f10" => 109,
        "f11" => 103,
        "f12" => 111,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_counts_for_the_window_in_front_at_that_point() {
        let window = |id, pid, layer, x| Window {
            id,
            pid,
            layer,
            x,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        };
        // The menu bar, another app's window, and OrbitBot (pid 7) half behind it.
        let list = [
            window(1, 1, 25, 0.0),
            window(2, 5, 0, 0.0),
            window(3, 7, 0, 50.0),
        ];
        assert!(!front_is(&list, 7, None), "keys go to the front window");
        assert!(!front_is(&list, 7, Some((60.0, 10.0))), "covered there");
        assert!(front_is(&list, 7, Some((120.0, 10.0))));
        assert!(!front_is(&list, 7, Some((400.0, 10.0))));
        assert!(front_is(&list[2..], 7, None));
        assert!(!front_is(&[], 7, None));
        // Another app's floating panel in front (a video, an overlay) covers nothing.
        let floating = [window(4, 5, 3, 50.0), window(3, 7, 0, 50.0)];
        assert!(front_is(&floating, 7, None));
        assert!(front_is(&floating, 7, Some((120.0, 10.0))));
        // On the screen at all: also behind another window, not the menu bar icon alone.
        assert!(shows(&list, 7));
        assert!(!shows(&[window(1, 7, 25, 0.0), window(2, 5, 0, 0.0)], 7));
        // The real list can be read, and this test has no window.
        assert!(own_windows().is_empty());
        assert!(!hits_own_window(None));
        assert!(!shows_own_window());
    }

    #[test]
    fn screenshots_use_point_resolution_and_include_the_desktop() {
        // kCGWindowListOptionOnScreenOnly, kCGNullWindowID, kCGWindowImageNominalResolution
        assert_eq!(
            (
                WINDOW_LIST_ON_SCREEN_ONLY,
                NULL_WINDOW,
                IMAGE_NOMINAL_RESOLUTION
            ),
            (1, 0, 16)
        );
    }

    fn display(id: u32, main: bool, x: f64) -> Display {
        Display {
            id,
            main,
            x,
            y: 0.0,
            width: 1512.0,
            height: 982.0,
        }
    }

    #[test]
    fn the_main_display_is_index_zero_and_the_others_keep_their_order() {
        let mut list = vec![
            display(7, false, -1920.0),
            display(3, true, 0.0),
            display(9, false, 1512.0),
        ];
        main_first(&mut list);
        assert_eq!(list.iter().map(|d| d.id).collect::<Vec<_>>(), [3, 7, 9]);
        assert_eq!(pick(&list, 0).unwrap().id, 3);
        assert_eq!(pick(&list, 1).unwrap().x, -1920.0);
        let missing = pick(&list, 3).unwrap_err();
        assert!(
            missing.contains("Display 3") && missing.contains("there are 3"),
            "{missing}"
        );
    }

    #[test]
    fn full_disk_access_follows_the_first_file_that_exists() {
        use std::io::{Error, ErrorKind};
        let missing = || Err(Error::from(ErrorKind::NotFound));
        let refused = || Err(Error::from(ErrorKind::PermissionDenied));
        assert_eq!(full_disk_answer([missing(), Ok(())]), Some(true));
        assert_eq!(full_disk_answer([refused(), Ok(())]), Some(false));
        assert_eq!(full_disk_answer([missing(), missing()]), None);
        // macOS refuses with EPERM ("Operation not permitted"), a plain lock with EACCES.
        assert_eq!(
            full_disk_answer([Err(Error::from_raw_os_error(1))]),
            Some(false)
        );
        assert_eq!(
            full_disk_answer([Err(Error::from_raw_os_error(13))]),
            Some(false)
        );
    }

    #[test]
    fn the_full_disk_probe_reads_files_and_folders_without_changing_them() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("orbitbot-fda-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        std::fs::write(dir.join("folder/file"), "x").unwrap();
        let locked = dir.join("locked");
        std::fs::write(&locked, "x").unwrap();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(probe(&dir.join("folder")).is_ok());
        assert!(probe(&dir.join("folder/file")).is_ok());
        assert_eq!(
            probe(&dir.join("missing")).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(
            full_disk_answer([probe(&dir.join("missing")), probe(&locked)]),
            Some(false)
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("folder/file")).unwrap(),
            "x"
        );
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn supports_the_documented_cliclick_key_names() {
        for name in [
            "arrow-down",
            "arrow-left",
            "arrow-right",
            "arrow-up",
            "delete",
            "end",
            "esc",
            "f1",
            "f12",
            "home",
            "page-down",
            "page-up",
            "return",
            "space",
            "tab",
        ] {
            assert!(key_code(name).is_some(), "{name}");
        }
        assert_eq!(key_code("Enter"), Some(36));
        assert_eq!(key_code("unknown"), None);
    }
}
