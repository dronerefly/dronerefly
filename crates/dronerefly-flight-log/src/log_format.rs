/// A format of logs, to open a file without guessing its own
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LogFormat {
    /// The flight records of DJI's apps (`.txt`)
    Dji,
    /// The logs of ArduPilot (`.bin`, `.log`)
    ArduPilot,
    /// The logs of PX4 (`.ulg`)
    Px4,
    /// The Blackbox logs of Betaflight and INAV (`.bbl`, `.bfl`)
    Blackbox,
    Litchi,
    Airdata,
    DroneDeploy,
    Parrot,
    /// The logs of Autel's apps (`autel_*`)
    Autel,
    /// The exchange format of GUTMA (`.gutma`)
    Gutma,
    /// The flight file (`.refly`)
    Refly,
}

impl LogFormat {
    pub const ALL: [LogFormat; 11] = [
        LogFormat::Dji,
        LogFormat::ArduPilot,
        LogFormat::Px4,
        LogFormat::Blackbox,
        LogFormat::Litchi,
        LogFormat::Airdata,
        LogFormat::DroneDeploy,
        LogFormat::Parrot,
        LogFormat::Autel,
        LogFormat::Gutma,
        LogFormat::Refly,
    ];

    /// Its name in code, the same in JavaScript: never changed
    pub fn id(self) -> &'static str {
        match self {
            LogFormat::Dji => "dji",
            LogFormat::ArduPilot => "ardupilot",
            LogFormat::Px4 => "px4",
            LogFormat::Blackbox => "blackbox",
            LogFormat::Litchi => "litchi",
            LogFormat::Airdata => "airdata",
            LogFormat::DroneDeploy => "dronedeploy",
            LogFormat::Parrot => "parrot",
            LogFormat::Autel => "autel",
            LogFormat::Gutma => "gutma",
            LogFormat::Refly => "refly",
        }
    }

    pub fn from_id(id: &str) -> Option<LogFormat> {
        LogFormat::ALL.into_iter().find(|format| format.id() == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_importer_has_its_format() {
        let importers = dronerefly_import::importers();
        let mut read: Vec<_> = importers.iter().map(|importer| importer.id()).collect();
        let mut formats: Vec<_> = LogFormat::ALL.iter().map(|format| format.id()).collect();
        read.sort_unstable();
        formats.sort_unstable();
        assert_eq!(read, formats);
    }
}
