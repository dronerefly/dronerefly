//! The kind of each importer's logs, and of a flight file, its first log's

use dronerefly_import::importers;
use dronerefly_model::LogKind;

use crate::fixtures::import;

#[test]
fn each_importer_gives_the_kind_of_its_logs() {
    for importer in importers() {
        let expected = match importer.id() {
            "dji" | "litchi" | "airdata" | "dronedeploy" | "parrot" | "autel" => {
                LogKind::CameraDrone
            }
            "blackbox" => LogKind::Fpv,
            "ardupilot" | "px4" => LogKind::Autopilot,
            "gutma" | "refly" => LogKind::Other,
            other => panic!("{other}: a kind to choose"),
        };
        assert_eq!(LogKind::of_format(importer.id()), expected);
    }
    // A flight file is read with its first log's metadata
    let flight = import("v11_spark");
    let file = dronerefly_format::write(&flight).unwrap();
    let again = dronerefly_format::read(&file).unwrap();
    assert_eq!(LogKind::of(&again.meta), LogKind::CameraDrone);
}
