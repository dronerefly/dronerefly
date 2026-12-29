//! The ground under a flight, from the elevation tiles under its track.

use std::sync::Arc;

use dronerefly_flight_map::Ground;
use dronerefly_map::TileServer;
use dronerefly_model::Flight;

use crate::tiles::{Bell, Host};

/// The channels of the ground under a flight, once its tiles came: its height, that of the aircraft
/// above it, and the altitude where the log has none. None without a position, or a network.
pub async fn under(flight: &Arc<Flight>) -> Option<Arc<Flight>> {
    let bell = Arc::new(Bell::default());
    let host = Host::shared(bell.clone());
    let mut ground = Ground::new(host, Some(TileServer::mapterhorn()));
    loop {
        let channels = ground.update(Some(flight));
        if channels.is_some() || !ground.is_loading() {
            return channels;
        }
        // One of them came
        bell.heard().await;
    }
}
