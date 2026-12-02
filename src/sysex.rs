//! A SysEx message type that keeps the raw bytes, so SysEx can be passed through untouched.

use nih_plug::prelude::SysExMessage;
use std::fmt;

/// Longest SysEx message passed through, including the `F0` and `F7` framing bytes. Longer
/// messages are dropped.
pub const MAX_SYSEX_LEN: usize = 512;

#[derive(Clone, Copy, PartialEq)]
pub struct RawSysEx {
    len: usize,
    data: [u8; MAX_SYSEX_LEN],
}

impl fmt::Debug for RawSysEx {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RawSysEx({:02x?})", &self.data[..self.len])
    }
}

impl SysExMessage for RawSysEx {
    type Buffer = [u8; MAX_SYSEX_LEN];

    fn from_buffer(buffer: &[u8]) -> Option<Self> {
        if buffer.len() > MAX_SYSEX_LEN {
            return None;
        }

        let mut data = [0; MAX_SYSEX_LEN];
        data[..buffer.len()].copy_from_slice(buffer);
        Some(Self {
            len: buffer.len(),
            data,
        })
    }

    fn to_buffer(self) -> (Self::Buffer, usize) {
        (self.data, self.len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_bytes() {
        let message = [0xf0, 0x7e, 0x7f, 0x06, 0x01, 0xf7];
        let (buffer, len) = RawSysEx::from_buffer(&message).unwrap().to_buffer();
        assert_eq!(&buffer[..len], &message);
    }

    #[test]
    fn drops_oversized_messages() {
        assert!(RawSysEx::from_buffer(&[0; MAX_SYSEX_LEN + 1]).is_none());
    }
}
