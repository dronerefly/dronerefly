use dronerefly_format::FileError;

/// Why a flight couldn't be written
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ExportError {
    #[error(transparent)]
    Refly(#[from] FileError),
    #[error("the KML can't be written: {0}")]
    Kml(String),
    #[error("the CSV can't be written: {0}")]
    Csv(String),
}

impl From<csv::Error> for ExportError {
    fn from(error: csv::Error) -> Self {
        ExportError::Csv(error.to_string())
    }
}

impl From<kml::Error> for ExportError {
    fn from(error: kml::Error) -> Self {
        ExportError::Kml(error.to_string())
    }
}
