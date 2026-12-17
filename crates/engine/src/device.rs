//! What this computer can run the models on.
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use transcribe_cpp::{Backend, DeviceType};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Device {
    #[default]
    Gpu,
    Cpu,
}

impl Device {
    pub fn name(self) -> &'static str {
        match self {
            Self::Gpu => "GPU",
            Self::Cpu => "CPU",
        }
    }

    /// The one that's used when this one is chosen: it may not be here.
    pub fn here(self) -> Self {
        usable(self, devices())
    }

    /// What to ask the engine for.
    pub(crate) fn backend(self) -> Backend {
        backend(self.here(), cfg!(target_os = "macos"))
    }
}

/// The devices to choose from. The first time, it has the engine find them, which must happen before it's used.
pub fn devices() -> &'static [Device] {
    static HERE: LazyLock<&[Device]> = LazyLock::new(|| {
        if cfg!(target_os = "macos") {
            return &[Device::Gpu, Device::Cpu]; // every Mac has both, and they're part of the program
        }
        if let Err(e) = transcribe_cpp::init_backends_default() {
            eprintln!("the engine's libraries: {e}");
        }
        offered(&transcribe_cpp::devices().iter().map(|d| d.device_type).collect::<Vec<_>>())
    });
    *HERE
}

fn offered(found: &[DeviceType]) -> &'static [Device] {
    let gpu = found.iter().any(|d| matches!(d, DeviceType::Gpu | DeviceType::Igpu));
    if gpu { &[Device::Gpu, Device::Cpu] } else { &[Device::Cpu] }
}

fn usable(chosen: Device, here: &[Device]) -> Device {
    if here.contains(&chosen) { chosen } else { Device::Cpu }
}

fn backend(device: Device, mac: bool) -> Backend {
    match device {
        Device::Gpu if mac => Backend::Metal,
        // the best there is: a GPU that can't be started leaves its place to the processor
        Device::Gpu => Backend::Auto,
        Device::Cpu => Backend::Cpu,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gpu_is_offered_only_if_there_is_one() {
        assert_eq!(offered(&[DeviceType::Gpu, DeviceType::Cpu]), [Device::Gpu, Device::Cpu]);
        assert_eq!(offered(&[DeviceType::Cpu, DeviceType::Igpu]), [Device::Gpu, Device::Cpu]);
        assert_eq!(offered(&[DeviceType::Cpu]), [Device::Cpu]);
        assert_eq!(offered(&[DeviceType::Accel, DeviceType::Cpu]), [Device::Cpu]);
        // nothing was found, which loading a model will tell of
        assert_eq!(offered(&[]), [Device::Cpu]);
    }

    #[test]
    fn choosing_one_that_is_not_here_means_the_other() {
        assert_eq!(usable(Device::Gpu, &[Device::Cpu]), Device::Cpu);
        assert_eq!(usable(Device::Gpu, &[Device::Gpu, Device::Cpu]), Device::Gpu);
        assert_eq!(usable(Device::Cpu, &[Device::Gpu, Device::Cpu]), Device::Cpu);
    }

    #[test]
    fn the_engine_is_asked_for_what_each_system_has() {
        assert_eq!(backend(Device::Gpu, true), Backend::Metal);
        // a GPU that can't be started leaves its place to the CPU
        assert_eq!(backend(Device::Gpu, false), Backend::Auto);
        assert_eq!(backend(Device::Cpu, true), Backend::Cpu);
        assert_eq!(backend(Device::Cpu, false), Backend::Cpu);
    }

    #[test]
    fn this_computer_has_at_least_its_processor() {
        assert!(devices().contains(&Device::Cpu));
        assert!(transcribe_cpp::device_count() > 0, "the engine found none of its libraries");
        assert!(devices().contains(&Device::Gpu.here()));
    }
}
