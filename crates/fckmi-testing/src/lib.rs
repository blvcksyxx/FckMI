//! Test fixtures only. This crate is not linked into the production desktop application.
use fckmi_core::{ConnectionMode, Device};

pub fn fastboot_device(serial: &str, codename: &str) -> Device {
    Device {
        serial: serial.into(),
        manufacturer: None,
        model: None,
        codename: Some(codename.into()),
        soc: None,
        mode: ConnectionMode::Fastboot,
        bootloader_unlocked: Some(true),
    }
}
