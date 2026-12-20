//! OV534 bridge and OV7725 sensor programming.

use crate::modes::Mode;
use crate::usb::UsbDevice;
use std::io;
use std::sync::Mutex;
use std::time::Duration;

const REG_ADDRESS: u16 = 0xf1;
const REG_SUBADDR: u16 = 0xf2;
const REG_WRITE: u16 = 0xf3;
const REG_READ: u16 = 0xf4;
const REG_OPERATION: u16 = 0xf5;
const REG_STATUS: u16 = 0xf6;
const OP_WRITE_3: u8 = 0x37;
const OP_WRITE_2: u8 = 0x33;
const OP_READ_2: u8 = 0xf9;

type Regs = &'static [(u8, u8)];

#[rustfmt::skip]
const BRIDGE_INIT: Regs = &[
    (0xe7, 0x3a), (0xf1, 0x42), (0x92, 0x01), (0x93, 0x18), (0x94, 0x10), (0x95, 0x10),
    (0xe2, 0x00), (0xe7, 0x3e), (0x96, 0x00), (0x97, 0x20), (0x97, 0x20), (0x97, 0x20),
    (0x97, 0x0a), (0x97, 0x3f), (0x97, 0x4a), (0x97, 0x20), (0x97, 0x15), (0x97, 0x0b),
    (0x8e, 0x40), (0x1f, 0x81), (0xc0, 0x50), (0xc1, 0x3c), (0xc2, 0x01), (0xc3, 0x01),
    (0x50, 0x89), (0x88, 0x08), (0x8d, 0x00), (0x8e, 0x00),
    (0x1c, 0x00),                             // V_FMT
    (0x1d, 0x00),                             // RAW8
    (0x1d, 0x02), (0x1d, 0x00),               // payload size: 0x200 * 4 = 2048
    (0x1d, 0x01), (0x1d, 0x2c), (0x1d, 0x00), // frame size: 0x12c00 * 4 = 640 * 480
    (0x1c, 0x0a),                             // V_CNTL0
    (0x1d, 0x08), (0x1d, 0x0e),               // UVC headers on
    (0x34, 0x05), (0xe3, 0x04), (0x89, 0x00), (0x76, 0x00), (0xe7, 0x2e), (0x31, 0xf9),
    (0x25, 0x42), (0x21, 0xf0), (0xe5, 0x04),
];

#[rustfmt::skip]
const SENSOR_INIT: Regs = &[
    (0x12, 0x80), (0x3d, 0x00), (0x12, 0x01), (0x11, 0x01), (0x14, 0x40), (0x15, 0x00),
    (0x63, 0xaa), (0x64, 0x87), (0x66, 0x00), (0x67, 0x02), (0x17, 0x26), (0x18, 0xa0),
    (0x19, 0x07), (0x1a, 0xf0), (0x29, 0xa0), (0x2a, 0x00), (0x2c, 0xf0), (0x20, 0x10),
    (0x4e, 0x0f), (0x3e, 0xf3), (0x0d, 0x41), (0x32, 0x00), (0x13, 0xf0), (0x22, 0x7f),
    (0x23, 0x03), (0x24, 0x40), (0x25, 0x30), (0x26, 0xa1), (0x2a, 0x00), (0x2b, 0x00),
    (0x13, 0xf7), (0x0c, 0xc0), (0x11, 0x00), (0x0d, 0x41), (0x8e, 0x00),
];

#[rustfmt::skip]
const BRIDGE_VGA: Regs = &[
    (0x1c, 0x00), (0x1d, 0x00), (0x1d, 0x02), (0x1d, 0x00), (0x1d, 0x01), (0x1d, 0x2c),
    (0x1d, 0x00), (0xc0, 0x50), (0xc1, 0x3c),
];
#[rustfmt::skip]
const SENSOR_VGA: Regs = &[
    (0x12, 0x01), (0x17, 0x26), (0x18, 0xa0), (0x19, 0x07), (0x1a, 0xf0), (0x29, 0xa0),
    (0x2c, 0xf0), (0x65, 0x20),
];
#[rustfmt::skip]
const BRIDGE_QVGA: Regs = &[
    (0x1c, 0x00), (0x1d, 0x00), (0x1d, 0x02), (0x1d, 0x00), (0x1d, 0x00), (0x1d, 0x4b),
    (0x1d, 0x00), (0xc0, 0x28), (0xc1, 0x1e),
];
#[rustfmt::skip]
const SENSOR_QVGA: Regs = &[
    (0x12, 0x41), (0x17, 0x3f), (0x18, 0x50), (0x19, 0x03), (0x1a, 0x78), (0x29, 0x50),
    (0x2c, 0x78), (0x65, 0x2f),
];

/// User-adjustable image controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub auto_exposure: bool,
    /// Exposure time as log2 seconds, like UVC cameras on Windows (-6 = 1/64 s).
    pub exposure: i32,
    /// Only effective while `auto_exposure` is on.
    pub auto_gain: bool,
    /// 0..=63
    pub gain: i32,
    pub auto_white_balance: bool,
    /// Approximate colour temperature in kelvin, used when auto is off.
    pub white_balance: i32,
    /// 0..=255
    pub brightness: i32,
    /// 0..=255, 32 is unity.
    pub contrast: i32,
    /// 0..=63
    pub sharpness: i32,
}

impl Settings {
    /// `const` so it can initialise statics.
    pub const DEFAULT: Settings = Settings {
        auto_exposure: true,
        exposure: -6,
        auto_gain: true,
        gain: 20,
        auto_white_balance: true,
        white_balance: 4600,
        brightness: 0,
        contrast: 32,
        sharpness: 0,
    };

    fn gain_is_auto(&self) -> bool {
        self.auto_exposure && self.auto_gain
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self::DEFAULT
    }
}

pub const EXPOSURE_RANGE: (i32, i32) = (-12, -3);
pub const WHITE_BALANCE_RANGE: (i32, i32) = (2800, 6500);

/// Exposure in sensor lines for a log2-seconds value, limited to one frame.
fn exposure_lines(log2: i32, mode: Mode) -> u16 {
    let lines_per_frame = if mode.width == 640 { 510.0 } else { 278.0 };
    let lines = 2f64.powi(log2) * mode.fps as f64 * lines_per_frame;
    lines.round().clamp(1.0, lines_per_frame - 8.0) as u16
}

/// The sensor's gain register: 4 fractional bits, then one bit per doubling.
fn gain_register(gain: i32) -> u8 {
    let g = gain.clamp(0, 63) as u8;
    (g & 0x0f) | [0x00, 0x30, 0x70, 0xf0][(g >> 4) as usize]
}

/// Red and blue channel gains for an approximate colour temperature.
fn white_balance_gains(kelvin: i32) -> (u8, u8) {
    let (lo, hi) = WHITE_BALANCE_RANGE;
    let t = (kelvin.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32;
    let lerp = |a: f32, b: f32| (a + (b - a) * t).round() as u8;
    (lerp(64.0, 112.0), lerp(144.0, 64.0))
}

pub struct Camera {
    usb: UsbDevice,
    mode: Mode,
    /// Settings last written; the lock also serialises sensor (SCCB) access.
    applied: Mutex<Option<Settings>>,
}

impl Camera {
    /// Opens the first camera, resets it and programs `mode`, without streaming.
    pub fn open(mode: Mode) -> io::Result<Camera> {
        let cam = Camera { usb: UsbDevice::open_first()?, mode, applied: Mutex::new(None) };
        cam.init()?;
        Ok(cam)
    }

    pub fn usb(&self) -> &UsbDevice {
        &self.usb
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    fn init(&self) -> io::Result<()> {
        self.usb.write_reg(0xe7, 0x3a)?;
        self.usb.write_reg(0xe0, 0x08)?;
        std::thread::sleep(Duration::from_millis(100));
        self.usb.write_reg(REG_ADDRESS, 0x42)?;
        self.sensor_write(0x12, 0x80)?;
        std::thread::sleep(Duration::from_millis(10));
        self.sensor_read(0x0a)?; // the first read after a reset is stale
        let hi = self.sensor_read(0x0a)?;
        self.sensor_read(0x0b)?;
        let id = u16::from_be_bytes([hi, self.sensor_read(0x0b)?]);
        if id & 0xfff0 != 0x7720 {
            return Err(io::Error::other(format!("unexpected sensor id {id:#06x}")));
        }
        self.bridge_seq(BRIDGE_INIT)?;
        self.sensor_seq(SENSOR_INIT)?;
        self.usb.write_reg(0xe0, 0x09)?;
        self.set_led(false)
    }

    /// Programs resolution, rate and controls, then starts the bulk stream.
    pub fn start(&self, settings: &Settings) -> io::Result<()> {
        let (bridge, sensor) = if self.mode.width == 640 {
            (BRIDGE_VGA, SENSOR_VGA)
        } else {
            (BRIDGE_QVGA, SENSOR_QVGA)
        };
        self.bridge_seq(bridge)?;
        self.sensor_seq(sensor)?;
        let [r11, r0d, re5] = self.mode.clock;
        self.sensor_write(0x11, r11)?;
        self.sensor_write(0x0d, r0d)?;
        self.usb.write_reg(0xe5, re5)?;
        self.apply(settings)?;
        self.set_led(true)?;
        self.usb.reset_pipe();
        self.usb.write_reg(0xe0, 0x00)
    }

    pub fn stop(&self) -> io::Result<()> {
        self.usb.write_reg(0xe0, 0x09)?;
        self.set_led(false)
    }

    /// Writes the controls that differ from what the sensor already has.
    pub fn apply(&self, s: &Settings) -> io::Result<()> {
        let mut applied = self.applied.lock().unwrap_or_else(|e| e.into_inner());
        // Taken, so that a failed write below leaves the state as "unknown".
        let old = applied.take();
        let changed = |f: fn(&Settings) -> i32| old.as_ref().map(f) != Some(f(s));

        let exposure_mode = changed(|s| s.auto_exposure as i32);
        let gain_mode = changed(|s| s.gain_is_auto() as i32);
        let wb_mode = changed(|s| s.auto_white_balance as i32);
        if exposure_mode || gain_mode || wb_mode {
            let bits = (s.gain_is_auto() as u8) << 2
                | (s.auto_white_balance as u8) << 1
                | s.auto_exposure as u8;
            self.sensor_write(0x13, 0xf0 | bits)?;
            let dsp = self.sensor_read(0x64)?;
            self.sensor_write(0x64, if s.gain_is_auto() { dsp | 0x03 } else { dsp & 0xfc })?;
            self.sensor_write(0x63, if s.auto_white_balance { 0xe0 } else { 0xaa })?;
        }
        if !s.auto_exposure && (exposure_mode || changed(|s| s.exposure)) {
            let [hi, lo] = exposure_lines(s.exposure, self.mode).to_be_bytes();
            self.sensor_write(0x08, hi)?;
            self.sensor_write(0x10, lo)?;
        }
        if !s.gain_is_auto() && (gain_mode || changed(|s| s.gain)) {
            self.sensor_write(0x00, gain_register(s.gain))?;
        }
        if !s.auto_white_balance && (wb_mode || changed(|s| s.white_balance)) {
            let (red, blue) = white_balance_gains(s.white_balance);
            self.sensor_write(0x01, blue)?;
            self.sensor_write(0x02, red)?;
        }
        if changed(|s| s.brightness) {
            self.sensor_write(0x9b, s.brightness.clamp(0, 255) as u8)?;
        }
        if changed(|s| s.contrast) {
            self.sensor_write(0x9c, s.contrast.clamp(0, 255) as u8)?;
        }
        if changed(|s| s.sharpness) {
            let v = s.sharpness.clamp(0, 63) as u8;
            self.sensor_write(0x91, v)?;
            self.sensor_write(0x8e, v)?;
        }
        *applied = Some(*s);
        Ok(())
    }

    fn set_led(&self, on: bool) -> io::Result<()> {
        let dir = self.usb.read_reg(0x21)?;
        self.usb.write_reg(0x21, dir | 0x80)?;
        let out = self.usb.read_reg(0x23)?;
        self.usb.write_reg(0x23, if on { out | 0x80 } else { out & !0x80 })?;
        if !on {
            self.usb.write_reg(0x21, dir & !0x80)?;
        }
        Ok(())
    }

    fn bridge_seq(&self, regs: Regs) -> io::Result<()> {
        regs.iter().try_for_each(|&(r, v)| self.usb.write_reg(r as u16, v))
    }

    fn sensor_seq(&self, regs: Regs) -> io::Result<()> {
        regs.iter().try_for_each(|&(r, v)| self.sensor_write(r, v))
    }

    fn sccb_wait(&self) -> io::Result<()> {
        for _ in 0..5 {
            match self.usb.read_reg(REG_STATUS)? {
                0x00 => return Ok(()),
                0x04 => break,
                _ => {}
            }
        }
        Err(io::Error::other("sensor bus (SCCB) transaction failed"))
    }

    fn sensor_write(&self, reg: u8, val: u8) -> io::Result<()> {
        self.usb.write_reg(REG_SUBADDR, reg)?;
        self.usb.write_reg(REG_WRITE, val)?;
        self.usb.write_reg(REG_OPERATION, OP_WRITE_3)?;
        self.sccb_wait()
    }

    fn sensor_read(&self, reg: u8) -> io::Result<u8> {
        self.usb.write_reg(REG_SUBADDR, reg)?;
        self.usb.write_reg(REG_OPERATION, OP_WRITE_2)?;
        self.sccb_wait()?;
        self.usb.write_reg(REG_OPERATION, OP_READ_2)?;
        self.sccb_wait()?;
        self.usb.read_reg(REG_READ)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposure_is_physical_time_and_bounded() {
        let vga30 = Mode::find(640, 480, 30).unwrap();
        let vga60 = Mode::find(640, 480, 60).unwrap();
        // The same shutter time needs twice the lines at twice the rate.
        assert!(exposure_lines(-7, vga30).abs_diff(120) <= 1);
        assert!(exposure_lines(-7, vga60).abs_diff(239) <= 1);
        assert_eq!(exposure_lines(0, vga30), 502);
        assert!(exposure_lines(-13, vga30) >= 1);
    }

    #[test]
    fn gain_is_monotonic() {
        // Real gain: (1 + low/16) * 2^(number of high bits)
        let real = |r: u8| (16 + (r & 15) as u32) << (r >> 4).count_ones();
        let g: Vec<u32> = (0..64).map(|g| real(gain_register(g))).collect();
        assert!(g.windows(2).all(|w| w[0] < w[1]), "{g:?}");
    }
}
