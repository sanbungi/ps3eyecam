//! User-mode driver core for the PlayStation Eye (OV534 bridge + OV7725 sensor).
//!
//! The register sequences are derived from the Linux gspca `ov534` driver
//! (GPL-2.0-or-later) and from inspirit/PS3EYEDriver.

pub mod camera;
pub mod convert;
pub mod frame;
pub mod modes;
pub mod stream;
pub mod usb;

pub use camera::{Camera, Settings};
pub use convert::{Converter, PixelFormat};
pub use modes::{MODES, Mode};
pub use stream::{Event, Stream};

/// COM class of the media source DLL, and the name applications show.
pub const SOURCE_CLSID: windows::core::GUID =
    windows::core::GUID::from_u128(0x35ac8096_e5a4_458f_9d77_c1e9af895172);
pub const FRIENDLY_NAME: &str = "PS3 Eye Camera";
