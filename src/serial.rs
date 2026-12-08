use std::fs::File;
use std::io;

#[cfg(windows)]
mod win32 {
    use super::*;
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::{AsRawHandle, RawHandle};

    #[repr(C)]
    struct Dcb {
        length: u32,
        baud_rate: u32,
        flags: u32,
        reserved: u16,
        xon_limit: u16,
        xoff_limit: u16,
        byte_size: u8,
        parity: u8,
        stop_bits: u8,
        chars: [i8; 5],
        reserved1: u16,
    }

    #[repr(C)]
    struct Timeouts {
        read_interval: u32,
        read_multiplier: u32,
        read_constant: u32,
        write_multiplier: u32,
        write_constant: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCommState(handle: RawHandle, dcb: *mut Dcb) -> i32;
        fn SetCommState(handle: RawHandle, dcb: *const Dcb) -> i32;
        fn SetCommTimeouts(handle: RawHandle, timeouts: *const Timeouts) -> i32;
        fn PurgeComm(handle: RawHandle, flags: u32) -> i32;
    }

    pub fn open(port: &str, baud_rate: u32) -> io::Result<File> {
        let port = port.to_ascii_uppercase();
        let number = port.strip_prefix("COM").and_then(|v| v.parse::<u16>().ok());
        if !number.is_some_and(|n| n != 0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected COM port",
            ));
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(format!(r"\\.\{port}"))?;
        let handle = file.as_raw_handle();
        // The Win32 DCB contains only integer fields and is valid when zeroed.
        let mut dcb: Dcb = unsafe { std::mem::zeroed() };
        dcb.length = std::mem::size_of::<Dcb>() as u32;
        if unsafe { GetCommState(handle, &mut dcb) } == 0 {
            return Err(io::Error::last_os_error());
        }
        dcb.baud_rate = baud_rate;
        dcb.flags = 1; // fBinary only. DTR, RTS and software flow control disabled.
        dcb.byte_size = 8;
        dcb.parity = 0;
        dcb.stop_bits = 0; // ONESTOPBIT
        let timeouts = Timeouts {
            read_interval: u32::MAX,
            read_multiplier: u32::MAX,
            read_constant: 50,
            write_multiplier: 0,
            write_constant: 0,
        };
        // Open with write access for the communications API; the attitude
        // bridge never sends serial data, but the console bridge does.
        if unsafe { SetCommState(handle, &dcb) } == 0
            || unsafe { SetCommTimeouts(handle, &timeouts) } == 0
            || unsafe { PurgeComm(handle, 8) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(file)
    }
}

#[cfg(windows)]
pub use win32::open;

#[cfg(not(windows))]
pub fn open(_: &str, _: u32) -> io::Result<File> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "a Windows COM port is required",
    ))
}
