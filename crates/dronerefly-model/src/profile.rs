//! The kind of log a flight comes from, for what to show of it: a camera drone's, an FPV quad's
//! flight controller, an autopilot's, or another

use serde::{Deserialize, Serialize};

use crate::LogMeta;

/// What a flight is about, from the format of its log: each has the layouts of its own
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Profile {
    /// The picture, the smart battery, the GPS and the obstacles: DJI, Litchi, Airdata,
    /// DroneDeploy, Parrot
    CameraDrone,
    /// The PID loop, the noise and the motors of a racing or freestyle quad, often without a GPS:
    /// Betaflight and INAV, even on a wing, as their logs are Blackbox's
    Fpv,
    /// The mission, the estimator and the vibrations: ArduPilot
    Autopilot,
    /// Any other log with positions
    Other,
}

impl Profile {
    pub const ALL: [Profile; 4] = [
        Profile::CameraDrone,
        Profile::Fpv,
        Profile::Autopilot,
        Profile::Other,
    ];

    /// Of a log, by the format its importer names: a flight file keeps its first log's
    pub fn of(meta: &LogMeta) -> Profile {
        Profile::of_format(&meta.source.format)
    }

    /// Of a format, as its importer names it
    pub fn of_format(format: &str) -> Profile {
        match format {
            "DJI flight record" | "Litchi CSV" | "Airdata CSV" | "DroneDeploy log"
            | "Parrot flight" => Profile::CameraDrone,
            "Blackbox log" => Profile::Fpv,
            "ArduPilot log" => Profile::Autopilot,
            _ => Profile::Other,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Profile::CameraDrone => "Camera drone",
            Profile::Fpv => "FPV",
            Profile::Autopilot => "Autopilot",
            Profile::Other => "Other",
        }
    }
}
