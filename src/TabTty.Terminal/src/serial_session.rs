//! Configured, exclusive Windows COM handles and cancellable overlapped transfers.
use std::ffi::c_void;
use std::fs::File;
use std::mem::{size_of, zeroed};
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
#[cfg(not(test))]
extern "system" {
    fn GetCommState(handle: Handle, state: *mut Dcb) -> i32;
    fn SetCommState(handle: Handle, state: *const Dcb) -> i32;
    fn SetCommTimeouts(handle: Handle, timeouts: *const u32) -> i32;
    fn GetCommTimeouts(handle: Handle, timeouts: *mut u32) -> i32;
}

#[cfg(test)]
use simulated_driver::*;

#[cfg(test)]
#[allow(non_snake_case)]
mod simulated_driver {
    use super::{Dcb, Handle, Overlapped};
    use std::cell::Cell;

    #[derive(Clone, Copy, Default)]
    pub(super) struct ReadCompletion {
        pub count: u32,
        pub errors: u32,
        pub status: u32,
    }

    thread_local! {
        static SETTINGS: Cell<Dcb> = Cell::new(Dcb::default());
        static TIMEOUTS: Cell<[u32; 5]> = const { Cell::new([0; 5]) };
        static READ: Cell<ReadCompletion> = Cell::new(ReadCompletion::default());
        static WRITE_COUNT: Cell<Option<u32>> = const { Cell::new(None) };
        static WRITE_WAIT: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
    }

    pub(super) fn settings() -> Dcb { SETTINGS.get() }
    pub(super) fn GetCommState(_: Handle, state: &mut Dcb) -> i32 {
        *state = settings();
        1
    }
    pub(super) fn SetCommState(_: Handle, state: &Dcb) -> i32 {
        SETTINGS.set(*state);
        1
    }
    pub(super) unsafe fn SetCommTimeouts(_: Handle, timeouts: *const u32) -> i32 {
        TIMEOUTS.set(*timeouts.cast::<[u32; 5]>());
        1
    }
    pub(super) unsafe fn GetCommTimeouts(_: Handle, timeouts: *mut u32) -> i32 {
        *timeouts.cast::<[u32; 5]>() = TIMEOUTS.get();
        1
    }

    pub(super) fn complete_read(completion: ReadCompletion) {
        READ.set(completion);
    }
    pub(super) fn ReadFile(_: Handle, _: *mut u8, _: u32, _: *mut u32, _: &mut Overlapped) -> i32 {
        1
    }
    pub(super) fn hold_write(until: impl FnOnce() + 'static) {
        WRITE_WAIT.set(Some(Box::new(until)));
    }
    pub(super) fn WriteFile(_: Handle, _: *const u8, len: u32, _: *mut u32, _: &mut Overlapped) -> i32 {
        WRITE_COUNT.set(Some(len));
        1
    }
    pub(super) fn GetOverlappedResult(_: Handle, _: &mut Overlapped, done: &mut u32, _: i32) -> i32 {
        *done = match WRITE_COUNT.take() {
            Some(count) => {
                if let Some(wait) = WRITE_WAIT.take() { wait(); }
                count
            }
            None => READ.get().count,
        };
        1
    }
    pub(super) unsafe fn ClearCommError(_: Handle, errors: &mut u32, _: Handle) -> i32 {
        extern "system" { fn SetLastError(error: u32); }
        let completion = READ.get();
        *errors = completion.errors;
        SetLastError(completion.status);
        i32::from(completion.status == 0)
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn GetLastError() -> u32;
    fn EscapeCommFunction(handle: Handle, command: u32) -> i32;
    #[cfg(not(test))]
    fn ClearCommError(handle: Handle, errors: *mut u32, status: Handle) -> i32;
    fn CreateEventW(attributes: Handle, manual: i32, initial: i32, name: *const u16) -> Handle;
    #[cfg(not(test))]
    fn ReadFile(
        handle: Handle,
        data: *mut u8,
        len: u32,
        done: *mut u32,
        op: *mut Overlapped,
    ) -> i32;
    #[cfg(not(test))]
    fn WriteFile(
        handle: Handle,
        data: *const u8,
        len: u32,
        done: *mut u32,
        op: *mut Overlapped,
    ) -> i32;
    fn WaitForMultipleObjects(count: u32, events: *const Handle, all: i32, timeout: u32) -> u32;
    #[cfg(not(test))]
    fn GetOverlappedResult(handle: Handle, op: *mut Overlapped, done: *mut u32, wait: i32) -> i32;
    fn CancelIoEx(handle: Handle, op: *mut Overlapped) -> i32;
}

enum Flow {
    None,
    RtsCts,
    DsrDtr,
    XonXoff,
}

#[derive(Clone, Copy)]
enum Line { Rts, Dtr }

impl Flow {
    fn from_mode(mode: u8) -> Option<Self> {
        match mode {
            0 => Some(Self::None),
            1 => Some(Self::RtsCts),
            2 => Some(Self::DsrDtr),
            3 => Some(Self::XonXoff),
            _ => None,
        }
    }

    fn owns(&self, line: Line) -> bool {
        matches!((self, line), (Self::RtsCts, Line::Rts) | (Self::DsrDtr, Line::Dtr))
    }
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
    let Some(flow) = Flow::from_mode(flow) else { return INVALID };
    if port == 0
        || baud == 0
        || !(5..=8).contains(&data)
        || parity > 4
        || !(1..=2).contains(&stops)
    {
        return INVALID;
    }
    #[cfg(test)]
    let device = File::open("NUL").unwrap();
    #[cfg(not(test))]
    use std::os::windows::fs::OpenOptionsExt;
    #[cfg(not(test))]
    let device = match std::fs::OpenOptions::new()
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
    let software = matches!(flow, Flow::XonXoff);
    state.flags = 1
        | if parity != 0 { 2 } else { 0 }
        | if flow.owns(Line::Rts) {
            (1 << 2) | (2 << 12)
        } else if lines & 2 != 0 {
            1 << 12
        } else {
            0
        }
        | if flow.owns(Line::Dtr) {
            (1 << 3) | (2 << 4)
        } else if lines & 1 != 0 {
            1 << 4
        } else {
            0
        }
        | if software { 3 << 8 } else { 0 };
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
    ) || (software && (actual.xon, actual.xoff) != (state.xon, state.xoff))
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
    pulse: Break,
    issued: u32,
}

#[derive(Default, Clone, Copy)]
enum Break {
    #[default]
    Idle,
    WaitingForWrites,
    Asserted { close_attempts: u8 },
}

impl Port {
    fn can_write(&self) -> bool {
        !self.stopped && matches!(self.pulse, Break::Idle)
    }

    fn pulse_event(&mut self, event: i32, value: i32) -> i32 {
        use Break::*;
        // NativeSerialSessionWire.PulseEvent
        const START: i32 = 1;
        const STARTED: i32 = 2;
        const ELAPSED: i32 = 3;
        const FINISH: i32 = 4;
        const CLEARED: i32 = 5;
        const CLOSE: i32 = 6;
        const CLOSE_RESULT: i32 = 7;

        const SET_BREAK: i32 = 8;
        const CLEAR_BREAK: i32 = 9;
        const DURATION_MS: i32 = 1000;
        const CLOSE_ATTEMPTS: u8 = 2;
        match (event, self.pulse, value) {
            (START, WaitingForWrites, _) if !self.stopped && self.issued == 0 => SET_BREAK,
            (STARTED, WaitingForWrites, 0) => {
                self.pulse = Asserted { close_attempts: 0 };
                DURATION_MS
            }
            (ELAPSED, Asserted { .. }, elapsed) if elapsed >= 0 => (DURATION_MS - elapsed).max(0),
            (FINISH, Asserted { .. }, _) => CLEAR_BREAK,
            (FINISH, _, _) | (CLEARED, Asserted { .. }, 0) => {
                self.pulse = Idle;
                0
            }
            (CLOSE, Asserted { close_attempts }, _) if self.stopped && close_attempts < CLOSE_ATTEMPTS => CLEAR_BREAK,
            (CLOSE, _, _) if self.stopped => 0,
            (CLOSE_RESULT, Asserted { close_attempts }, _) if self.stopped && close_attempts < CLOSE_ATTEMPTS => {
                if value == 0 {
                    self.pulse = Idle;
                    return 0;
                }
                let close_attempts = close_attempts + 1;
                self.pulse = Asserted { close_attempts };
                if close_attempts < CLOSE_ATTEMPTS { CLEAR_BREAK } else { -1 }
            }
            _ => -1,
        }
    }
}

struct Issued<'a>(&'a WriteGate);
impl Drop for Issued<'_> {
    fn drop(&mut self) {
        self.0.0.lock().unwrap_or_else(|e| e.into_inner()).issued -= 1;
    }
}

#[no_mangle]
pub extern "C" fn tc_serial_break_gate(gate: &WriteGate, event: u32) -> i32 {
    const REQUEST: u32 = 1;
    const CHECK_DRAINED: u32 = 2;
    let mut port = gate.0.lock().unwrap_or_else(|e| e.into_inner());
    match event {
        REQUEST if port.stopped => return -2,
        REQUEST if port.can_write() => port.pulse = Break::WaitingForWrites,
        CHECK_DRAINED => (),
        _ => return -1,
    }
    (port.issued == 0) as i32
}

// Request and completion events alternate around the injected driver.
// A failed clear never admits another write. Close can try twice before
// the adapter has to release the handle and surface the final error.
#[no_mangle]
pub extern "C" fn tc_serial_pulse(gate: &WriteGate, event: i32, value: i32) -> i32 {
    gate.0.lock().unwrap_or_else(|e| e.into_inner()).pulse_event(event, value)
}

#[no_mangle]
pub extern "C" fn tc_serial_line(flow: u8, dtr: i32, enabled: i32) -> u32 {
    let Some(flow) = Flow::from_mode(flow) else { return 0 };
    let line = match dtr {
        0 => Line::Rts,
        1 => Line::Dtr,
        _ => return 0,
    };
    if flow.owns(line) { return 0; }
    match (line, enabled) {
        (Line::Rts, 1) => 3,
        (Line::Rts, 0) => 4,
        (Line::Dtr, 1) => 5,
        (Line::Dtr, 0) => 6,
        _ => 0,
    }
}

#[test]
fn modem_lines_are_owned_by_the_selected_handshake() {
    // Columns are neither asserted, DTR, RTS, then both. A handshake ignores
    // the initial value of its line and rejects both manual commands for it.
    for (flow, flags, commands) in [
        (0, [0x0001, 0x0011, 0x1001, 0x1011], [3, 4, 5, 6]),
        (1, [0x2005, 0x2015, 0x2005, 0x2015], [0, 0, 5, 6]),
        (2, [0x0029, 0x0029, 0x1029, 0x1029], [3, 4, 0, 0]),
        (3, [0x0301, 0x0311, 0x1301, 0x1311], [3, 4, 5, 6]),
    ] {
        for (lines, expected) in flags.into_iter().enumerate() {
            let mut handle = ptr::null_mut();
            let mut configuring = 0;
            unsafe {
                assert_eq!(tc_serial_open_with_stage(
                    1, 9600, 8, 0, 1, flow, lines as u8, &mut handle, &mut configuring,
                ), 0);
                drop(File::from_raw_handle(handle));
            }
            let applied = simulated_driver::settings();
            assert_eq!(applied.flags, expected, "flow {flow}, initial lines {lines}");
            assert_eq!((applied.xon, applied.xoff), (0x11, 0x13));
            assert_eq!([tc_serial_line(flow, 0, 1), tc_serial_line(flow, 0, 0),
                tc_serial_line(flow, 1, 1), tc_serial_line(flow, 1, 0)], commands);
        }
    }
    let mut configuring = 1;
    assert_eq!(unsafe { tc_serial_open_with_stage(
        1, 9600, 8, 0, 1, 4, 0, &mut ptr::null_mut(), &mut configuring,
    ) }, INVALID);
    assert_eq!(configuring, 0);
    for (mode, line, value) in [(4, 0, 1), (0, -1, 1), (0, 2, 1), (0, 0, 2), (0, 1, -1)] {
        assert_eq!(tc_serial_line(mode, line, value), 0);
    }
}

#[cfg(test)]
fn transfer_event() -> File {
    unsafe {
        let handle = CreateEventW(ptr::null_mut(), 1, 0, ptr::null());
        assert!(!handle.is_null());
        File::from_raw_handle(handle)
    }
}

#[cfg(test)]
#[derive(Debug, PartialEq)]
struct WriteResult {
    status: u32,
    issued: u32,
    done: u32,
    disposition: i32,
}

#[cfg(test)]
impl WriteResult {
    // Independent expectations for the one-byte transfer ABI.
    const SENT: Self = Self { status: 0, issued: 1, done: 1, disposition: -1 };
    const BREAK_BLOCKED: Self = Self { status: 995, issued: 0, done: 0, disposition: -3 };
    const STOPPED: Self = Self { status: 995, issued: 0, done: 0, disposition: -1 };
}

#[cfg(test)]
fn write_byte(gate: &WriteGate) -> WriteResult {
    let (cancel, closed) = (transfer_event(), transfer_event());
    let c = cancel.as_raw_handle();
    let (mut done, mut disposition, mut error, mut issued) = (0, 0, 0, 0);
    let status = unsafe {
        tc_serial_transfer_checked(
            gate, ptr::null_mut(), &mut 42u8, 1, 1, c, closed.as_raw_handle(),
            c, c, c, &mut done, &mut disposition, &mut error, &mut issued,
        )
    };
    assert_eq!(error, 0);
    WriteResult { status, issued, done, disposition }
}

#[cfg(test)]
mod break_contract {
    // NativeSerialSessionWire gate operations, pulse events and driver signals.
    pub const REQUEST: u32 = 1;
    pub const CHECK_DRAINED: u32 = 2;

    pub const START: i32 = 1;
    pub const STARTED: i32 = 2;
    pub const ELAPSED: i32 = 3;
    pub const FINISH: i32 = 4;
    pub const CLEARED: i32 = 5;
    pub const CLOSE: i32 = 6;
    pub const CLOSE_RESULT: i32 = 7;

    pub const SET_BREAK: i32 = 8;
    pub const CLEAR_BREAK: i32 = 9;
    pub const DRIVER_ERROR: i32 = 31;
}

#[test]
fn break_blocks_new_driver_submissions_until_cancelled_or_released() {
    use break_contract::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    let gate = WriteGate::default();
    let write = || write_byte(&gate);
    std::thread::scope(|scope| {
        let mut writes = Vec::new();
        for _ in 0..2 {
            let (started, issued) = channel();
            let (finish, pending) = channel();
            let task = scope.spawn(move || {
                hold_write(move || {
                    // Avoid unwinding through the C ABI if the observer times out.
                    let _ = started.send(());
                    let _ = pending.recv_timeout(Duration::from_secs(5));
                });
                write()
            });
            issued.recv_timeout(Duration::from_secs(5)).unwrap();
            writes.push((finish, task));
        }
        assert_eq!(tc_serial_break_gate(&gate, REQUEST), 0);
        assert_eq!(tc_serial_break_gate(&gate, REQUEST), -1);
        assert_eq!(tc_serial_write_available(&gate), 0);
        assert_eq!(write(), WriteResult::BREAK_BLOCKED);
        assert_eq!(tc_serial_pulse(&gate, FINISH, 0), 0); // Cancel without CLRBREAK.
        assert_eq!(tc_serial_write_available(&gate), 1);
        assert_eq!(tc_serial_break_gate(&gate, REQUEST), 0);
        for (finish, task) in writes {
            assert_eq!(tc_serial_pulse(&gate, START, 0), -1);
            finish.send(()).unwrap();
            assert_eq!(task.join().unwrap(), WriteResult::SENT);
        }
    });
    assert_eq!(tc_serial_break_gate(&gate, CHECK_DRAINED), 1);
    assert_eq!(tc_serial_pulse(&gate, START, 0), SET_BREAK);
    assert_eq!(tc_serial_pulse(&gate, STARTED, 0), 1000);
    assert_eq!(tc_serial_pulse(&gate, FINISH, 0), CLEAR_BREAK);
    assert_eq!(tc_serial_pulse(&gate, CLEARED, DRIVER_ERROR), -1);
    assert_eq!(write(), WriteResult::BREAK_BLOCKED);
    tc_serial_write_gate_stop(&gate);
    assert_eq!(tc_serial_pulse(&gate, CLOSE, 0), CLEAR_BREAK);
    assert_eq!(tc_serial_pulse(&gate, CLOSE_RESULT, 0), 0);
    assert_eq!(tc_serial_pulse(&gate, CLOSE, 0), 0);
    assert_eq!(write(), WriteResult::STOPPED);
}

#[test]
fn break_waits_for_elapsed_time_and_closes_only_after_the_last_clear_result() {
    use break_contract::*;
    for retry in [0, DRIVER_ERROR] {
        let gate = WriteGate::default();
        assert_eq!(tc_serial_break_gate(&gate, REQUEST), 1);
        let step = |event, value| tc_serial_pulse(&gate, event, value);
        assert_eq!(step(START, 0), SET_BREAK);
        assert_eq!(step(STARTED, 0), 1000);
        assert_eq!(step(ELAPSED, 999), 1);
        assert_eq!(step(ELAPSED, 1000), 0);
        assert_eq!(step(FINISH, 0), CLEAR_BREAK);
        assert_eq!(step(CLEARED, DRIVER_ERROR), -1);
        assert_eq!(tc_serial_write_available(&gate), 0);
        tc_serial_write_gate_stop(&gate);
        assert_eq!(step(CLOSE, 0), CLEAR_BREAK);
        assert_eq!(step(CLOSE_RESULT, DRIVER_ERROR), CLEAR_BREAK);
        assert_eq!(step(CLOSE_RESULT, retry), if retry == 0 { 0 } else { -1 });
        assert_eq!(tc_serial_write_available(&gate), 0);
    }
}

#[test]
fn empty_com_reads_retry_and_only_faults_stop_transmission() {
    use simulated_driver::ReadCompletion;

    // Check the managed ABI independently of TransferDisposition.
    const RETRY: i32 = -2;
    const DATA: i32 = -1;
    const OVERRUN: i32 = 0;
    const PARITY_OR_FRAMING: i32 = 1;
    const STATUS_QUERY_FAILED: i32 = 2;
    const OVERRUN_AND_PARITY_OR_FRAMING: i32 = 4;

    const CE_RXOVER: u32 = 1;
    const CE_OVERRUN: u32 = 2;
    const CE_RXPARITY: u32 = 4;
    const CE_FRAME: u32 = 8;
    const CE_BREAK: u32 = 16;
    const ERROR_ACCESS_DENIED: u32 = 5;

    let cancel = transfer_event();
    let closed = transfer_event();
    for (completion, expected) in [
        (ReadCompletion { count: 0, errors: 0, status: 0 }, RETRY),
        (ReadCompletion { count: 3, errors: CE_BREAK, status: 0 }, DATA),
        (ReadCompletion { count: 2, errors: CE_OVERRUN | CE_RXPARITY, status: 0 }, OVERRUN_AND_PARITY_OR_FRAMING),
        (ReadCompletion { count: 2, errors: 0, status: ERROR_ACCESS_DENIED }, STATUS_QUERY_FAILED),
        (ReadCompletion { count: 0, errors: CE_RXOVER | CE_OVERRUN, status: 0 }, OVERRUN),
        (ReadCompletion { count: 1, errors: CE_RXPARITY | CE_FRAME, status: 0 }, PARITY_OR_FRAMING),
        (ReadCompletion { count: 1, errors: CE_RXOVER | CE_RXPARITY, status: 0 }, OVERRUN_AND_PARITY_OR_FRAMING),
        (ReadCompletion { count: 1, errors: CE_RXOVER | CE_FRAME, status: 0 }, OVERRUN_AND_PARITY_OR_FRAMING),
        (ReadCompletion { count: 1, errors: CE_OVERRUN | CE_FRAME, status: 0 }, OVERRUN_AND_PARITY_OR_FRAMING),
        (ReadCompletion { count: 1, errors: CE_RXOVER | CE_OVERRUN | CE_RXPARITY | CE_FRAME, status: 0 },
            OVERRUN_AND_PARITY_OR_FRAMING),
    ] {
        for intervening_write in [false, true] {
            let gate = WriteGate::default();
            simulated_driver::complete_read(completion);
            if intervening_write {
                assert_eq!(write_byte(&gate), WriteResult::SENT);
            }
            let mut data = [0; 3];
            let (mut done, mut disposition, mut error, mut issued) = (0, 0, 0, 0);
            let result = unsafe {
                tc_serial_transfer_checked(
                    &gate, ptr::null_mut(), data.as_mut_ptr(), data.len() as u32, 0,
                    cancel.as_raw_handle(), closed.as_raw_handle(), ptr::null_mut(),
                    ptr::null_mut(), ptr::null_mut(), &mut done, &mut disposition, &mut error, &mut issued,
                )
            };
            assert_eq!((result, issued, done, disposition, error), (0, 1, completion.count, expected, completion.status),
                "COM errors {}, intervening write {intervening_write}", completion.errors);
            assert_eq!(tc_serial_write_available(&gate), i32::from(matches!(expected, RETRY | DATA)));
        }
    }
}

// Nonnegative results match SerialReceiveFault in the managed transport.
#[repr(i32)]
enum TransferDisposition {
    BreakInProgress = -3,
    Retry = -2,
    Data = -1,
    Overrun = 0,
    ParityOrFraming = 1,
    StatusQuery = 2,
    OverrunAndParityOrFraming = 4,
}

fn read_disposition(gate: &WriteGate, count: u32, errors: u32, status: u32) -> TransferDisposition {
    const OVERRUN: u32 = 0x0001 | 0x0002; // CE_RXOVER | CE_OVERRUN
    const PARITY_OR_FRAMING: u32 = 0x0004 | 0x0008; // CE_RXPARITY | CE_FRAME
    let fault = match (status, errors & OVERRUN != 0, errors & PARITY_OR_FRAMING != 0) {
        (0, true, true) => TransferDisposition::OverrunAndParityOrFraming,
        (0, true, false) => TransferDisposition::Overrun,
        (0, false, true) => TransferDisposition::ParityOrFraming,
        // A timeout never means end-of-stream on COM.
        (0, false, false) => return if count == 0 { TransferDisposition::Retry } else { TransferDisposition::Data },
        _ => TransferDisposition::StatusQuery,
    };
    // Data and a line failure can belong to the same completion.
    tc_serial_write_gate_stop(gate);
    fault
}

#[no_mangle]
pub extern "C" fn tc_serial_write_available(gate: &WriteGate) -> i32 {
    let port = gate.0.lock().unwrap_or_else(|e| e.into_inner());
    port.can_write() as i32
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
    *disposition = TransferDisposition::Data as i32;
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
        if !port.can_write() {
            if !port.stopped {
                *disposition = TransferDisposition::BreakInProgress as i32;
            }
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
        *disposition = read_disposition(gate, *count, errors, *status_error) as i32;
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
