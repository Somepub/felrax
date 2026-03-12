pub mod bbox;

pub fn group_crc(name: &str) -> u32 {
    crc32fast::hash(name.as_bytes())
}

pub const GROUP_GLOBAL: u32 = 0;
