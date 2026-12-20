//! SSH binary fields in a caller-provided buffer, or a size-only pass for SFTP.

pub(super) struct Writer<'a> {
    output: Option<&'a mut [u8]>,
    used: usize,
}

impl<'a> Writer<'a> {
    pub(super) fn new(output: Option<&'a mut [u8]>) -> Self {
        Self { output, used: 0 }
    }

    pub(super) fn is_measuring(&self) -> bool {
        self.output.is_none()
    }

    pub(super) fn len(&self) -> usize {
        self.used
    }

    pub(super) fn bytes(&mut self, bytes: &[u8]) -> Result<(), i32> {
        let end = self.used.checked_add(bytes.len()).ok_or(-1)?;
        if let Some(output) = &mut self.output {
            output.get_mut(self.used..end).ok_or(-1)?.copy_from_slice(bytes);
        }
        self.used = end;
        Ok(())
    }

    pub(super) fn number(&mut self, value: u32) -> Result<(), i32> {
        self.bytes(&value.to_be_bytes())
    }

    pub(super) fn string(&mut self, bytes: &[u8]) -> Result<(), i32> {
        self.number(u32::try_from(bytes.len()).map_err(|_| -1)?)?;
        self.bytes(bytes)
    }
}
