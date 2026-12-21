use std::ffi::c_void;
use std::ptr::{null, null_mut, NonNull};

#[cfg(test)]
thread_local! {
    static ROUND_TRIPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static MEASUREMENTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[test]
fn legacy_writes_validate_each_scalar_and_measure_once_per_call() {
    let source = [65u16, 66];
    for page in [51932, 50220, 28600, 28601, 28604] {
        for capacity in [0, 1, 2] {
            let mut buffer = [0xcc; 2];
            let mut required = 0;
            let output = if capacity == 0 { null_mut() } else { buffer.as_mut_ptr() };
            ROUND_TRIPS.set(0);
            MEASUREMENTS.set(0);
            let status = unsafe {
                crate::tc_encode_legacy(page, source.as_ptr(), 2, 0, output, capacity, &mut required)
            };
            assert_eq!(status, if capacity == 1 { 2 } else { 0 });
            assert_eq!(required, 2);
            assert_eq!(buffer, if capacity == 2 { *b"AB" } else { [0xcc; 2] });
            assert_eq!((ROUND_TRIPS.get(), MEASUREMENTS.get()), (2, 1), "page {page}");
        }
    }
}

pub(crate) struct Converter {
    handle: NonNull<c_void>,
}

type ToCallback = unsafe extern "C" fn(*const c_void, *mut c_void, *const u8, i32, i32, *mut i32);
type FromCallback =
    unsafe extern "C" fn(*const c_void, *mut c_void, *const u16, i32, i32, i32, *mut i32);

#[link(name = "icu")]
extern "C" {
    fn ucnv_open(name: *const u8, error: *mut i32) -> *mut c_void;
    fn ucnv_close(converter: *mut c_void);
    fn ucnv_safeClone(
        converter: *const c_void,
        buffer: *mut c_void,
        buffer_size: *mut i32,
        error: *mut i32,
    ) -> *mut c_void;
    fn ucnv_setToUCallBack(
        converter: *mut c_void,
        action: ToCallback,
        context: *const c_void,
        old_action: *mut ToCallback,
        old_context: *mut *const c_void,
        error: *mut i32,
    );
    fn ucnv_setFromUCallBack(
        converter: *mut c_void,
        action: FromCallback,
        context: *const c_void,
        old_action: *mut FromCallback,
        old_context: *mut *const c_void,
        error: *mut i32,
    );
    fn UCNV_TO_U_CALLBACK_STOP(
        context: *const c_void,
        args: *mut c_void,
        input: *const u8,
        count: i32,
        reason: i32,
        error: *mut i32,
    );
    fn UCNV_FROM_U_CALLBACK_STOP(
        context: *const c_void,
        args: *mut c_void,
        input: *const u16,
        count: i32,
        scalar: i32,
        reason: i32,
        error: *mut i32,
    );
    fn ucnv_setFallback(converter: *mut c_void, enabled: i8);
    fn ucnv_toUChars(
        converter: *mut c_void,
        output: *mut u16,
        capacity: i32,
        input: *const u8,
        length: i32,
        error: *mut i32,
    ) -> i32;
    fn ucnv_fromUChars(
        converter: *mut c_void,
        output: *mut u8,
        capacity: i32,
        input: *const u16,
        length: i32,
        error: *mut i32,
    ) -> i32;
    fn ucnv_fromUnicode(
        converter: *mut c_void,
        target: *mut *mut u8,
        target_limit: *const u8,
        source: *mut *const u16,
        source_limit: *const u16,
        offsets: *mut i32,
        flush: i8,
        error: *mut i32,
    );
    fn ucnv_toUnicode(
        converter: *mut c_void,
        target: *mut *mut u16,
        target_limit: *const u16,
        source: *mut *const u8,
        source_limit: *const u8,
        offsets: *mut i32,
        flush: i8,
        error: *mut i32,
    );
    fn ucnv_toUCountPending(converter: *mut c_void, error: *mut i32) -> i32;
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
    fn CoUninitialize();
}

pub(crate) fn with_converter<T>(
    name: &'static [u8],
    operation: impl FnOnce(&mut Converter) -> Result<T, i32>,
) -> Result<T, i32> {
    in_apartment(|| operation(&mut Converter::open(name, true)?))
}

pub(crate) struct Apartment(bool);

impl Apartment {
    pub(crate) fn enter() -> Result<Self, i32> {
        // A WPF UI thread can already have a different apartment. In that
        // case it is ready to call ICU and we leave its COM ownership alone.
        let status = unsafe { CoInitializeEx(null_mut(), 0) };
        if status < 0 && status != 0x80010106u32 as i32 {
            return Err(3);
        }
        Ok(Self(status >= 0))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub(crate) fn in_apartment<T>(operation: impl FnOnce() -> Result<T, i32>) -> Result<T, i32> {
    let _apartment = Apartment::enter()?;
    operation()
}

impl Converter {
    pub(crate) fn clone_state(&self) -> Result<Self, i32> {
        let mut error = 0;
        let handle =
            unsafe { ucnv_safeClone(self.handle.as_ptr(), null_mut(), null_mut(), &mut error) };
        let cloned = Self {
            handle: NonNull::new(handle).ok_or(3)?,
        };
        if error > 0 {
            Err(3)
        } else {
            Ok(cloned)
        }
    }

    pub(crate) fn open(name: &'static [u8], strict_receive: bool) -> Result<Self, i32> {
        let mut error = 0;
        let handle = unsafe { ucnv_open(name.as_ptr(), &mut error) };
        let converter = Self {
            handle: NonNull::new(handle).ok_or(3)?,
        };
        if error > 0 {
            return Err(3);
        }
        error = 0;
        unsafe {
            ucnv_setFallback(handle, 0);
            if strict_receive {
                ucnv_setToUCallBack(
                    handle,
                    UCNV_TO_U_CALLBACK_STOP,
                    null(),
                    null_mut(),
                    null_mut(),
                    &mut error,
                );
            }
            ucnv_setFromUCallBack(
                handle,
                UCNV_FROM_U_CALLBACK_STOP,
                null(),
                null_mut(),
                null_mut(),
                &mut error,
            );
        }
        if error > 0 {
            Err(3)
        } else {
            Ok(converter)
        }
    }

    pub(crate) fn receive(
        &mut self,
        bytes: &[u8],
        output: &mut [u16],
        offsets: &mut [i32],
        flush: bool,
    ) -> Result<(usize, usize), i32> {
        if offsets.len() < output.len() { return Err(3); }
        let mut error = 0;
        let mut source = bytes.as_ptr();
        let mut target = output.as_mut_ptr();
        unsafe {
            ucnv_toUnicode(
                self.handle.as_ptr(),
                &mut target,
                output.as_ptr().add(output.len()),
                &mut source,
                bytes.as_ptr().add(bytes.len()),
                offsets.as_mut_ptr(),
                flush as i8,
                &mut error,
            );
            if error > 0 || source != bytes.as_ptr().add(bytes.len()) {
                return Err(3);
            }
            let pending = ucnv_toUCountPending(self.handle.as_ptr(), &mut error);
            if error > 0 {
                return Err(3);
            }
            Ok((target.offset_from(output.as_ptr()) as usize, pending as usize))
        }
    }

    pub(crate) fn decode(&mut self, input: &[u8], output: &mut [u16]) -> Result<usize, i32> {
        #[cfg(test)]
        ROUND_TRIPS.set(ROUND_TRIPS.get() + 1);
        let mut error = 0;
        let count = unsafe {
            ucnv_toUChars(
                self.handle.as_ptr(),
                output.as_mut_ptr(),
                output.len() as i32,
                input.as_ptr(),
                input.len() as i32,
                &mut error,
            )
        };
        if error > 0 {
            Err(1)
        } else {
            Ok(count as usize)
        }
    }

    pub(crate) fn encode(&mut self, input: &[u16], output: &mut [u8]) -> Result<usize, i32> {
        self.encode_to(input, output.as_mut_ptr(), output.len() as i32, false)
    }

    pub(crate) fn send(
        &mut self,
        input: &[u16],
        output: &mut [u8],
        flush: bool,
    ) -> Result<usize, i32> {
        let mut error = 0;
        let mut source = input.as_ptr();
        let mut target = output.as_mut_ptr();
        unsafe {
            let source_limit = input.as_ptr().add(input.len());
            ucnv_fromUnicode(
                self.handle.as_ptr(),
                &mut target,
                output.as_ptr().add(output.len()),
                &mut source,
                source_limit,
                null_mut(),
                flush as i8,
                &mut error,
            );
            if error > 0 || source != source_limit {
                return Err(3);
            }
            Ok(target.offset_from(output.as_ptr()) as usize)
        }
    }

    pub(crate) fn encoded_length(&mut self, input: &[u16]) -> Result<usize, i32> {
        #[cfg(test)]
        MEASUREMENTS.set(MEASUREMENTS.get() + 1);
        self.encode_to(input, null_mut(), 0, true)
    }

    fn encode_to(
        &mut self,
        input: &[u16],
        output: *mut u8,
        capacity: i32,
        preflight: bool,
    ) -> Result<usize, i32> {
        let mut error = 0;
        let count = unsafe {
            ucnv_fromUChars(
                self.handle.as_ptr(),
                output,
                capacity,
                input.as_ptr(),
                input.len() as i32,
                &mut error,
            )
        };
        if error > 0 && !(preflight && error == 15) {
            Err(1)
        } else {
            Ok(count as usize)
        }
    }
}

impl Drop for Converter {
    fn drop(&mut self) {
        if in_apartment(|| {
            unsafe { ucnv_close(self.handle.as_ptr()) };
            Ok(())
        })
        .is_err()
        {
            // A failed apartment initialization must not leak the owned converter.
            unsafe { ucnv_close(self.handle.as_ptr()) };
        }
    }
}
