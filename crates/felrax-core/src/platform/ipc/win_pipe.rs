//! Windows named pipe framing for IPC transport.

use std::io::{self, Read, Write};
use std::ptr;
use std::thread;
use web_time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_BROKEN_PIPE, ERROR_IO_PENDING,
    ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE, GetLastError,
    HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FlushFileBuffers, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
    ReadFile, WriteFile,
};
use windows_sys::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{CreateEventW, GetCurrentProcess, ResetEvent};

struct Handle(HANDLE);

unsafe impl Send for Handle {}

impl Handle {
    fn duplicate(&self) -> io::Result<Handle> {
        let mut dup: HANDLE = ptr::null_mut();
        let ok = unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                self.0,
                GetCurrentProcess(),
                &mut dup,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(Handle(dup))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

pub struct PipeReader {
    handle: Handle,
    event: Handle,
}

pub struct PipeWriter {
    handle: Handle,
    event: Handle,
}

fn create_event() -> io::Result<Handle> {
    let h = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
    if h.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(Handle(h))
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn split(handle: Handle) -> io::Result<(PipeReader, PipeWriter)> {
    let dup = handle.duplicate()?;
    Ok((
        PipeReader {
            handle,
            event: create_event()?,
        },
        PipeWriter {
            handle: dup,
            event: create_event()?,
        },
    ))
}

impl Read for PipeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        unsafe {
            ResetEvent(self.event.0);
        }

        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = self.event.0;

        let mut n: u32 = 0;
        let ok = unsafe {
            ReadFile(
                self.handle.0,
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut n,
                &mut ov,
            )
        };

        if ok != 0 {
            return Ok(n as usize);
        }

        match unsafe { GetLastError() } {
            ERROR_IO_PENDING => {
                if unsafe { GetOverlappedResult(self.handle.0, &ov, &mut n, 1) } != 0 {
                    Ok(n as usize)
                } else {
                    let error = unsafe { GetLastError() };
                    if error == ERROR_BROKEN_PIPE || error == ERROR_PIPE_NOT_CONNECTED {
                        Ok(0)
                    } else {
                        Err(io::Error::from_raw_os_error(error as i32))
                    }
                }
            }
            ERROR_BROKEN_PIPE => Ok(0),
            err => Err(io::Error::from_raw_os_error(err as i32)),
        }
    }
}

impl Write for PipeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        unsafe {
            ResetEvent(self.event.0);
        }

        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = self.event.0;

        let mut n: u32 = 0;
        let ok = unsafe {
            WriteFile(
                self.handle.0,
                buf.as_ptr(),
                buf.len() as u32,
                &mut n,
                &mut ov,
            )
        };

        if ok != 0 {
            return Ok(n as usize);
        }

        match unsafe { GetLastError() } {
            ERROR_IO_PENDING => {
                if unsafe { GetOverlappedResult(self.handle.0, &ov, &mut n, 1) } != 0 {
                    Ok(n as usize)
                } else {
                    Err(io::Error::last_os_error())
                }
            }
            err => Err(io::Error::from_raw_os_error(err as i32)),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        if unsafe { FlushFileBuffers(self.handle.0) } != 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

pub fn connect_client(name: &str, timeout: Duration) -> io::Result<(PipeReader, PipeWriter)> {
    let wide = to_wide(name);
    let start = Instant::now();

    let handle = loop {
        let h = unsafe {
            CreateFileW(
                wide.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                ptr::null_mut(),
            )
        };
        if h != INVALID_HANDLE_VALUE {
            break Handle(h);
        }
        if start.elapsed() >= timeout {
            return Err(io::Error::last_os_error());
        }
        thread::sleep(Duration::from_millis(50));
    };

    split(handle)
}

pub struct PipeServer {
    name: Vec<u16>,
}

impl PipeServer {
    pub fn new(name: &str) -> Self {
        Self {
            name: to_wide(name),
        }
    }

    pub fn accept(&self) -> io::Result<(PipeReader, PipeWriter)> {
        let h = unsafe {
            CreateNamedPipeW(
                self.name.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                PIPE_UNLIMITED_INSTANCES,
                4096,
                4096,
                0,
                ptr::null(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }

        let handle = Handle(h);
        let event = create_event()?;
        unsafe {
            ResetEvent(event.0);
        }

        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.hEvent = event.0;

        let ok = unsafe { ConnectNamedPipe(handle.0, &mut ov) };
        if ok == 0 {
            match unsafe { GetLastError() } {
                ERROR_IO_PENDING => {
                    let mut dummy: u32 = 0;
                    if unsafe { GetOverlappedResult(handle.0, &ov, &mut dummy, 1) } == 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                ERROR_PIPE_CONNECTED => {}
                err => return Err(io::Error::from_raw_os_error(err as i32)),
            }
        }

        split(handle)
    }
}
