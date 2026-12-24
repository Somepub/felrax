const TEMPORAL_DELIMITER: [u8; 2] = [0x12, 0x00];

pub(crate) const MAX_VIDEO_UNIT_SIZE: usize = 1024 * 1024;

#[derive(Clone, Debug)]
pub(crate) struct SequenceHeader(Vec<u8>);

impl SequenceHeader {
    pub(crate) fn find(data: &[u8]) -> Option<Self> {
        let data = configuration_obus(data);
        let mut offset = 0usize;
        while offset < data.len() {
            let (obu_type, length) = obu_length(&data[offset..], true)?;
            if obu_type == 1 {
                return Some(Self(data[offset..offset + length].to_vec()));
            }
            offset = offset.checked_add(length)?;
        }
        None
    }

    pub(crate) fn as_temporal_unit(&self) -> Vec<u8> {
        let mut unit = Vec::with_capacity(TEMPORAL_DELIMITER.len() + self.0.len());
        unit.extend_from_slice(&TEMPORAL_DELIMITER);
        unit.extend_from_slice(&self.0);
        unit
    }
}

#[derive(Default)]
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub(crate) struct TemporalUnitBuffer {
    bytes: Vec<u8>,
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
impl TemporalUnitBuffer {
    pub(crate) fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
    }

    pub(crate) fn take(&mut self, eof: bool) -> Option<Vec<u8>> {
        let mut offset = 0usize;
        while offset < self.bytes.len() {
            let (obu_type, length) = obu_length(&self.bytes[offset..], eof)?;
            if offset > 0 && obu_type == 2 {
                return Some(self.bytes.drain(..offset).collect());
            }
            offset = offset.checked_add(length)?;
        }
        if eof && !self.bytes.is_empty() {
            Some(std::mem::take(&mut self.bytes))
        } else {
            None
        }
    }

    pub(crate) fn exceeds_limit(&self) -> bool {
        self.bytes.len() > MAX_VIDEO_UNIT_SIZE * 2
    }

    pub(crate) fn clear(&mut self) {
        self.bytes.clear();
    }
}

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub(crate) struct TemporalUnit;

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
impl TemporalUnit {
    #[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
    pub(crate) fn normalize(data: &[u8], sequence_header: Option<&SequenceHeader>) -> Vec<u8> {
        let has_delimiter = data.first().is_some_and(|header| (header >> 3) & 0x0f == 2);
        let mut unit = Vec::with_capacity(
            data.len()
                + sequence_header.map_or(0, |header| header.0.len())
                + TEMPORAL_DELIMITER.len(),
        );
        if !has_delimiter {
            unit.extend_from_slice(&TEMPORAL_DELIMITER);
        }

        if let Some(sequence_header) = sequence_header
            && SequenceHeader::find(data).is_none()
        {
            unit.extend_from_slice(&sequence_header.0);
        }
        unit.extend_from_slice(data);
        unit
    }
}

fn read_leb128(data: &[u8]) -> Option<(usize, usize)> {
    let mut value = 0usize;
    for (index, byte) in data.iter().copied().take(8).enumerate() {
        let part = ((byte & 0x7f) as usize).checked_shl((index * 7) as u32)?;
        value = value.checked_add(part)?;
        if byte & 0x80 == 0 {
            return Some((value, index + 1));
        }
    }
    None
}

fn obu_length(data: &[u8], eof: bool) -> Option<(u8, usize)> {
    let header = *data.first()?;
    if header & 0x81 != 0 {
        return None;
    }

    let obu_type = (header >> 3) & 0x0f;
    let extension_len = usize::from(header & 0x04 != 0);
    let size_offset = 1usize.checked_add(extension_len)?;
    if data.len() < size_offset {
        return None;
    }

    if header & 0x02 != 0 {
        let (payload_len, leb_len) = read_leb128(data.get(size_offset..)?)?;
        if payload_len > MAX_VIDEO_UNIT_SIZE {
            return None;
        }
        let total_len = size_offset.checked_add(leb_len)?.checked_add(payload_len)?;
        return (data.len() >= total_len).then_some((obu_type, total_len));
    }

    if obu_type == 2 {
        return Some((obu_type, size_offset));
    }

    let payload = data.get(size_offset..)?;
    if let Some(offset) = payload
        .windows(TEMPORAL_DELIMITER.len())
        .position(|window| window == TEMPORAL_DELIMITER)
    {
        return Some((obu_type, size_offset + offset));
    }
    eof.then_some((obu_type, data.len()))
}

fn configuration_obus(data: &[u8]) -> &[u8] {
    if data.len() >= 4 && data[0] & 0x80 != 0 && data[0] & 0x7f == 1 {
        &data[4..]
    } else {
        data
    }
}
