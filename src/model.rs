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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionType {
    Wireless24G,
    Bluetooth,
    Usb,
    Internal,
}

impl ConnectionType {
    pub fn label(self) -> &'static str {
        match self {
            ConnectionType::Wireless24G => "2.4 GHz",
            ConnectionType::Bluetooth => "Bluetooth",
            ConnectionType::Usb => "USB",
            ConnectionType::Internal => "Internal",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargeStatus {
    Discharging,
    Charging,
    Full,
    Sleeping,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BatteryEta {
    /// Calibrated from observed live discharge rate (EMA)
    Measured(u32),
    /// Initial baseline estimate before first live discharge measurement
    Estimated(u32),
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
    pub last_seen: Instant,
}

impl DeviceBattery {
    pub fn is_charging(&self) -> bool {
        matches!(self.status, ChargeStatus::Charging)
    }

    pub fn is_sleeping(&self) -> bool {
        matches!(self.status, ChargeStatus::Sleeping)
    }
}
