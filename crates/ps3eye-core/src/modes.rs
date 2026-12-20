/// A resolution / frame-rate pair the sensor can produce natively.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Sensor CLKRC (0x11), sensor COM4 (0x0d), bridge clock (0xe5).
    pub(crate) clock: [u8; 3],
}

impl Mode {
    /// Size of one raw 8-bit Bayer frame.
    pub const fn raw_size(&self) -> usize {
        (self.width * self.height) as usize
    }

    pub fn find(width: u32, height: u32, fps: u32) -> Option<Mode> {
        MODES.iter().copied().find(|m| m.width == width && m.height == height && m.fps == fps)
    }
}

const fn vga(fps: u32, r11: u8, r0d: u8, re5: u8) -> Mode {
    Mode { width: 640, height: 480, fps, clock: [r11, r0d, re5] }
}
const fn qvga(fps: u32, r11: u8, r0d: u8, re5: u8) -> Mode {
    Mode { width: 320, height: 240, fps, clock: [r11, r0d, re5] }
}

/// The first entry is the default. Rates the Linux driver documents as corrupt
/// (VGA 83, QVGA 205 and 290) are left out: the right edge really is garbage.
pub const MODES: &[Mode] = &[
    vga(30, 0x04, 0x81, 0x02),
    vga(75, 0x01, 0x81, 0x02),
    vga(60, 0x00, 0x41, 0x04),
    vga(50, 0x01, 0x41, 0x02),
    vga(40, 0x02, 0xc1, 0x04),
    vga(25, 0x00, 0x01, 0x02),
    vga(20, 0x04, 0x41, 0x02),
    vga(15, 0x09, 0x81, 0x02),
    vga(10, 0x09, 0x41, 0x02),
    qvga(187, 0x01, 0x81, 0x02),
    qvga(150, 0x00, 0x41, 0x04),
    qvga(140, 0x02, 0xc1, 0x02),
    qvga(125, 0x01, 0x41, 0x02),
    qvga(100, 0x02, 0xc1, 0x04),
    qvga(94, 0x03, 0x81, 0x02),
    qvga(75, 0x04, 0x81, 0x02),
    qvga(60, 0x04, 0xc1, 0x04),
    qvga(50, 0x04, 0x41, 0x02),
    qvga(40, 0x06, 0x81, 0x03),
    qvga(30, 0x04, 0x41, 0x04),
    qvga(15, 0x18, 0x81, 0x02),
    qvga(10, 0x18, 0x41, 0x02),
];
