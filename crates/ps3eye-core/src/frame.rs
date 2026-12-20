//! Reassembles raw frames from the bridge's UVC-style bulk payloads.

const PAYLOAD: usize = 2048;
const HEADER: usize = 12;
const FID: u8 = 1 << 0;
const EOF: u8 = 1 << 1;
const PTS: u8 = 1 << 2;
const ERR: u8 = 1 << 6;

pub struct Assembler {
    frame: Vec<u8>,
    len: usize,
    in_frame: bool,
    last: Option<(u32, bool)>,
    /// Frames thrown away because data was missing or malformed.
    pub dropped: u64,
}

impl Assembler {
    pub fn new(frame_size: usize) -> Self {
        Self { frame: vec![0; frame_size], len: 0, in_frame: false, last: None, dropped: 0 }
    }

    /// Feeds one completed bulk transfer; `sink` gets every complete frame.
    pub fn push(&mut self, data: &[u8], mut sink: impl FnMut(&[u8])) {
        for payload in data.chunks(PAYLOAD) {
            self.payload(payload, &mut sink);
        }
    }

    fn discard(&mut self) {
        if self.in_frame {
            self.dropped += 1;
        }
        self.in_frame = false;
        self.len = 0;
    }

    fn payload(&mut self, p: &[u8], sink: &mut impl FnMut(&[u8])) {
        if p.len() < HEADER || p[0] as usize != HEADER || p[1] & ERR != 0 || p[1] & PTS == 0 {
            return self.discard();
        }
        let pts = u32::from_le_bytes([p[2], p[3], p[4], p[5]]);
        let id = (pts, p[1] & FID != 0);
        if self.last != Some(id) {
            self.discard();
            self.last = Some(id);
            self.in_frame = true;
        }
        if !self.in_frame {
            return;
        }
        let body = &p[HEADER..];
        let end = self.len + body.len();
        if end > self.frame.len() {
            return self.discard();
        }
        self.frame[self.len..end].copy_from_slice(body);
        self.len = end;
        if p[1] & EOF != 0 {
            if end == self.frame.len() {
                self.in_frame = false;
                self.len = 0;
                sink(&self.frame);
            } else {
                self.discard();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn payloads(frame: &[u8], pts: u32, fid: u8) -> Vec<Vec<u8>> {
        let n = frame.chunks(PAYLOAD - HEADER).count();
        frame
            .chunks(PAYLOAD - HEADER)
            .enumerate()
            .map(|(i, c)| {
                let flags = 0x80 | PTS | fid | if i + 1 == n { EOF } else { 0 };
                let mut p = vec![HEADER as u8, flags];
                p.extend(pts.to_le_bytes());
                p.resize(HEADER, 0);
                p.extend(c);
                p
            })
            .collect()
    }

    fn sample(seed: u8) -> Vec<u8> {
        (0..320 * 240).map(|i| (i as u8).wrapping_mul(7).wrapping_add(seed)).collect()
    }

    #[test]
    fn reassembles_consecutive_frames() {
        let (a, b) = (sample(1), sample(2));
        let mut asm = Assembler::new(a.len());
        let mut got = vec![];
        asm.push(&payloads(&a, 10, 0).concat(), |f| got.push(f.to_vec()));
        asm.push(&payloads(&b, 20, 1).concat(), |f| got.push(f.to_vec()));
        assert_eq!(got, vec![a, b]);
        assert_eq!(asm.dropped, 0);
    }

    #[test]
    fn drops_frame_with_lost_or_bad_payload_and_recovers() {
        let a = sample(3);
        let mut asm = Assembler::new(a.len());
        let mut got = 0;
        let mut p = payloads(&a, 1, 0);
        p.remove(5);
        asm.push(&p.concat(), |_| got += 1);
        let mut p = payloads(&a, 2, 1);
        p[3][1] |= ERR;
        asm.push(&p.concat(), |_| got += 1);
        assert_eq!((got, asm.dropped), (0, 2));
        asm.push(&payloads(&a, 3, 0).concat(), |_| got += 1);
        assert_eq!(got, 1);
    }

    #[test]
    fn starts_only_at_a_frame_boundary() {
        let a = sample(4);
        let mut asm = Assembler::new(a.len());
        let mut got = 0;
        asm.push(&payloads(&a, 1, 0)[10..].concat(), |_| got += 1);
        assert_eq!(got, 0);
        asm.push(&payloads(&a, 2, 1).concat(), |_| got += 1);
        assert_eq!(got, 1);
    }
}
