use dji_log_parser::frame::Frame;
use dji_log_parser::record::Record;
use dji_log_parser::DJILog;
use dronerefly_model::FlightLog;

use crate::{write_file, Cli, ExportResult, Exporter};

/// The whole flight in a flight file
pub struct ReflyExporter;

impl Exporter for ReflyExporter {
    fn export(
        &self,
        _parser: &DJILog,
        _records: &[Record],
        _frames: &[Frame],
        flight: &FlightLog,
        args: &Cli,
    ) -> ExportResult {
        if let Some(path) = &args.refly {
            write_file(path, &dronerefly_export::refly(flight)?)?;
        }
        Ok(())
    }
}
