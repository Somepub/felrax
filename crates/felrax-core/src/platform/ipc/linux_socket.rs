//! Linux local socket framing for IPC transport.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;

pub struct SocketStream {
    stream: UnixStream,
}

impl SocketStream {
    pub fn new(stream: UnixStream) -> Self {
        Self { stream }
    }
}

impl Read for SocketStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.read(buf)
    }
}

impl Write for SocketStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
