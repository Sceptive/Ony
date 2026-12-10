// SPDX-License-Identifier: GPL-2.0-or-later
// Ony

//! Clipboard data in the forms Windows uses: CF_UNICODETEXT (UTF-16LE, CR LF line ends,
//! a closing NUL) and CF_DIB (a BMP file without its 14-byte file header). Ported from
//! mRemoteNXT's RDPClient.m.

/// The Mac's text as CF_UNICODETEXT. A console reads a bare LF as nothing at all (in
/// cmd.exe a multi-line paste ran its lines into one command), so every line ending,
/// LF, CR or CR LF, becomes CR LF.
pub fn text_to_remote(text: &str) -> Vec<u8> {
    let unified = text.replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n");
    let mut out: Vec<u8> = unified.encode_utf16().flat_map(u16::to_le_bytes).collect();
    out.extend_from_slice(&[0, 0]);
    out
}

/// CF_UNICODETEXT as the Mac's text: up to the first NUL, with LF line endings.
pub fn text_from_remote(data: &[u8]) -> String {
    let units: Vec<u16> =
        data.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|&u| u != 0).collect();
    String::from_utf16_lossy(&units).replace("\r\n", "\n")
}

const FILE_HEADER: usize = 14;
const BI_BITFIELDS: u32 = 3;
const BI_ALPHABITFIELDS: u32 = 6;

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// CF_DIB (or CF_DIBV5) as a BMP file: the file header put back in front. Where the pixels
/// start depends on the header's size, the colour table, and the masks a 40-byte header
/// with bit fields keeps after itself.
pub fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    let header = u32_at(dib, 0)? as usize;
    if header < 40 || dib.len() < header {
        return None;
    }
    let bits = u16_at(dib, 14)?;
    let compression = u32_at(dib, 16)?;
    let colours_used = u32_at(dib, 32)?;
    let masks = match (header, compression) {
        (40, BI_BITFIELDS) => 12,
        (40, BI_ALPHABITFIELDS) => 16,
        _ => 0,
    };
    let palette = if bits <= 8 {
        let colours = if colours_used != 0 { colours_used } else { 1 << bits };
        colours as usize * 4
    } else {
        colours_used as usize * 4
    };
    let offset = FILE_HEADER + header + masks + palette;
    let size = FILE_HEADER + dib.len();
    if offset > size {
        return None;
    }
    let mut bmp = Vec::with_capacity(size);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&u32::try_from(size).ok()?.to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&(offset as u32).to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

/// A BMP file as CF_DIB: without its file header.
pub fn bmp_to_dib(bmp: &[u8]) -> Option<Vec<u8>> {
    if bmp.len() <= FILE_HEADER + 40 || &bmp[..2] != b"BM" {
        return None;
    }
    Some(bmp[FILE_HEADER..].to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_goes_over_with_windows_line_endings_and_comes_back_with_the_macs() {
        let sent = text_to_remote("dir\nécho ✓\r\nlast\r");
        assert_eq!(text_from_remote(&sent), "dir\nécho ✓\nlast\n");
        assert_eq!(&sent[sent.len() - 2..], &[0, 0]);
        let crlf: Vec<u8> = "a\r\nb".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(text_to_remote("a\nb")[..crlf.len()], crlf[..]);
    }

    #[test]
    fn remote_text_ends_at_its_nul_and_an_odd_byte_is_dropped() {
        let mut data: Vec<u8> = "hi".encode_utf16().flat_map(u16::to_le_bytes).collect();
        data.extend_from_slice(&[0, 0, b'x', 0, 7]);
        assert_eq!(text_from_remote(&data), "hi");
        assert_eq!(text_from_remote(&[b'a', 0, b'b']), "a");
    }

    /// A 2×1 picture, 32 bits, with the header `size` bytes long and `compression`.
    fn dib(size: u32, compression: u32, extra: &[u8]) -> Vec<u8> {
        let mut d = vec![0u8; size as usize];
        d[0..4].copy_from_slice(&size.to_le_bytes());
        d[4..8].copy_from_slice(&2i32.to_le_bytes());
        d[8..12].copy_from_slice(&1i32.to_le_bytes());
        d[12..14].copy_from_slice(&1u16.to_le_bytes());
        d[14..16].copy_from_slice(&32u16.to_le_bytes());
        d[16..20].copy_from_slice(&compression.to_le_bytes());
        d.extend_from_slice(extra);
        d.extend_from_slice(&[1, 2, 3, 255, 4, 5, 6, 255]);
        d
    }

    #[test]
    fn a_dib_gets_a_file_header_that_points_at_its_pixels() {
        for (d, pixels_at) in [
            (dib(40, 0, &[]), 14 + 40),
            (dib(40, BI_BITFIELDS, &[0; 12]), 14 + 40 + 12),
            (dib(124, BI_BITFIELDS, &[]), 14 + 124),
        ] {
            let bmp = dib_to_bmp(&d).expect("a bmp");
            assert_eq!(&bmp[..2], b"BM");
            assert_eq!(u32_at(&bmp, 2), Some(bmp.len() as u32));
            let at = u32_at(&bmp, 10).unwrap() as usize;
            assert_eq!(at, pixels_at);
            assert_eq!(&bmp[at..at + 3], &[1, 2, 3]);
            assert_eq!(bmp_to_dib(&bmp), Some(d));
        }
    }

    #[test]
    fn a_palette_picture_counts_its_colours() {
        let mut d = dib(40, 0, &[0; 8]);
        d[14..16].copy_from_slice(&1u16.to_le_bytes()); // 1 bit: two colours
        let bmp = dib_to_bmp(&d).unwrap();
        assert_eq!(u32_at(&bmp, 10), Some(14 + 40 + 8));
    }

    #[test]
    fn what_is_not_a_picture_is_refused() {
        assert_eq!(dib_to_bmp(&[]), None);
        assert_eq!(dib_to_bmp(&[12, 0, 0, 0]), None);
        assert_eq!(bmp_to_dib(b"BM"), None);
        assert_eq!(bmp_to_dib(&[0u8; 80]), None);
    }
}
