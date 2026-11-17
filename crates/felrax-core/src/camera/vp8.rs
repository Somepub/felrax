#[derive(Clone, Copy)]
pub(crate) struct Vp8Frame<'a>(&'a [u8]);

impl<'a> Vp8Frame<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    pub(crate) fn is_keyframe(self) -> bool {
        self.0.first().is_some_and(|tag| tag & 1 == 0)
    }

    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    fn dimensions(self) -> Option<(u16, u16)> {
        if !self.is_keyframe() || self.0.get(3..6)? != [0x9d, 0x01, 0x2a] {
            return None;
        }

        let width = u16::from_le_bytes([*self.0.get(6)?, *self.0.get(7)?]) & 0x3fff;
        let height = u16::from_le_bytes([*self.0.get(8)?, *self.0.get(9)?]) & 0x3fff;
        (width > 0 && height > 0).then_some((width, height))
    }
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
#[derive(Default)]
pub(crate) struct IvfStream {
    initialized: bool,
    timestamp: u64,
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
impl IvfStream {
    pub(crate) fn write_frame(
        &mut self,
        frame: Vp8Frame<'_>,
        writer: &mut impl std::io::Write,
    ) -> std::io::Result<bool> {
        use std::io::{Error, ErrorKind};

        if !self.initialized {
            let Some((width, height)) = frame.dimensions() else {
                return Ok(false);
            };
            writer.write_all(&ivf_file_header(width, height))?;
            self.initialized = true;
        }

        let size = u32::try_from(frame.0.len())
            .map_err(|_| Error::new(ErrorKind::InvalidData, "VP8 frame is too large for IVF"))?;
        writer.write_all(&size.to_le_bytes())?;
        writer.write_all(&self.timestamp.to_le_bytes())?;
        writer.write_all(frame.0)?;
        self.timestamp = self.timestamp.saturating_add(1);
        Ok(true)
    }
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
fn ivf_file_header(width: u16, height: u16) -> [u8; 32] {
    let mut header = [0; 32];
    header[..4].copy_from_slice(b"DKIF");
    header[6..8].copy_from_slice(&32_u16.to_le_bytes());
    header[8..12].copy_from_slice(b"VP80");
    header[12..14].copy_from_slice(&width.to_le_bytes());
    header[14..16].copy_from_slice(&height.to_le_bytes());
    header[16..20].copy_from_slice(&30_u32.to_le_bytes());
    header[20..24].copy_from_slice(&1_u32.to_le_bytes());
    header
}
