//! One nonblocking TCP connection per terminal session. Windows signals the
//! caller's event for readiness so idle sessions need no polling threads.
use std::ffi::c_void;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::windows::io::{AsRawSocket, FromRawSocket};
use std::{ptr, slice};

#[cfg(test)]
mod contracts {
    use super::*;

    #[test]
    fn blocked_io_only_resumes_for_matching_readiness_or_close() {
        assert_eq!(tc_tcp_resume(WOULD_BLOCK, WRITE, 0, 0, 0), -1);
        assert_eq!(tc_tcp_resume(WOULD_BLOCK, READ, 1, 0, 0), -1);
        assert_eq!(tc_tcp_resume(WOULD_BLOCK, WRITE, 1, 0, 0), 0);
        assert_eq!(tc_tcp_resume(WOULD_BLOCK, CLOSE, 0, 0, 0), 0);
        assert_eq!(tc_tcp_resume(WOULD_BLOCK, READ, 0, 1, 0), -2);
        assert_eq!(tc_tcp_resume(WOULD_BLOCK, WRITE, 1, 0, 1), -3);
        assert_eq!(tc_tcp_resume(10054, READ, 0, 0, 0), 10054);
    }

    #[test]
    fn a_refused_address_advances_once_and_cancelled_readiness_cannot_reopen() {
        // The resolver supplied ::1 followed by 127.0.0.1.
        assert_eq!(tc_tcp_candidate(2, -1, 0, 0), 0);
        assert_eq!(tc_tcp_candidate(2, 0, WOULD_BLOCK, 0), -1);
        assert_eq!(tc_tcp_candidate(2, 0, 10061, 0), 1);
        assert_eq!(tc_tcp_candidate(2, 1, 0, 0), -2);
        assert_eq!(tc_tcp_candidate(2, 1, 0, 1), -3);
        assert_eq!(tc_tcp_candidate(2, 0, 10061, 1), -3);
        assert_eq!(tc_tcp_candidate(2, 1, 10061, 0), -4);
    }
}

const READ: i32 = 1;
const WRITE: i32 = 2;
const CONNECT: i32 = 16;
const CLOSE: i32 = 32;
const WOULD_BLOCK: i32 = 10035;
const INVALID: i32 = 10022;

// -1 remains asleep, -2 is cancelled, -3 is already disposed. A close
// indication can still leave a final readable prefix in the socket.
#[no_mangle]
pub extern "C" fn tc_tcp_resume(
    status: i32,
    bits: i32,
    writing: i32,
    cancelled: i32,
    closed: i32,
) -> i32 {
    if cancelled != 0 {
        return -2;
    }
    if closed != 0 {
        return -3;
    }
    if status != WOULD_BLOCK {
        return status;
    }
    let interest = if writing != 0 { WRITE } else { READ };
    if bits & (interest | CLOSE) != 0 { 0 } else { -1 }
}

// A nonnegative result identifies the next address in resolver order.
// -1 waits on this socket, -2 adopts it, -3 cancels, -4 exhausts the list.
#[no_mangle]
pub extern "C" fn tc_tcp_candidate(count: i32, current: i32, status: i32, cancelled: i32) -> i32 {
    if cancelled != 0 {
        return -3;
    }
    if current >= 0 {
        match status {
            WOULD_BLOCK => return -1,
            0 => return -2,
            _ => {}
        }
    }
    if current >= -1 && current.saturating_add(1) < count {
        current + 1
    } else {
        -4
    }
}

#[repr(C)]
struct NetworkEvents {
    bits: i32,
    errors: [i32; 10],
}

#[link(name = "Ws2_32")]
extern "system" {
    fn WSAStartup(version: u16, data: *mut c_void) -> i32;
    fn WSACleanup() -> i32;
    fn WSASocketW(
        family: i32,
        kind: i32,
        protocol: i32,
        info: *mut c_void,
        group: u32,
        flags: u32,
    ) -> usize;
    fn WSAGetLastError() -> i32;
    fn WSAEventSelect(socket: usize, event: isize, events: i32) -> i32;
    fn WSAEnumNetworkEvents(socket: usize, event: isize, events: *mut NetworkEvents) -> i32;
    fn connect(socket: usize, address: *const c_void, length: i32) -> i32;
}

struct Winsock;
impl Drop for Winsock {
    fn drop(&mut self) {
        unsafe {
            WSACleanup();
        }
    }
}

pub struct Connection {
    stream: TcpStream,
    // Keep Winsock initialized until after the socket's destructor.
    _winsock: Winsock,
}

fn code(error: io::Error) -> i32 {
    error.raw_os_error().unwrap_or(INVALID)
}

#[no_mangle]
pub unsafe extern "C" fn tc_tcp_open(
    address: *const u8,
    length: i32,
    event: isize,
    output: &mut *mut Connection,
) -> i32 {
    *output = ptr::null_mut();
    if address.is_null() || event == 0 || !matches!(length, 16 | 28) {
        return INVALID;
    }
    let mut endpoint = [0u64; 4];
    ptr::copy_nonoverlapping(address, endpoint.as_mut_ptr().cast(), length as usize);
    let family = u16::from_ne_bytes([*address, *address.add(1)]) as i32;
    if !matches!((family, length), (2, 16) | (23, 28)) {
        return INVALID;
    }
    // WSADATA is 408 bytes on Windows x64.
    let mut startup = [0usize; 64];
    let status = WSAStartup(0x0202, startup.as_mut_ptr().cast());
    if status != 0 {
        return status;
    }
    let winsock = Winsock;
    let socket = WSASocketW(family, 1, 6, ptr::null_mut(), 0, 0x80); // NO_HANDLE_INHERIT
    if socket == usize::MAX {
        return WSAGetLastError();
    }
    let stream = TcpStream::from_raw_socket(socket as _);
    if let Err(error) = stream.set_nodelay(true) {
        return code(error);
    }
    if WSAEventSelect(socket, event, READ | WRITE | CONNECT | CLOSE) != 0 {
        return WSAGetLastError();
    }
    let status = if connect(socket, endpoint.as_ptr().cast(), length) == 0 {
        0
    } else {
        WSAGetLastError()
    };
    if status == 0 || status == WOULD_BLOCK {
        *output = Box::into_raw(Box::new(Connection {
            stream,
            _winsock: winsock,
        }));
    }
    status
}

#[no_mangle]
pub unsafe extern "C" fn tc_tcp_events(
    connection: &Connection,
    bits: &mut i32,
    connect_error: &mut i32,
) -> i32 {
    let mut events = NetworkEvents {
        bits: 0,
        errors: [0; 10],
    };
    if WSAEnumNetworkEvents(connection.stream.as_raw_socket() as usize, 0, &mut events) != 0 {
        return WSAGetLastError();
    }
    *bits = events.bits;
    *connect_error = if events.bits & CONNECT != 0 {
        events.errors[4]
    } else if events.bits & CLOSE != 0 {
        10054
    } else {
        WOULD_BLOCK
    };
    0
}

#[no_mangle]
pub unsafe extern "C" fn tc_tcp_read(
    connection: &Connection,
    buffer: *mut u8,
    len: i32,
    count: &mut i32,
) -> i32 {
    *count = 0;
    if len <= 0 || buffer.is_null() {
        return INVALID;
    }
    match (&connection.stream).read(slice::from_raw_parts_mut(buffer, len as usize)) {
        Ok(n) => {
            *count = n as i32;
            0
        }
        Err(error) => code(error),
    }
}

#[no_mangle]
pub unsafe extern "C" fn tc_tcp_write(
    connection: &Connection,
    buffer: *const u8,
    len: i32,
    count: &mut i32,
) -> i32 {
    *count = 0;
    if len <= 0 || buffer.is_null() {
        return INVALID;
    }
    match (&connection.stream).write(slice::from_raw_parts(buffer, len as usize)) {
        Ok(0) => 10054,
        Ok(n) => {
            *count = n as i32;
            0
        }
        Err(error) => code(error),
    }
}

#[no_mangle]
pub unsafe extern "C" fn tc_tcp_close(connection: *mut Connection) {
    if !connection.is_null() {
        drop(Box::from_raw(connection));
    }
}
