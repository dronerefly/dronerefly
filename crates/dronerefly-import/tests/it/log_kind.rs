//! The kind of each importer's logs, and of a flight file, its first log's

use dronerefly_import::importers;
use dronerefly_model::LogKind;

use crate::fixtures::import;

#[test]
fn each_importer_gives_the_kind_of_its_logs() {
    for importer in importers() {
        let expected = match importer.format() {
            "DJI flight record" | "Litchi CSV" | "Airdata CSV" | "DroneDeploy log"
            | "Parrot flight" | "Autel flight log" => LogKind::CameraDrone,
            "Blackbox log" => LogKind::Fpv,
            "ArduPilot log" | "PX4 log" => LogKind::Autopilot,
            "GUTMA flight log" | "DroneRefly flight file" => LogKind::Other,
            other => panic!("{other}: a kind to choose"),
        };
        assert_eq!(LogKind::of_format(importer.format()), expected);
    }
    // A flight file is read with its first log's metadata
    let flight = import("v11_spark");
    let file = dronerefly_parquet::write(&flight).unwrap();
    let again = dronerefly_parquet::read(&file).unwrap();
    assert_eq!(LogKind::of(&again.meta), LogKind::CameraDrone);
}
