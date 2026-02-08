use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{io, thread};

use log::debug;
use named_pipe::PipeClient;

use crate::plugin::ipc::frame::{read_frame, write_frame};

pub struct ClientImpl {
    pipe: PipeClient,
    queued_events: VecDeque<Vec<u8>>,
    queued_acks: VecDeque<Vec<u8>>,
}

impl ClientImpl {
    pub fn connect(endpoint: Option<&str>) -> io::Result<Self> {
        let name = endpoint.unwrap_or(r"\\.\pipe\felrax_bus");
        let mut pipe = PipeClient::connect_ms(name, 2000)?;
        pipe.set_read_timeout(None);

        Ok(Self {
            pipe,
            queued_events: VecDeque::new(),
            queued_acks: VecDeque::new(),
        })
    }

    pub fn send_command(&mut self, bytes: &[u8]) -> io::Result<()> {
        debug!("send_command");
        let mut frame = Vec::with_capacity(1 + bytes.len());
        frame.push(0x00);
        frame.extend_from_slice(bytes);
        write_frame(&mut self.pipe, &frame)
    }

    pub fn wait_for_ack(&mut self) -> io::Result<Vec<u8>> {
        loop {
            if let Some(ack) = self.queued_acks.pop_front() {
                return Ok(ack);
            }

            let frame = read_frame(&mut self.pipe)?;
            if frame.is_empty() {
                continue;
            }

            let kind = frame[0];
            let payload = frame[1..].to_vec();

            match kind {
                0x01 => return Ok(payload),
                0x02 => self.queued_events.push_back(payload),
                _ => {}
            }
        }
    }

    pub fn poll_event(&mut self) -> io::Result<Option<Vec<u8>>> {
        if let Some(evt) = self.queued_events.pop_front() {
            return Ok(Some(evt));
        }

        match read_frame(&mut self.pipe) {
            Ok(frame) => {
                if frame.is_empty() {
                    return Ok(None);
                }
                let kind = frame[0];
                let payload = frame[1..].to_vec();

                match kind {
                    0x02 => Ok(Some(payload)),
                    0x01 => {
                        self.queued_acks.push_back(payload);
                        Ok(None)
                    }
                    _ => Ok(None),
                }
            }
            Err(e) if e.kind() == io::ErrorKind::TimedOut => Ok(None),
            Err(e) => Err(e),
        }
    }
}
