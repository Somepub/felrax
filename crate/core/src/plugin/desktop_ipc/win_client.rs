use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::{io, thread};

use named_pipe::PipeClient;

use crate::plugin::desktop_ipc::frame::{read_frame, write_frame};

pub struct ClientImpl {
    pipe: Arc<Mutex<PipeClient>>,
    queued_events: Arc<Mutex<VecDeque<Vec<u8>>>>,
}

impl ClientImpl {
    pub fn connect(endpoint: Option<&str>) -> io::Result<Self> {
        let name = endpoint.unwrap_or(r"\\.\pipe\felrax_bus");
        let pipe = PipeClient::connect_ms(name, 2000)?;

        let pipe = Arc::new(Mutex::new(pipe));
        let queued_events = Arc::new(Mutex::new(VecDeque::new()));

        {
            let pipe = pipe.clone();
            let queued_events = queued_events.clone();
            thread::spawn(move || {
                loop {
                    let frame = {
                        let mut p = pipe.lock().unwrap();
                        match read_frame(&mut *p) {
                            Ok(f) => f,
                            Err(_) => break,
                        }
                    };

                    if frame.is_empty() {
                        continue;
                    }

                    match frame[0] {
                        0x02 => {
                            queued_events.lock().unwrap().push_back(frame[1..].to_vec());
                        }
                        _ => {}
                    }
                }
            });
        }

        Ok(Self {
            pipe,
            queued_events,
        })
    }

    pub fn send_command(&self, envelope_bytes: &[u8]) -> io::Result<Vec<u8>> {
        let mut out = Vec::with_capacity(1 + envelope_bytes.len());
        out.push(0x00);
        out.extend_from_slice(envelope_bytes);

        let mut pipe = self.pipe.lock().unwrap();
        write_frame(&mut *pipe, &out)?;

        loop {
            let frame = read_frame(&mut *pipe)?;
            if frame.is_empty() {
                continue;
            }

            if frame[0] == 0x01 {
                return Ok(frame[1..].to_vec());
            }
        }
    }

    pub fn poll_event(&self) -> Option<Vec<u8>> {
        self.queued_events.lock().unwrap().pop_front()
    }
}
