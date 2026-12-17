use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeviceKind {
    Mouse,
    Headset,
    Gamepad,
    Keyboard,
    Speaker,
    Phone,
    Bluetooth,
    Laptop,
    Ups,
}

impl DeviceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DeviceKind::Mouse => "mouse",
            DeviceKind::Headset => "headset",
            DeviceKind::Gamepad => "gamepad",
            DeviceKind::Keyboard => "keyboard",
            DeviceKind::Speaker => "speaker",
            DeviceKind::Phone => "phone",
            DeviceKind::Bluetooth => "bluetooth",
            DeviceKind::Laptop => "laptop",
            DeviceKind::Ups => "ups",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "mouse" => Some(DeviceKind::Mouse),
            "headset" => Some(DeviceKind::Headset),
            "gamepad" => Some(DeviceKind::Gamepad),
            "keyboard" => Some(DeviceKind::Keyboard),
            "speaker" => Some(DeviceKind::Speaker),
            "phone" => Some(DeviceKind::Phone),
            "bluetooth" => Some(DeviceKind::Bluetooth),
            "laptop" => Some(DeviceKind::Laptop),
            "ups" => Some(DeviceKind::Ups),
            _ => None,
        }
    }

    pub fn cycle_user_kind(self) -> Self {
        match self {
            DeviceKind::Mouse => DeviceKind::Headset,
            DeviceKind::Headset => DeviceKind::Keyboard,
            DeviceKind::Keyboard => DeviceKind::Gamepad,
            DeviceKind::Gamepad => DeviceKind::Speaker,
            DeviceKind::Speaker => DeviceKind::Phone,
            DeviceKind::Phone => DeviceKind::Bluetooth,
            DeviceKind::Bluetooth | DeviceKind::Laptop | DeviceKind::Ups => DeviceKind::Mouse,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionType {
    Wireless24G,
    Bluetooth,
    Usb,
    Internal,
    PhoneLink,
}

impl ConnectionType {
    pub fn label(self) -> &'static str {
        match self {
            ConnectionType::Wireless24G => "2.4 GHz",
            ConnectionType::Bluetooth => "Bluetooth",
            ConnectionType::Usb => "USB",
            ConnectionType::Internal => "Internal",
            ConnectionType::PhoneLink => "Phone Link",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargeStatus {
    Discharging,
    Charging,
    Full,
    Sleeping,
    Disconnected,
    Paused,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryEta {
    /// Calibrated from observed live discharge rate (EMA)
    Measured(u32),
    /// Initial baseline estimate before first live discharge measurement
    Estimated(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BatteryParts {
    pub left: Option<(u8, bool)>,
    pub right: Option<(u8, bool)>,
    pub case: Option<(u8, bool)>,
}

impl BatteryParts {
    pub fn lowest_earbud(self) -> Option<(u8, bool)> {
        [self.left, self.right]
            .into_iter()
            .flatten()
            .min_by_key(|&(level, charging)| (level, charging))
    }
}

#[derive(Debug, Clone)]
pub struct DeviceBattery {
    /// Stable unique identifier (used for pinning, low-battery notifications, multi-icon IDs)
    pub id: String,
    pub name: String,
    pub kind: DeviceKind,
    pub connection: ConnectionType,
    /// Battery percentage 0..=100 (None if connected device reports no battery level)
    pub percent: Option<u8>,
    pub status: ChargeStatus,
    /// Optional ContainerId GUID string for cross-provider deduplication (e.g., DualSense HID + BT)
    pub container_id: Option<String>,
    /// Estimated remaining battery time while discharging (None when unknown/charging)
    pub eta_minutes: Option<BatteryEta>,
    /// Minutes elapsed since last unplugged from charging/full (None when unknown)
    pub since_charge_mins: Option<u32>,
    /// Recent battery percentage samples (up to 12) for mini sparkline visualization
    pub history_points: Vec<u8>,
    pub battery_parts: Option<BatteryParts>,
    pub last_seen: Instant,
}

impl DeviceBattery {
    pub fn has_stable_identity(&self) -> bool {
        is_persistent_device_id(&self.id)
    }

    pub fn is_charging(&self) -> bool {
        matches!(self.status, ChargeStatus::Charging)
    }

    pub fn is_inactive(&self) -> bool {
        matches!(
            self.status,
            ChargeStatus::Sleeping | ChargeStatus::Disconnected | ChargeStatus::Paused
        )
    }

    pub fn is_sleeping(&self) -> bool {
        matches!(self.status, ChargeStatus::Sleeping)
    }
}

// XInput only exposes a controller slot. Another controller can reuse it.
pub fn is_persistent_device_id(id: &str) -> bool {
    !id.starts_with("xinput:")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tied_earbud_levels_prefer_the_side_that_is_not_charging() {
        let parts = BatteryParts {
            left: Some((20, true)),
            right: Some((20, false)),
            case: None,
        };
        assert_eq!(parts.lowest_earbud(), Some((20, false)));
        assert_eq!(
            BatteryParts {
                left: parts.right,
                right: parts.left,
                case: None
            }
            .lowest_earbud(),
            Some((20, false))
        );
    }
}
