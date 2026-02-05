#![cfg(windows)]

use std::collections::VecDeque;
use std::io;

use log::debug;
use named_pipe::PipeClient;

use super::frame::{read_frame, write_frame};

pub struct ClientImpl {
    pipe: PipeClient,
    queued_events: VecDeque<Vec<u8>>,
}

impl ClientImpl {
    pub fn connect(endpoint: Option<&str>) -> io::Result<Self> {
        debug!("Connecting to endpoint: {:?}", endpoint);
        let name = endpoint.unwrap_or(r"\\.\pipe\felrax_bus");
        let pipe = PipeClient::connect_ms(name, 2000)?;
        debug!("Connected to endpoint: {:?}", name);
        Ok(Self {
            pipe,
            queued_events: VecDeque::new(),
        })
    }

    pub fn send_command(&mut self, envelope_bytes: &[u8]) -> io::Result<Vec<u8>> {
        debug!("Sending command");
        let mut out = Vec::with_capacity(1 + envelope_bytes.len());
        out.push(0x00);
        out.extend_from_slice(envelope_bytes);

        write_frame(&mut self.pipe, &out)?;

        loop {
            let frame = read_frame(&mut self.pipe)?;
            if frame.is_empty() {
                continue;
            }

            let kind = frame[0];
            let payload = frame[1..].to_vec();

            match kind {
                0x01 => return Ok(payload),
                0x02 => self.queued_events.push_back(payload),
                _ => continue,
            }
        }
    }

    pub fn poll_event(&mut self) -> io::Result<Option<Vec<u8>>> {
        debug!("Polling event");
        Ok(self.queued_events.pop_front())
    }
}
