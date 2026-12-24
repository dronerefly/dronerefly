//! The kind of log a flight comes from, for what to show of it: a camera drone's, an FPV quad's
//! flight controller, an autopilot's, or another

use serde::{Deserialize, Serialize};

use crate::LogMeta;

/// What a flight is about, from the format of its log
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogKind {
    /// The picture, the smart battery, the GPS and the obstacles: DJI, Litchi, Airdata,
    /// DroneDeploy, Parrot, Autel
    CameraDrone,
    /// The PID loop, the noise and the motors of a racing or freestyle quad, often without a GPS:
    /// Betaflight and INAV, even on a wing, as their logs are Blackbox's
    Fpv,
    /// The mission, the estimator and the vibrations: ArduPilot and PX4
    Autopilot,
    /// Any other log
    Other,
}

impl LogKind {
    pub const ALL: [LogKind; 4] = [
        LogKind::CameraDrone,
        LogKind::Fpv,
        LogKind::Autopilot,
        LogKind::Other,
    ];

    /// Of a log, by the format its importer names: a flight file keeps its first log's
    pub fn of(meta: &LogMeta) -> LogKind {
        LogKind::of_format(&meta.source.format)
    }

    /// Of a format, as its importer names it
    pub fn of_format(format: &str) -> LogKind {
        match format {
            "DJI flight record" | "Litchi CSV" | "Airdata CSV" | "DroneDeploy log"
            | "Parrot flight" | "Autel flight log" => LogKind::CameraDrone,
            "Blackbox log" => LogKind::Fpv,
            "ArduPilot log" | "PX4 log" => LogKind::Autopilot,
            _ => LogKind::Other,
        }
    }
}
