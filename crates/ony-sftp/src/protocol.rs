// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! SFTP version 3 (draft-ietf-secsh-filexfer-02), as OpenSSH speaks it: messages to bytes and
//! back. Everything read comes from a server, so every length is checked against what is
//! there before it is used.

use crate::Error;

pub const VERSION: u32 = 3;

/// The longest message taken from a server. OpenSSH's own limit is 256 KB; some are larger.
pub const MAX_PACKET: usize = 1024 * 1024;

pub const INIT: u8 = 1;
pub const VERSION_REPLY: u8 = 2;
pub const OPEN: u8 = 3;
pub const CLOSE: u8 = 4;
pub const READ: u8 = 5;
pub const WRITE: u8 = 6;
pub const LSTAT: u8 = 7;
pub const FSTAT: u8 = 8;
pub const SETSTAT: u8 = 9;
pub const OPENDIR: u8 = 11;
pub const READDIR: u8 = 12;
pub const REMOVE: u8 = 13;
pub const MKDIR: u8 = 14;
pub const RMDIR: u8 = 15;
pub const REALPATH: u8 = 16;
pub const STAT: u8 = 17;
pub const RENAME: u8 = 18;
pub const STATUS: u8 = 101;
pub const HANDLE: u8 = 102;
pub const DATA: u8 = 103;
pub const NAME: u8 = 104;
pub const ATTRS: u8 = 105;
pub const EXTENDED: u8 = 200;

pub const FX_OK: u32 = 0;
pub const FX_EOF: u32 = 1;
pub const FX_NO_SUCH_FILE: u32 = 2;
pub const FX_PERMISSION_DENIED: u32 = 3;
pub const FX_FAILURE: u32 = 4;
pub const FX_OP_UNSUPPORTED: u32 = 8;

/// How OPEN opens a file.
pub const F_READ: u32 = 0x01;
pub const F_WRITE: u32 = 0x02;
pub const F_CREAT: u32 = 0x08;
pub const F_TRUNC: u32 = 0x10;
pub const F_EXCL: u32 = 0x20;

const ATTR_SIZE: u32 = 0x1;
const ATTR_UIDGID: u32 = 0x2;
const ATTR_PERMISSIONS: u32 = 0x4;
const ATTR_ACMODTIME: u32 = 0x8;
const ATTR_EXTENDED: u32 = 0x8000_0000;

/// A file's attributes, those the server gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Attrs {
    pub size: Option<u64>,
    pub owner: Option<(u32, u32)>,
    /// Unix mode, with the type bits when it comes from a server.
    pub mode: Option<u32>,
    /// Access and modification times, seconds since 1970.
    pub times: Option<(u32, u32)>,
}

/// One name of a NAME reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub name: Vec<u8>,
    /// The line `ls -l` would print. Only its first letter is ever used.
    pub long: Vec<u8>,
    pub attrs: Attrs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Status { code: u32, message: String },
    Handle(Vec<u8>),
    Data(Vec<u8>),
    Names(Vec<Named>),
    Attrs(Attrs),
}

/// Builds a message's body: what follows its length.
pub struct Body(Vec<u8>);

impl Body {
    /// A message with a request id, which is all of them but INIT and VERSION.
    pub fn new(kind: u8, id: u32) -> Body {
        Body(vec![kind]).u32(id)
    }

    pub fn bare(kind: u8) -> Body {
        Body(vec![kind])
    }

    pub fn u32(mut self, v: u32) -> Body {
        self.0.extend(v.to_be_bytes());
        self
    }

    pub fn u64(mut self, v: u64) -> Body {
        self.0.extend(v.to_be_bytes());
        self
    }

    pub fn string(self, s: &[u8]) -> Body {
        let mut b = self.u32(s.len() as u32);
        b.0.extend(s);
        b
    }

    pub fn attrs(self, a: &Attrs) -> Body {
        let bit = |on: bool, flag: u32| if on { flag } else { 0 };
        let mut b = self.u32(
            bit(a.size.is_some(), ATTR_SIZE)
                | bit(a.owner.is_some(), ATTR_UIDGID)
                | bit(a.mode.is_some(), ATTR_PERMISSIONS)
                | bit(a.times.is_some(), ATTR_ACMODTIME),
        );
        if let Some(size) = a.size {
            b = b.u64(size);
        }
        if let Some((uid, gid)) = a.owner {
            b = b.u32(uid).u32(gid);
        }
        if let Some(mode) = a.mode {
            b = b.u32(mode);
        }
        if let Some((accessed, modified)) = a.times {
            b = b.u32(accessed).u32(modified);
        }
        b
    }

    /// The whole message, length first.
    pub fn packet(self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.0.len() + 4);
        out.extend((self.0.len() as u32).to_be_bytes());
        out.extend(self.0);
        out
    }
}

/// Reads a message's fields in order.
pub struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    pub fn new(bytes: &'a [u8]) -> Fields<'a> {
        Fields(bytes)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if n > self.0.len() {
            return Err(Error::Protocol("a message is shorter than it says"));
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    pub fn u32(&mut self) -> Result<u32, Error> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn u64(&mut self) -> Result<u64, Error> {
        Ok((u64::from(self.u32()?) << 32) | u64::from(self.u32()?))
    }

    pub fn string(&mut self) -> Result<&'a [u8], Error> {
        let n = self.u32()? as usize;
        self.take(n)
    }

    pub fn attrs(&mut self) -> Result<Attrs, Error> {
        let flags = self.u32()?;
        let mut a = Attrs::default();
        if flags & ATTR_SIZE != 0 {
            a.size = Some(self.u64()?);
        }
        if flags & ATTR_UIDGID != 0 {
            a.owner = Some((self.u32()?, self.u32()?));
        }
        if flags & ATTR_PERMISSIONS != 0 {
            a.mode = Some(self.u32()?);
        }
        if flags & ATTR_ACMODTIME != 0 {
            a.times = Some((self.u32()?, self.u32()?));
        }
        if flags & ATTR_EXTENDED != 0 {
            for _ in 0..self.u32()? {
                self.string()?;
                self.string()?;
            }
        }
        Ok(a)
    }
}

/// A reply and the id of the request it answers, from a message without its length.
pub fn reply(message: &[u8]) -> Result<(u32, Reply), Error> {
    let mut f = Fields::new(message);
    let kind = f.u8()?;
    let id = f.u32()?;
    let reply = match kind {
        STATUS => {
            let code = f.u32()?;
            // Version 3 has a message here; a few old servers leave it out.
            let message = if f.is_empty() { &[][..] } else { f.string()? };
            Reply::Status { code, message: String::from_utf8_lossy(message).into_owned() }
        }
        HANDLE => Reply::Handle(f.string()?.to_vec()),
        DATA => Reply::Data(f.string()?.to_vec()),
        NAME => {
            // Not reserved from the count, which is the server's word: each name is read
            // from bytes that are there, so a false count ends in an error.
            let mut names = Vec::new();
            for _ in 0..f.u32()? {
                let (name, long) = (f.string()?.to_vec(), f.string()?.to_vec());
                names.push(Named { name, long, attrs: f.attrs()? });
            }
            Reply::Names(names)
        }
        ATTRS => Reply::Attrs(f.attrs()?),
        _ => return Err(Error::Protocol("a message of a kind Ony does not know")),
    };
    Ok((id, reply))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(b: Body) -> Vec<u8> {
        b.packet().split_off(4)
    }

    fn full() -> Attrs {
        Attrs { size: Some(1 << 40), owner: Some((501, 20)), mode: Some(0o100644), times: Some((1, 2)) }
    }

    #[test]
    fn every_reply_reads_back() {
        let names = body(Body::new(NAME, 9).u32(1).string(b"a\xff").string(b"-rw").attrs(&full()));
        let named = Named { name: b"a\xff".to_vec(), long: b"-rw".to_vec(), attrs: full() };
        for (bytes, want) in [
            (
                body(Body::new(STATUS, 9).u32(2).string(b"gone").string(b"en")),
                Reply::Status { code: 2, message: "gone".into() },
            ),
            (body(Body::new(STATUS, 9).u32(0)), Reply::Status { code: 0, message: String::new() }),
            (body(Body::new(HANDLE, 9).string(&[0, 1])), Reply::Handle(vec![0, 1])),
            (body(Body::new(DATA, 9).string(b"\r\n\x1a")), Reply::Data(b"\r\n\x1a".to_vec())),
            (body(Body::new(ATTRS, 9).attrs(&Attrs::default())), Reply::Attrs(Attrs::default())),
            (names, Reply::Names(vec![named])),
        ] {
            assert_eq!(reply(&bytes).unwrap(), (9, want));
        }
    }

    #[test]
    fn a_message_cut_anywhere_is_an_error_not_a_panic() {
        let whole = body(
            Body::new(NAME, 9).u32(2).string(b"a").string(b"l").attrs(&full()).string(b"b").string(b"l").attrs(&full()),
        );
        assert!(reply(&whole).is_ok());
        for n in 0..whole.len() {
            assert!(reply(&whole[..n]).is_err(), "cut at {n}");
        }
    }

    #[test]
    fn false_lengths_and_counts_are_refused() {
        assert!(reply(&body(Body::new(DATA, 1).u32(u32::MAX))).is_err());
        assert!(reply(&body(Body::new(NAME, 1).u32(u32::MAX))).is_err());
        assert!(reply(&body(Body::new(99, 1))).is_err());
    }

    #[test]
    fn extended_attributes_are_stepped_over() {
        let bytes = body(Body::new(ATTRS, 1).u32(ATTR_EXTENDED | ATTR_SIZE).u64(5).u32(1).string(b"k").string(b"v"));
        assert_eq!(reply(&bytes).unwrap().1, Reply::Attrs(Attrs { size: Some(5), ..Attrs::default() }));
    }
}
