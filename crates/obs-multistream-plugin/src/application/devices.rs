//! Map stable, opaque IDs to selectors observed locally for this discovery pass.
use obs_multistream_destinations::{Encoder, wire::HardwareDevice};
use std::collections::HashSet;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum Selector {
    Nvenc(u8),
    Vaapi(String),
}

pub struct NativeDevice {
    pub public: HardwareDevice,
    selector: Selector,
}

impl NativeDevice {
    pub fn checked(public: HardwareDevice, raw: &str) -> Option<Self> {
        if !public.valid() {
            return None;
        }
        let selector = match public.encoder {
            Encoder::Nvenc => {
                let ordinal = raw.parse::<u8>().ok()?;
                (raw == ordinal.to_string()).then_some(Selector::Nvenc(ordinal))?
            }
            Encoder::Vaapi => {
                let suffix = raw.strip_prefix("/dev/dri/renderD")?;
                let node = suffix.parse::<u16>().ok()?;
                (node >= 128 && suffix == node.to_string())
                    .then(|| Selector::Vaapi(raw.to_owned()))?
            }
            _ => return None,
        };
        Some(Self { public, selector })
    }
}

#[derive(Default)]
pub struct Inventory(Vec<NativeDevice>);

#[derive(Debug, PartialEq, Eq)]
pub struct InvalidDevices;

impl Inventory {
    /// Publish a complete observation or invalidate the entire backend. Never retain a stale
    /// slot when a refresh reports ambiguous or duplicate device identifiers.
    pub fn replace(
        &mut self,
        encoder: Encoder,
        devices: Vec<NativeDevice>,
    ) -> Result<(), InvalidDevices> {
        self.0.retain(|item| item.public.encoder != encoder);
        let mut ids = HashSet::new();
        let mut selectors = HashSet::new();
        if devices.len() > 32
            || devices.iter().any(|item| {
                item.public.encoder != encoder
                    || !ids.insert(&item.public.id)
                    || !selectors.insert(&item.selector)
            })
        {
            return Err(InvalidDevices);
        }
        self.0.extend(devices);
        Ok(())
    }

    pub fn select(&self, encoder: Encoder, id: &str) -> Option<&Selector> {
        self.0
            .iter()
            .find(|d| d.public.encoder == encoder && d.public.id == id)
            .map(|d| &d.selector)
    }

    pub fn public(&self) -> Vec<HardwareDevice> {
        self.0.iter().map(|d| d.public.clone()).collect()
    }
}
