//! Login keys the user pasted (ADR 35), kept in the macOS keychain. Not in a file: every command an
//! Orbi runs on this Mac could read that one. A keychain item opens silently only for the app that
//! made it, everybody else needs the user's password.

use std::ffi::{c_char, c_void};
use std::ptr::{null, null_mut};
use std::sync::Mutex;

/// Where the app remembers a login key that it cannot read from the server; tests have their own.
pub trait Keys: Send + Sync {
    fn read(&self, account: &str) -> Option<String>;
    fn write(&self, account: &str, key: &str) -> Result<(), String>;
}

/// The user's own keychain.
pub struct Keychain;

/// Also in `OWN_FILES` of the server's `approvals::own`: no Orbi reads it through `mac run`.
const SERVICE: &str = "dev.orbitbot.Orbit.login";

const NOT_FOUND: i32 = -25300;

type Ref = *mut c_void;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecKeychainSetUserInteractionAllowed(allowed: u8) -> i32;
    fn SecKeychainFindGenericPassword(
        keychain: Ref,
        service_length: u32,
        service: *const c_char,
        account_length: u32,
        account: *const c_char,
        length: *mut u32,
        data: *mut *mut c_void,
        item: *mut Ref,
    ) -> i32;
    fn SecKeychainAddGenericPassword(
        keychain: Ref,
        service_length: u32,
        service: *const c_char,
        account_length: u32,
        account: *const c_char,
        length: u32,
        data: *const c_void,
        item: *mut Ref,
    ) -> i32;
    fn SecKeychainItemDelete(item: Ref) -> i32;
    fn SecKeychainItemFreeContent(attributes: *const c_void, data: *mut c_void) -> i32;
}

/// Runs `work` without any window of macOS: a locked keychain, or an item an earlier version of the
/// app made, is simply not there, and the page of the server asks for the key.
fn silently<T>(work: impl FnOnce() -> T) -> T {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    unsafe { SecKeychainSetUserInteractionAllowed(0) };
    let result = work();
    unsafe { SecKeychainSetUserInteractionAllowed(1) };
    result
}

fn read(keychain: Ref, account: &str) -> Option<String> {
    let (mut length, mut data) = (0u32, null_mut());
    let status = unsafe {
        SecKeychainFindGenericPassword(
            keychain,
            SERVICE.len() as u32,
            SERVICE.as_ptr().cast(),
            account.len() as u32,
            account.as_ptr().cast(),
            &mut length,
            &mut data,
            null_mut(),
        )
    };
    if status != 0 || data.is_null() {
        return None;
    }
    // SAFETY: macOS returned `length` bytes at `data`; they are copied before they are freed.
    let bytes = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), length as usize) }.to_vec();
    unsafe { SecKeychainItemFreeContent(null(), data) };
    String::from_utf8(bytes).ok()
}

/// Replaces the item instead of changing it: one that an earlier version of the app made would not
/// let this one in.
fn write(keychain: Ref, account: &str, key: &str) -> Result<(), String> {
    let mut item = null_mut();
    let found = unsafe {
        SecKeychainFindGenericPassword(
            keychain,
            SERVICE.len() as u32,
            SERVICE.as_ptr().cast(),
            account.len() as u32,
            account.as_ptr().cast(),
            null_mut(),
            null_mut(),
            &mut item,
        )
    };
    let removed = match found {
        0 => {
            let removed = unsafe { SecKeychainItemDelete(item) };
            drop(unsafe { crate::native::Owned::new(item) });
            removed
        }
        NOT_FOUND => 0,
        error => error,
    };
    let status = match removed {
        0 => unsafe {
            SecKeychainAddGenericPassword(
                keychain,
                SERVICE.len() as u32,
                SERVICE.as_ptr().cast(),
                account.len() as u32,
                account.as_ptr().cast(),
                key.len() as u32,
                key.as_ptr().cast(),
                null_mut(),
            )
        },
        error => error,
    };
    match status {
        0 => Ok(()),
        error => Err(format!("The keychain refused the login key ({error})")),
    }
}

/// Deletes every login key the app keeps, for "Remove OrbitBot". `keychain`: null means the
/// user's own.
fn clear(keychain: Ref) -> Result<(), String> {
    loop {
        let mut item = null_mut();
        // No account: any of them.
        let found = unsafe {
            SecKeychainFindGenericPassword(
                keychain,
                SERVICE.len() as u32,
                SERVICE.as_ptr().cast(),
                0,
                null(),
                null_mut(),
                null_mut(),
                &mut item,
            )
        };
        let status = match found {
            0 => {
                let removed = unsafe { SecKeychainItemDelete(item) };
                drop(unsafe { crate::native::Owned::new(item) });
                removed
            }
            NOT_FOUND => return Ok(()),
            error => error,
        };
        if status != 0 {
            return Err(format!("The keychain kept a login key ({status})"));
        }
    }
}

pub fn forget_all() -> Result<(), String> {
    silently(|| clear(null_mut()))
}

impl Keys for Keychain {
    fn read(&self, account: &str) -> Option<String> {
        silently(|| read(null_mut(), account))
    }

    fn write(&self, account: &str, key: &str) -> Result<(), String> {
        silently(|| write(null_mut(), account, key))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        fn SecKeychainCreate(
            path: *const c_char,
            password_length: u32,
            password: *const c_char,
            prompt: u8,
            access: *const c_void,
            keychain: *mut Ref,
        ) -> i32;
        fn SecKeychainDelete(keychain: Ref) -> i32;
    }

    /// Against a keychain of its own in a temporary folder, never the one of the user.
    #[test]
    fn a_key_is_kept_per_server_and_replaced() {
        let path = std::env::temp_dir().join(format!("orbitbot-{}.keychain", std::process::id()));
        let file = CString::new(path.to_str().unwrap()).unwrap();
        silently(|| {
            let mut keychain = null_mut();
            let made = unsafe {
                SecKeychainCreate(file.as_ptr(), 4, c"test".as_ptr(), 0, null(), &mut keychain)
            };
            assert_eq!(made, 0);
            assert_eq!(read(keychain, "root@a:22/7420"), None);
            write(keychain, "root@a:22/7420", "one").unwrap();
            write(keychain, "root@a:22/7421", "two").unwrap();
            write(keychain, "root@a:22/7420", "three").unwrap();
            assert_eq!(read(keychain, "root@a:22/7420").as_deref(), Some("three"));
            assert_eq!(read(keychain, "root@a:22/7421").as_deref(), Some("two"));
            clear(keychain).unwrap();
            assert_eq!(read(keychain, "root@a:22/7420"), None);
            assert_eq!(read(keychain, "root@a:22/7421"), None);
            clear(keychain).unwrap();
            if std::env::var_os("KEEP_KEYCHAIN").is_none() {
                assert_eq!(unsafe { SecKeychainDelete(keychain) }, 0);
                assert!(!path.exists());
            }
            drop(unsafe { crate::native::Owned::new(keychain) });
        });
    }
}
