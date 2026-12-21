// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! KeePassXC's socket carries JSON objects one after another, with nothing between them to
//! say where one ends. A reader thread cuts the bytes into objects; the conversation waits
//! for the next one with a deadline, and can be given up while it waits.

use std::io::{Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::{Cancelled, Error};

/// The largest message taken: KeePassXC's answers are a few kilobytes per login.
pub(crate) const MAX_FRAME: usize = 8 << 20;

/// How a conversation sends and receives whole messages.
pub trait Channel {
    fn send(&mut self, frame: &[u8]) -> Result<(), Error>;
    /// The next message, by `until`, unless `cancelled` says to stop first.
    fn receive(&mut self, until: Instant, cancelled: Cancelled) -> Result<Vec<u8>, Error>;
}

/// Finds where JSON objects end in a byte stream, without parsing them.
#[derive(Default)]
pub(crate) struct Splitter {
    buffer: Vec<u8>,
    /// How far `buffer` has been looked at, and what was found there.
    scanned: usize,
    depth: usize,
    in_string: bool,
    escaped: bool,
}

impl Splitter {
    /// Takes more bytes; gives the objects they complete.
    pub(crate) fn push(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>, Error> {
        self.buffer.extend_from_slice(bytes);
        let mut out = Vec::new();
        let mut start = 0;
        let mut i = self.scanned;
        while i < self.buffer.len() {
            let b = self.buffer[i];
            if self.depth == 0 {
                match b {
                    b'{' => {
                        start = i;
                        self.depth = 1;
                    }
                    b' ' | b'\t' | b'\r' | b'\n' => start = i + 1,
                    _ => return Err(Error::Protocol("not JSON")),
                }
            } else if self.in_string {
                match b {
                    _ if self.escaped => self.escaped = false,
                    b'\\' => self.escaped = true,
                    b'"' => self.in_string = false,
                    _ => {}
                }
            } else {
                match b {
                    b'"' => self.in_string = true,
                    b'{' | b'[' => self.depth += 1,
                    b'}' | b']' => {
                        self.depth -= 1;
                        if self.depth == 0 {
                            out.push(self.buffer[start..=i].to_vec());
                            start = i + 1;
                        }
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        // Keep only the object not finished yet.
        let keep_from = if self.depth == 0 { self.buffer.len() } else { start };
        self.buffer.drain(..keep_from);
        self.scanned = self.buffer.len();
        if self.buffer.len() > MAX_FRAME {
            return Err(Error::Protocol("message too long"));
        }
        Ok(out)
    }
}

/// Ends the reader thread's blocked read, given that thread.
pub(crate) type Stop = Box<dyn Fn(&JoinHandle<()>) + Send>;

/// A [`Channel`] over a stream: `writer` sends, a thread reads from `reader`.
pub(crate) struct Stream<W: Write> {
    writer: W,
    frames: Receiver<Result<Vec<u8>, Error>>,
    reader: Option<JoinHandle<()>>,
    /// Ends the reader thread's blocked read when the conversation is dropped.
    stop: Stop,
}

impl<W: Write> Stream<W> {
    pub(crate) fn new<R: Read + Send + 'static>(mut reader: R, writer: W, stop: Stop) -> Stream<W> {
        let (tx, frames) = mpsc::channel();
        let handle = std::thread::Builder::new()
            .name("keepassxc".into())
            .spawn(move || {
                let mut splitter = Splitter::default();
                let mut chunk = vec![0u8; 64 * 1024];
                loop {
                    let n = match reader.read(&mut chunk) {
                        Ok(0) => {
                            let _ = tx.send(Err(Error::Io("KeePassXC closed the connection".into())));
                            return;
                        }
                        Ok(n) => n,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                        Err(e) => {
                            let _ = tx.send(Err(Error::Io(e.to_string())));
                            return;
                        }
                    };
                    match splitter.push(&chunk[..n]) {
                        Ok(found) => {
                            for f in found {
                                if tx.send(Ok(f)).is_err() {
                                    return;
                                }
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(e));
                            return;
                        }
                    }
                }
            })
            .ok();
        Stream { writer, frames, reader: handle, stop }
    }
}

impl<W: Write> Channel for Stream<W> {
    fn send(&mut self, frame: &[u8]) -> Result<(), Error> {
        self.writer.write_all(frame).and_then(|_| self.writer.flush()).map_err(|e| Error::Io(e.to_string()))
    }

    fn receive(&mut self, until: Instant, cancelled: Cancelled) -> Result<Vec<u8>, Error> {
        loop {
            if cancelled() {
                return Err(Error::Cancelled);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::TimedOut);
            }
            match self.frames.recv_timeout(left.min(Duration::from_millis(100))) {
                Ok(frame) => return frame,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Error::Io("the reader stopped".into())),
            }
        }
    }
}

impl<W: Write> Drop for Stream<W> {
    fn drop(&mut self) {
        if let Some(handle) = self.reader.take() {
            (self.stop)(&handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objects_are_cut_where_they_end_whatever_the_chunks() {
        let text = br#"{"a":"}{\"","b":[1,{"c":2}]} {"d":"\\"}
{"e":1}"#;
        for size in 1..text.len() {
            let mut s = Splitter::default();
            let mut got = Vec::new();
            for chunk in text.chunks(size) {
                got.extend(s.push(chunk).unwrap());
            }
            let got: Vec<String> = got.into_iter().map(|f| String::from_utf8(f).unwrap()).collect();
            assert_eq!(got, [r#"{"a":"}{\"","b":[1,{"c":2}]}"#, r#"{"d":"\\"}"#, r#"{"e":1}"#], "chunks of {size}");
        }
    }

    #[test]
    fn anything_but_an_object_is_refused() {
        assert!(Splitter::default().push(b"[1]").is_err());
        assert!(Splitter::default().push(b"hello").is_err());
    }

    #[test]
    fn an_endless_object_is_refused() {
        let mut s = Splitter::default();
        s.push(b"{\"a\":\"").unwrap();
        let big = vec![b'x'; MAX_FRAME];
        assert_eq!(s.push(&big).err(), Some(Error::Protocol("message too long")));
    }
}
