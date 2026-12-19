//! The profile of each importer's logs, and of a flight file, its first log's

use dronerefly_import::importers;
use dronerefly_model::Profile;

use crate::fixtures::import;

#[test]
fn each_importer_gives_the_profile_of_its_logs() {
    for importer in importers() {
        let expected = match importer.format() {
            "DJI flight record" | "Litchi CSV" | "Airdata CSV" | "DroneDeploy log"
            | "Parrot flight" => Profile::CameraDrone,
            "Blackbox log" => Profile::Fpv,
            "ArduPilot log" => Profile::Autopilot,
            "GUTMA flight log" | "DroneRefly flight file" => Profile::Other,
            other => panic!("{other}: a profile to choose"),
        };
        assert_eq!(Profile::of_format(importer.format()), expected);
    }
    // A flight file is read with its first log's metadata
    let flight = import("v11_spark");
    let file = dronerefly_parquet::write(&flight).unwrap();
    let again = dronerefly_parquet::read(&file).unwrap();
    assert_eq!(Profile::of(&again.meta), Profile::CameraDrone);
}
