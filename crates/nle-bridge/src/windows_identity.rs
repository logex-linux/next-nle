//! Authenticate both named-pipe peers by Windows user SID before sending project data.
use std::io;
use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    Security::{EqualSid, GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER},
    System::{
        Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId},
        Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
        },
    },
};
struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
fn token_user(process: HANDLE) -> io::Result<Vec<usize>> {
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = Handle(token);
        let mut len = 0;
        GetTokenInformation(token.0, TokenUser, std::ptr::null_mut(), 0, &mut len);
        if len == 0 || len > 65536 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "invalid peer token size",
            ));
        }
        let mut buffer = vec![0usize; (len as usize).div_ceil(std::mem::size_of::<usize>())];
        if GetTokenInformation(
            token.0,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            len,
            &mut len,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(buffer)
    }
}
fn verify_pid(pid: u32) -> io::Result<()> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        let process = Handle(process);
        let peer = token_user(process.0)?;
        let own = token_user(GetCurrentProcess())?;
        let peer = &*(peer.as_ptr().cast::<TOKEN_USER>());
        let own = &*(own.as_ptr().cast::<TOKEN_USER>());
        if EqualSid(peer.User.Sid, own.User.Sid) == 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "named-pipe peer belongs to another user",
            ));
        }
        Ok(())
    }
}
pub fn verify_server(pipe: &impl AsRawHandle) -> io::Result<()> {
    let mut pid = 0;
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle().cast(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    verify_pid(pid)
}
pub fn verify_client(pipe: &impl AsRawHandle) -> io::Result<()> {
    let mut pid = 0;
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle().cast(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    verify_pid(pid)
}
