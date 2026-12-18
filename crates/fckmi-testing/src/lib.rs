//! Test fixtures only. This crate is not linked into the production desktop application.
use fckmi_core::{ConnectionMode, Device};
use std::{collections::HashMap, sync::RwLock};

#[derive(Default)]
pub struct MockUsbBus {
    devices: RwLock<Vec<Device>>,
}

impl MockUsbBus {
    pub fn connect(&self, device: Device) {
        let mut devices = self.devices.write().expect("mock USB lock poisoned");
        devices.retain(|existing| existing.serial != device.serial);
        devices.push(device);
    }

    pub fn disconnect(&self, serial: &str) -> bool {
        let mut devices = self.devices.write().expect("mock USB lock poisoned");
        let previous_len = devices.len();
        devices.retain(|device| device.serial != serial);
        previous_len != devices.len()
    }

    pub fn enumerate(&self) -> Vec<Device> {
        self.devices.read().expect("mock USB lock poisoned").clone()
    }
}

#[derive(Default)]
pub struct MockEdlSession {
    gpt: Vec<fckmi_edl::EdlPartition>,
    backups: HashMap<String, Vec<u8>>,
}

impl MockEdlSession {
    pub fn new(gpt: Vec<fckmi_edl::EdlPartition>) -> Self {
        Self {
            gpt,
            backups: HashMap::new(),
        }
    }

    pub fn read_gpt(&self) -> &[fckmi_edl::EdlPartition] {
        &self.gpt
    }

    pub fn seed_backup(&mut self, partition: impl Into<String>, bytes: Vec<u8>) {
        self.backups.insert(partition.into(), bytes);
    }

    pub fn backup(&self, partition: &str) -> Option<&[u8]> {
        self.backups.get(partition).map(Vec::as_slice)
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_usb_bus_supports_multiple_devices_and_disconnects() {
        let bus = MockUsbBus::default();
        bus.connect(fastboot_device("mido-1", "mido"));
        bus.connect(fastboot_device("mido-2", "mido"));
        assert_eq!(bus.enumerate().len(), 2);
        assert!(bus.disconnect("mido-1"));
        assert!(!bus.disconnect("missing"));
        let remaining = bus.enumerate();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].serial, "mido-2");
    }

    #[test]
    fn mock_edl_session_exposes_gpt_and_seeded_backup_without_io() {
        let partition = fckmi_edl::EdlPartition {
            index: 1,
            name: "boot".into(),
            start_sector: 4096,
            size_bytes: 64 * 1024 * 1024,
        };
        let mut session = MockEdlSession::new(vec![partition.clone()]);
        session.seed_backup("boot", vec![0x5a, 0xa5]);
        assert_eq!(session.read_gpt(), &[partition]);
        assert_eq!(session.backup("boot"), Some(&[0x5a, 0xa5][..]));
        assert_eq!(session.backup("system"), None);
    }
}
