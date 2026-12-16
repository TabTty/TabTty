//! Configured, exclusive Windows COM handles and cancellable overlapped transfers.
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::mem::{size_of, zeroed};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle};
use std::ptr;
use std::sync::Mutex;

type Handle = *mut c_void;
const PENDING: u32 = 997;
const ABORTED: u32 = 995;
const INVALID: u32 = 87;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Dcb {
    length: u32,
    baud: u32,
    flags: u32,
    reserved: u16,
    xon_limit: u16,
    xoff_limit: u16,
    data: u8,
    parity: u8,
    stop: u8,
    xon: u8,
    xoff: u8,
    error: u8,
    eof: u8,
    event: u8,
    reserved1: u16,
}

#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: Handle,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLastError() -> u32;
    fn GetCommState(handle: Handle, state: *mut Dcb) -> i32;
    fn SetCommState(handle: Handle, state: *const Dcb) -> i32;
    fn SetCommTimeouts(handle: Handle, timeouts: *const u32) -> i32;
    fn GetCommTimeouts(handle: Handle, timeouts: *mut u32) -> i32;
    fn EscapeCommFunction(handle: Handle, command: u32) -> i32;
    fn ClearCommError(handle: Handle, errors: *mut u32, status: Handle) -> i32;
    fn CreateEventW(attributes: Handle, manual: i32, initial: i32, name: *const u16) -> Handle;
    fn ReadFile(
        handle: Handle,
        data: *mut u8,
        len: u32,
        done: *mut u32,
        op: *mut Overlapped,
    ) -> i32;
    fn WriteFile(
        handle: Handle,
        data: *const u8,
        len: u32,
        done: *mut u32,
        op: *mut Overlapped,
    ) -> i32;
    fn WaitForMultipleObjects(count: u32, events: *const Handle, all: i32, timeout: u32) -> u32;
    fn GetOverlappedResult(handle: Handle, op: *mut Overlapped, done: *mut u32, wait: i32) -> i32;
    fn CancelIoEx(handle: Handle, op: *mut Overlapped) -> i32;
}

#[no_mangle]
pub unsafe extern "C" fn tc_serial_open_with_stage(
    port: u32,
    baud: u32,
    data: u8,
    parity: u8,
    stops: u8,
    flow: u8,
    lines: u8,
    result: &mut Handle,
    configuring: &mut u32,
) -> u32 {
    *configuring = 0;
    if port == 0
        || baud == 0
        || !(5..=8).contains(&data)
        || parity > 4
        || !(1..=2).contains(&stops)
        || flow > 3
    {
        return INVALID;
    }
    let device = match OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .custom_flags(0x40000000)
        .open(format!(r"\\.\COM{}", port))
    {
        Ok(file) => file,
        Err(e) => return e.raw_os_error().unwrap_or(1) as u32,
    };
    let handle = device.as_raw_handle();
    *configuring = 1;
    let mut state = Dcb {
        length: size_of::<Dcb>() as u32,
        ..Dcb::default()
    };
    if GetCommState(handle, &mut state) == 0 {
        return GetLastError();
    }
    state.baud = baud;
    state.data = data;
    state.parity = parity;
    state.stop = if stops == 2 { 2 } else { 0 };
    state.flags = 1
        | if parity != 0 { 2 } else { 0 }
        | if flow == 1 {
            (1 << 2) | (2 << 12)
        } else if lines & 2 != 0 {
            1 << 12
        } else {
            0
        }
        | if flow == 2 {
            (1 << 3) | (2 << 4)
        } else if lines & 1 != 0 {
            1 << 4
        } else {
            0
        }
        | if flow == 3 { 3 << 8 } else { 0 };
    state.xon = 0x11;
    state.xoff = 0x13;
    if SetCommState(handle, &state) == 0 {
        return GetLastError();
    }
    let mut actual = state;
    if GetCommState(handle, &mut actual) == 0 {
        return GetLastError();
    }
    if (
        state.baud,
        state.data,
        state.parity,
        state.stop,
        state.flags,
    ) != (
        actual.baud,
        actual.data,
        actual.parity,
        actual.stop,
        actual.flags & 0x7fff,
    ) || (flow == 3 && (actual.xon, actual.xoff) != (state.xon, state.xoff))
    {
        return INVALID;
    }
    let timeouts = [u32::MAX, u32::MAX, 250, 1 + 11999 / baud, 5000];
    if SetCommTimeouts(handle, timeouts.as_ptr()) == 0 {
        return GetLastError();
    }
    let mut applied = [0; 5];
    if GetCommTimeouts(handle, applied.as_mut_ptr()) == 0 {
        return GetLastError();
    }
    if applied != timeouts {
        return INVALID;
    }
    *result = device.into_raw_handle();
    0
}

// One per open device. A worker can stall while pinning a buffer or creating
// the event. Serialize only the final permission check and WriteFile with
// revocation. Never hold this lock while waiting for overlapped completion.
#[derive(Default)]
pub struct WriteGate(Mutex<Port>);

#[derive(Default)]
struct Port {
    stopped: bool,
    breaking: bool,
    asserted: bool,
    clear_attempts: u8,
    issued: u32,
}

struct Issued<'a>(&'a WriteGate);
impl Drop for Issued<'_> {
    fn drop(&mut self) {
        self.0.0.lock().unwrap_or_else(|e| e.into_inner()).issued -= 1;
    }
}

#[no_mangle]
pub extern "C" fn tc_serial_break_gate(gate: &WriteGate, event: u32) -> i32 {
    let mut port = gate.0.lock().unwrap_or_else(|e| e.into_inner());
    match event {
        1 if port.stopped => return -2,
        1 if port.breaking => return -1,
        1 => port.breaking = true,
        2 => (),
        _ => return -1,
    }
    (port.issued == 0) as i32
}

// Request and completion events alternate around the injected driver.
// A failed clear never admits another write. Close can try twice before
// the adapter has to release the handle and surface the final error.
#[no_mangle]
pub extern "C" fn tc_serial_pulse(gate: &WriteGate, event: i32, value: i32) -> i32 {
    let mut port = gate.0.lock().unwrap_or_else(|e| e.into_inner());
    match event {
        1 if port.breaking && !port.stopped && port.issued == 0 && !port.asserted => 8,
        2 if port.breaking && !port.asserted => {
            port.asserted = value == 0;
            if port.asserted { 1000 } else { -1 }
        }
        3 if port.asserted && value >= 0 => (1000 - value).max(0),
        4 if port.asserted => 9,
        4 => { port.breaking = false; 0 }
        5 if port.asserted && value == 0 => {
            port.asserted = false;
            port.breaking = false;
            0
        }
        6 if port.stopped => if port.asserted && port.clear_attempts < 2 { 9 } else { 0 },
        7 if port.stopped && port.asserted && port.clear_attempts < 2 => {
            port.clear_attempts += 1;
            if value == 0 {
                port.asserted = false;
                0
            } else if port.clear_attempts < 2 { 9 } else { -1 }
        }
        _ => -1,
    }
}

#[no_mangle]
pub extern "C" fn tc_serial_line(flow: u8, dtr: i32, enabled: i32) -> u32 {
    match (flow, dtr, enabled) {
        (1, 0, _) | (2, 1, _) => 0,
        (0..=3, 0, 1) => 3,
        (0..=3, 0, 0) => 4,
        (0..=3, 1, 1) => 5,
        (0..=3, 1, 0) => 6,
        _ => 0,
    }
}

#[test]
fn modem_lines_are_owned_by_the_selected_handshake() {
    for (flow, values) in [
        (0, [3, 4, 5, 6]), (1, [0, 0, 5, 6]), (2, [3, 4, 0, 0]), (3, [3, 4, 5, 6]),
    ] {
        assert_eq!([tc_serial_line(flow, 0, 1), tc_serial_line(flow, 0, 0),
            tc_serial_line(flow, 1, 1), tc_serial_line(flow, 1, 0)], values);
    }
}

#[test]
fn break_waits_for_elapsed_time_and_closes_only_after_the_last_clear_result() {
    for retry in [0, 31] {
        let gate = WriteGate::default();
        assert_eq!(tc_serial_break_gate(&gate, 1), 1);
        let step = |event, value| tc_serial_pulse(&gate, event, value);
        assert_eq!(step(1, 0), 8);
        assert_eq!(step(2, 0), 1000);
        assert_eq!(step(3, 999), 1);
        assert_eq!(step(3, 1000), 0);
        assert_eq!(step(4, 0), 9);
        assert_eq!(step(5, 31), -1);
        assert_eq!(tc_serial_write_available(&gate), 0);
        tc_serial_write_gate_stop(&gate);
        assert_eq!(step(6, 0), 9);
        assert_eq!(step(7, 31), 9);
        assert_eq!(step(7, retry), if retry == 0 { 0 } else { -1 });
        assert_eq!(tc_serial_write_available(&gate), 0);
    }
}

#[test]
fn empty_com_reads_retry_and_line_errors_keep_the_confirmed_prefix() {
    let gate = unsafe { &*tc_serial_write_gate_create() };
    let read = |n, flags, status| {
        let mut confirmed = 0;
        let decision = tc_serial_read_result(gate, n, flags, status, &mut confirmed);
        (decision, confirmed)
    };
    assert_eq!(read(0, 0, 0), (-2, 0));
    assert_eq!(read(3, 16, 0), (-1, 3));
    assert_eq!(read(2, 6, 0), (4, 2));
    assert_eq!(tc_serial_write_available(gate), 0);
    assert_eq!(read(2, 0, 5), (2, 2));
    assert_eq!(read(0, 3, 0), (0, 0));
    assert_eq!(read(1, 12, 0), (1, 1));
    unsafe { tc_serial_write_gate_destroy(gate as *const _ as *mut _) };
}

// Nonnegative results match SerialReceiveFault. Data and a line failure can
// belong to the same completion. A timeout never means end-of-stream on COM.
#[no_mangle]
pub extern "C" fn tc_serial_read_fault(errors: u32) -> i32 {
    match (errors & 3 != 0, errors & 12 != 0) {
        (true, true) => 4,
        (true, false) => 0,
        (false, true) => 1,
        _ => -1,
    }
}

#[no_mangle]
pub extern "C" fn tc_serial_read_result(
    gate: &WriteGate, count: u32, errors: u32, status: u32, confirmed: &mut u32,
) -> i32 {
    *confirmed = count;
    let fault = if status != 0 { 2 } else { tc_serial_read_fault(errors) };
    if fault >= 0 {
        tc_serial_write_gate_stop(gate);
        return fault;
    }
    if count == 0 { -2 } else { -1 }
}

#[no_mangle]
pub extern "C" fn tc_serial_write_available(gate: &WriteGate) -> i32 {
    let port = gate.0.lock().unwrap_or_else(|e| e.into_inner());
    (!port.stopped && !port.breaking) as i32
}

#[no_mangle]
pub extern "C" fn tc_serial_write_gate_create() -> *mut WriteGate {
    Box::into_raw(Box::new(WriteGate::default()))
}

#[no_mangle]
pub extern "C" fn tc_serial_write_gate_stop(gate: &WriteGate) {
    gate.0.lock().unwrap_or_else(|e| e.into_inner()).stopped = true;
}

#[no_mangle]
pub unsafe extern "C" fn tc_serial_write_gate_destroy(gate: *mut WriteGate) {
    drop(Box::from_raw(gate));
}

#[no_mangle]
pub unsafe extern "C" fn tc_serial_transfer_checked(
    gate: &WriteGate,
    device: Handle,
    data: *mut u8,
    len: u32,
    write: i32,
    cancel: Handle,
    closed: Handle,
    stop: Handle,
    revoked: Handle,
    request_cancelled: Handle,
    count: &mut u32,
    disposition: &mut i32,
    status_error: &mut u32,
    issued: &mut u32,
) -> u32 {
    *issued = 0;
    *count = 0;
    *disposition = -1;
    *status_error = 0;
    let event = CreateEventW(ptr::null_mut(), 1, 0, ptr::null());
    if event.is_null() {
        return GetLastError();
    }
    let _owned_event = File::from_raw_handle(event);
    // A soft stop only prevents issuance. Once submitted, the driver must
    // report completion before the caller can choose a safe stopping point.
    let events = [event, cancel, closed];
    let mut admission = if write != 0 {
        let port = gate.0.lock().unwrap_or_else(|e| e.into_inner());
        if port.stopped {
            return ABORTED;
        }
        if port.breaking {
            *disposition = -3;
            return ABORTED;
        }
        Some(port)
    } else {
        None
    };
    // Observe the original cancellation events, even if linked callbacks
    // have not run yet. Win32 wait sets must not contain duplicate handles.
    let mut checks = [cancel, closed, stop, revoked, request_cancelled];
    let mut check_count = 2;
    if write != 0 {
        for handle in [stop, revoked, request_cancelled] {
            if !checks[..check_count].contains(&handle) {
                checks[check_count] = handle;
                check_count += 1;
            }
        }
    }
    match WaitForMultipleObjects(check_count as u32, checks.as_ptr(), 0, 0) {
        258 => (),
        u32::MAX => return GetLastError(),
        _ => return ABORTED,
    }
    let mut op: Overlapped = zeroed();
    op.event = event;
    // An interrupted operation after this point may have reached the driver.
    let _issued = admission.as_mut().map(|port| {
        port.issued += 1;
        Issued(gate)
    });
    *issued = 1;
    let started = if write != 0 {
        WriteFile(device, data, len, ptr::null_mut(), &mut op)
    } else {
        ReadFile(device, data, len, ptr::null_mut(), &mut op)
    };
    let error = if started == 0 { GetLastError() } else { 0 };
    drop(admission);
    if started == 0 {
        if error != PENDING {
            if write == 0 && error != ABORTED { tc_serial_write_gate_stop(gate); }
            return error;
        }
        if WaitForMultipleObjects(3, events.as_ptr(), 0, u32::MAX) != 0 {
            CancelIoEx(device, &mut op);
        }
    }
    // Wait through cancellation before releasing the event, buffer or operation.
    if GetOverlappedResult(device, &mut op, count, 1) == 0 {
        let error = GetLastError();
        if write == 0 && error != ABORTED { tc_serial_write_gate_stop(gate); }
        return error;
    }
    if write == 0 {
        let mut errors = 0;
        if ClearCommError(device, &mut errors, ptr::null_mut()) == 0 {
            *status_error = GetLastError();
        }
        *disposition = tc_serial_read_result(gate, *count, errors, *status_error, count);
    }
    0
}

#[no_mangle]
pub unsafe extern "C" fn tc_serial_control(device: Handle, command: u32) -> u32 {
    if !matches!(command, 3..=6 | 8..=9) {
        return INVALID;
    }
    if EscapeCommFunction(device, command) == 0 {
        GetLastError()
    } else {
        0
    }
}
