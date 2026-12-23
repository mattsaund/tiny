//! Asking GitHub by way of Windows itself.
//!
//! Windows has come with `curl` since April 2018. The ones before it have this,
//! `winhttp.dll`, and so does every one since. It is looked up when it is
//! needed, so tiny starts no slower for it.
//!
//! GitHub asks for TLS 1.2. Windows 7 and 8 can do it and have to be told to.
//! What a Windows 7 may be missing is the certificates that GitHub's own is
//! signed with, which come with its updates. Without them it does not trust the
//! answer, and all there is to do is to say so.

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use anyhow::{Result, anyhow};
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::{
    ERROR_WINHTTP_SECURE_FAILURE, INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2,
    WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
    WINHTTP_OPTION_SECURE_PROTOCOLS, WINHTTP_QUERY_LOCATION,
};
use windows_sys::Win32::System::Console::{GetConsoleTitleW, SetConsoleTitleW};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::core::{BOOL, PCWSTR};

use super::UNREACHABLE;

/// How long to wait for each part of an answer, in milliseconds.
const PATIENCE: i32 = 8000;

/// A session, a connection or a request, which WinHTTP keeps to itself.
type Handle = *mut c_void;

/// The functions of `winhttp.dll` that are called here, by the names it has
/// them under.
macro_rules! functions {
    ($($field:ident = $name:literal ($($takes:ty),*) -> $gives:ty;)*) => {
        struct WinHttp {
            $($field: unsafe extern "system" fn($($takes),*) -> $gives,)*
        }

        impl WinHttp {
            fn load() -> Option<Self> {
                let library = in_the_system_folder("winhttp.dll");
                // SAFETY: the name is one, with a zero at the end, and stays for
                // the call. The library stays for good.
                let library = unsafe { LoadLibraryW(library.as_ptr()) };
                if library.is_null() {
                    return None;
                }
                // SAFETY: each name is the one of a function that takes and
                // gives just this, on every Windows there is.
                unsafe {
                    Some(Self {
                        $($field: std::mem::transmute::<
                            unsafe extern "system" fn() -> isize,
                            unsafe extern "system" fn($($takes),*) -> $gives,
                        >(GetProcAddress(library, windows_sys::s!($name))?),)*
                    })
                }
            }
        }
    };
}

functions! {
    open = "WinHttpOpen"(PCWSTR, u32, PCWSTR, PCWSTR, u32) -> Handle;
    set_timeouts = "WinHttpSetTimeouts"(Handle, i32, i32, i32, i32) -> BOOL;
    set_option = "WinHttpSetOption"(Handle, u32, *const c_void, u32) -> BOOL;
    connect = "WinHttpConnect"(Handle, PCWSTR, u16, u32) -> Handle;
    open_request = "WinHttpOpenRequest"(
        Handle, PCWSTR, PCWSTR, PCWSTR, PCWSTR, *const PCWSTR, u32
    ) -> Handle;
    send_request = "WinHttpSendRequest"(
        Handle, PCWSTR, u32, *const c_void, u32, u32, usize
    ) -> BOOL;
    receive_response = "WinHttpReceiveResponse"(Handle, *mut c_void) -> BOOL;
    query_headers = "WinHttpQueryHeaders"(
        Handle, u32, PCWSTR, *mut c_void, *mut u32, *mut u32
    ) -> BOOL;
    close = "WinHttpCloseHandle"(Handle) -> BOOL;
}

/// A handle that is closed when it goes out of sight.
struct Opened<'a>(&'a WinHttp, Handle);

impl<'a> Opened<'a> {
    fn new(web: &'a WinHttp, handle: Handle) -> Option<Self> {
        (!handle.is_null()).then_some(Self(web, handle))
    }

    /// Turn one of its settings to `value`. One it does not have stays as it
    /// was.
    fn set(&self, option: u32, value: u32) {
        // SAFETY: the handle is open, and these settings are a number each.
        unsafe { (self.0.set_option)(self.1, option, (&raw const value).cast(), 4) };
    }
}

impl Drop for Opened<'_> {
    fn drop(&mut self) {
        // SAFETY: opened here, and closed nowhere else.
        unsafe { (self.0.close)(self.1) };
    }
}

/// Where the page at `address` sends whoever asks for it, if it sends them
/// anywhere.
pub(super) fn leads_to(address: &str) -> Result<Option<String>> {
    let unreachable = || anyhow!(UNREACHABLE);
    let (host, path) = address
        .strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .ok_or_else(unreachable)?;
    let (host, path) = (wide(host), wide(&format!("/{path}")));
    let web = WinHttp::load().ok_or_else(unreachable)?;

    // By way of the proxy Windows has been told about, if there is one, which
    // the ones before 8.1 have to be asked for in another way.
    let session = [
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
        WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
    ]
    .into_iter()
    .find_map(|proxy| {
        // SAFETY: both names have a zero at the end, and stay for the call.
        let session = unsafe { (web.open)(wide("tiny").as_ptr(), proxy, null(), null(), 0) };
        Opened::new(&web, session)
    })
    .ok_or_else(unreachable)?;
    session.set(
        WINHTTP_OPTION_SECURE_PROTOCOLS,
        WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2,
    );
    // The address is what is asked for, not what is there.
    session.set(
        WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_NEVER,
    );
    // SAFETY: the session is open. The names stay until the end of this.
    let connection = unsafe {
        (web.set_timeouts)(session.1, PATIENCE, PATIENCE, PATIENCE, PATIENCE);
        (web.connect)(session.1, host.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0)
    };
    let connection = Opened::new(&web, connection).ok_or_else(unreachable)?;
    // SAFETY: as above, and what is not there may be left out.
    let request = unsafe {
        (web.open_request)(
            connection.1,
            wide("HEAD").as_ptr(),
            path.as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        )
    };
    let request = Opened::new(&web, request).ok_or_else(unreachable)?;
    // SAFETY: the request is open, and has nothing to send along.
    let answered = unsafe {
        (web.send_request)(request.1, null(), 0, null(), 0, 0, 0) != 0
            && (web.receive_response)(request.1, null_mut()) != 0
    };
    if !answered {
        // SAFETY: always sound to ask.
        return Err(match unsafe { GetLastError() } {
            ERROR_WINHTTP_SECURE_FAILURE => {
                anyhow!("this Windows does not trust the certificate GitHub has")
            }
            _ => unreachable(),
        });
    }
    let mut to = [0u16; 2048];
    let mut bytes = size_of_val(&to) as u32;
    // SAFETY: there is as much room as it says, and it is told how much was
    // taken, in bytes and without the zero.
    let sent = unsafe {
        (web.query_headers)(
            request.1,
            WINHTTP_QUERY_LOCATION,
            null(),
            to.as_mut_ptr().cast(),
            &mut bytes,
            null_mut(),
        )
    };
    Ok((sent != 0).then(|| String::from_utf16_lossy(&to[..bytes as usize / 2])))
}

/// What the window is called, which it is called again once this goes out of sight.
/// The PowerShell of Windows 8 gives the window it runs in its own name, and leaves
/// it at that.
pub(super) struct Title(Vec<u16>);

impl Title {
    pub(super) fn keep() -> Self {
        let mut title = vec![0; 1024];
        // SAFETY: there is as much room as it says.
        let length = unsafe { GetConsoleTitleW(title.as_mut_ptr(), title.len() as u32) };
        title.truncate(length as usize);
        title.push(0);
        Self(title)
    }
}

impl Drop for Title {
    fn drop(&mut self) {
        if self.0.len() > 1 {
            // SAFETY: it has a zero at the end.
            unsafe { SetConsoleTitleW(self.0.as_ptr()) };
        }
    }
}

/// `text` as Windows takes it, with a zero at the end.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Where Windows keeps `library`. By the whole path, or one of that name beside
/// tiny would come first.
fn in_the_system_folder(library: &str) -> Vec<u16> {
    let mut folder = vec![0; 300];
    // SAFETY: there is as much room as it says.
    let length = unsafe { GetSystemDirectoryW(folder.as_mut_ptr(), folder.len() as u32) };
    folder.truncate(length as usize);
    folder.extend(wide(&format!("\\{library}")));
    folder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_has_all_of_it() {
        assert!(WinHttp::load().is_some());
    }

    #[test]
    fn what_is_not_there_is_an_error_and_no_address() {
        for address in ["https://tiny.invalid/", "http://github.com/", "github.com"] {
            let error = leads_to(address).expect_err(address);
            assert_eq!(error.to_string(), UNREACHABLE, "{address}");
        }
    }
}
