//! GRBG Bayer -> NV12 / YUY2 (BT.601, studio range).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Nv12,
    Yuy2,
}

impl PixelFormat {
    pub const fn frame_size(self, w: usize, h: usize) -> usize {
        match self {
            PixelFormat::Nv12 => w * h * 3 / 2,
            PixelFormat::Yuy2 => w * h * 2,
        }
    }
    pub const fn min_stride(self, w: usize) -> usize {
        match self {
            PixelFormat::Nv12 => w,
            PixelFormat::Yuy2 => w * 2,
        }
    }
    /// Bytes needed for rows that are `stride` apart.
    pub const fn buffer_len(self, w: usize, h: usize, stride: usize) -> usize {
        let rows = match self {
            PixelFormat::Nv12 => h * 3 / 2,
            PixelFormat::Yuy2 => h,
        };
        stride * (rows - 1) + self.min_stride(w)
    }
}

pub struct Converter {
    w: usize,
    h: usize,
    rows: [Vec<[u8; 3]>; 2],
}

fn avg2(a: u8, b: u8) -> u8 {
    ((a as u16 + b as u16 + 1) >> 1) as u8
}
fn avg4(a: u8, b: u8, c: u8, d: u8) -> u8 {
    ((a as u16 + b as u16 + c as u16 + d as u16 + 2) >> 2) as u8
}
fn luma([r, g, b]: [u8; 3]) -> u8 {
    ((66 * r as i32 + 129 * g as i32 + 25 * b as i32 + 4224) >> 8) as u8
}
/// Chroma from a sum of `1 << shift` pixels.
fn chroma(r: i32, g: i32, b: i32, shift: i32) -> (u8, u8) {
    let offset = (128 << (8 + shift)) + (128 << shift);
    let u = (-38 * r - 74 * g + 112 * b + offset) >> (8 + shift);
    let v = (112 * r - 94 * g - 18 * b + offset) >> (8 + shift);
    (u as u8, v as u8)
}

/// Bilinear demosaic of row `y`. Borders mirror around the edge pixel, which
/// keeps the Bayer phase intact.
fn demosaic_row(raw: &[u8], w: usize, h: usize, y: usize, out: &mut [[u8; 3]]) {
    let row = |r: usize| &raw[r * w..][..w];
    let up = row(if y == 0 { 1 } else { y - 1 });
    let dn = row(if y + 1 == h { h - 2 } else { y + 1 });
    let cur = row(y);
    let even = y.is_multiple_of(2);
    let mut px = |x: usize, l: usize, r: usize| {
        let cross = || avg4(up[x], dn[x], cur[l], cur[r]);
        let diag = || avg4(up[l], up[r], dn[l], dn[r]);
        let horiz = || avg2(cur[l], cur[r]);
        let vert = || avg2(up[x], dn[x]);
        out[x] = match (even, x.is_multiple_of(2)) {
            (true, true) => [horiz(), cur[x], vert()],   // G in a G/R row
            (true, false) => [cur[x], cross(), diag()],  // R
            (false, true) => [diag(), cross(), cur[x]],  // B
            (false, false) => [vert(), cur[x], horiz()], // G in a B/G row
        };
    };
    px(0, 1, 1);
    for x in 1..w - 1 {
        px(x, x - 1, x + 1);
    }
    px(w - 1, w - 2, w - 2);
}

impl Converter {
    /// Both dimensions must be even, as they are in every camera mode.
    pub fn new(w: u32, h: u32) -> Self {
        let (w, h) = (w as usize, h as usize);
        Self { w, h, rows: [vec![[0; 3]; w], vec![[0; 3]; w]] }
    }

    /// Converts one raw frame into `dst`, whose rows are `stride` bytes apart.
    /// Returns false when `raw` or `dst` is too small.
    pub fn convert(&mut self, raw: &[u8], fmt: PixelFormat, dst: &mut [u8], stride: usize) -> bool {
        let (w, h) = (self.w, self.h);
        if raw.len() < w * h
            || stride < fmt.min_stride(w)
            || dst.len() < fmt.buffer_len(w, h, stride)
        {
            return false;
        }
        let [r0, r1] = &mut self.rows;
        match fmt {
            PixelFormat::Nv12 => {
                let (ys, uvs) = dst.split_at_mut(stride * h);
                for y in (0..h).step_by(2) {
                    demosaic_row(raw, w, h, y, r0);
                    demosaic_row(raw, w, h, y + 1, r1);
                    for (o, p) in ys[y * stride..][..w].iter_mut().zip(r0.iter()) {
                        *o = luma(*p);
                    }
                    for (o, p) in ys[(y + 1) * stride..][..w].iter_mut().zip(r1.iter()) {
                        *o = luma(*p);
                    }
                    let uv = &mut uvs[y / 2 * stride..][..w];
                    for ((o, a), b) in
                        uv.chunks_exact_mut(2).zip(r0.chunks_exact(2)).zip(r1.chunks_exact(2))
                    {
                        let s = |c: usize| {
                            a[0][c] as i32 + a[1][c] as i32 + b[0][c] as i32 + b[1][c] as i32
                        };
                        (o[0], o[1]) = chroma(s(0), s(1), s(2), 2);
                    }
                }
            }
            PixelFormat::Yuy2 => {
                for y in 0..h {
                    demosaic_row(raw, w, h, y, r0);
                    let line = &mut dst[y * stride..][..w * 2];
                    for (o, a) in line.chunks_exact_mut(4).zip(r0.chunks_exact(2)) {
                        let s = |c: usize| a[0][c] as i32 + a[1][c] as i32;
                        o[0] = luma(a[0]);
                        o[2] = luma(a[1]);
                        (o[1], o[3]) = chroma(s(0), s(1), s(2), 1);
                    }
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bayer(w: usize, h: usize, [r, g, b]: [u8; 3]) -> Vec<u8> {
        (0..w * h)
            .map(|i| match ((i / w) % 2, (i % w) % 2) {
                (0, 1) => r,
                (1, 0) => b,
                _ => g,
            })
            .collect()
    }

    #[test]
    fn flat_colours_convert_to_bt601() {
        // Reference values: studio-range BT.601 for R, G, B, white and black.
        for (rgb, yuv) in [
            ([255, 0, 0], [82, 90, 240]),
            ([0, 255, 0], [144, 54, 34]),
            ([0, 0, 255], [41, 240, 110]),
            ([255, 255, 255], [235, 128, 128]),
            ([0, 0, 0], [16, 128, 128]),
        ] {
            let raw = bayer(8, 4, rgb);
            let mut c = Converter::new(8, 4);
            let near = |a: u8, b: u8| a.abs_diff(b) <= 1;
            let mut nv = vec![0u8; 16 * 6];
            assert!(c.convert(&raw, PixelFormat::Nv12, &mut nv, 16));
            for y in 0..4 {
                assert!(nv[y * 16..][..8].iter().all(|v| near(*v, yuv[0])), "{rgb:?} {nv:?}");
                assert!(nv[y * 16 + 8..][..8].iter().all(|v| *v == 0), "wrote into padding");
            }
            for y in 4..6 {
                for uv in nv[y * 16..][..8].chunks(2) {
                    assert!(near(uv[0], yuv[1]) && near(uv[1], yuv[2]), "{rgb:?} {uv:?}");
                }
            }
            let mut yu = vec![0u8; 16 * 4];
            assert!(c.convert(&raw, PixelFormat::Yuy2, &mut yu, 16));
            for q in yu.chunks(4) {
                assert!(near(q[0], yuv[0]) && near(q[1], yuv[1]));
                assert!(near(q[2], yuv[0]) && near(q[3], yuv[2]));
            }
        }
    }

    #[test]
    fn rejects_short_buffers() {
        let mut c = Converter::new(8, 4);
        let raw = vec![0; 32];
        assert!(!c.convert(&raw, PixelFormat::Nv12, &mut [0; 47], 8));
        assert!(!c.convert(&raw[1..], PixelFormat::Nv12, &mut [0; 48], 8));
        assert!(!c.convert(&raw, PixelFormat::Yuy2, &mut [0; 64], 15));
    }
}
