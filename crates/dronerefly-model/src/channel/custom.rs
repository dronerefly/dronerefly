//! The channels of a later version, or of another program: read with the name and the unit their
//! file gives them, shown and written back as they came.

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use serde::Serialize;

use super::{Channel, ChannelKind};

/// Bytes of an id, a label or a unit at most: a file can't fill the menus with its own
const MAX_TEXT: usize = 64;
/// Custom channels at most in a run of the program, all files together, as they are never freed
const MAX_CHANNELS: usize = 4096;

/// What a file says of a channel this version doesn't know
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct CustomChannel {
    id: String,
    label: String,
    unit: String,
    kind: ChannelKind,
}

impl CustomChannel {
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Name shown to people
    pub fn label(&self) -> &str {
        &self.label
    }

    /// The unit the values are in, empty without one
    pub fn unit(&self) -> &str {
        &self.unit
    }

    pub fn kind(&self) -> ChannelKind {
        self.kind
    }
}

/// Why a custom channel is refused
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CustomError {
    #[error("`{0}` is not an id: lower case letters, digits and `_`, 64 at most")]
    Id(String),
    #[error("`{0}` is a channel already known")]
    Known(String),
    #[error("the label or the unit of `{0}` is too long")]
    TooLong(String),
    #[error("too many unknown channels")]
    TooMany,
}

impl Channel {
    /// A channel this version doesn't know, whose id [`Channel::from_id`] gives nothing for. The
    /// same description gives the same channel.
    pub fn custom(
        id: &str,
        label: &str,
        unit: &str,
        kind: ChannelKind,
    ) -> Result<Channel, CustomError> {
        // Shared by all the flights, for a channel to stay a small value to copy
        static CHANNELS: Mutex<BTreeSet<&'static CustomChannel>> = Mutex::new(BTreeSet::new());

        let valid = !id.is_empty()
            && id.len() <= MAX_TEXT
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
        if !valid {
            return Err(CustomError::Id(id.chars().take(MAX_TEXT).collect()));
        }
        if Channel::from_id(id).is_some() {
            return Err(CustomError::Known(id.to_owned()));
        }
        if super::ids::ABANDONED.contains(&id) {
            return Err(CustomError::Known(id.to_owned()));
        }
        if label.len() > MAX_TEXT || unit.len() > MAX_TEXT {
            return Err(CustomError::TooLong(id.to_owned()));
        }
        let channel = CustomChannel {
            id: id.to_owned(),
            label: if label.is_empty() { id } else { label }.to_owned(),
            unit: unit.to_owned(),
            kind,
        };
        let mut channels = CHANNELS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = channels.get(&channel) {
            return Ok(Channel::Custom(known));
        }
        if channels.len() >= MAX_CHANNELS {
            return Err(CustomError::TooMany);
        }
        let channel: &'static CustomChannel = Box::leak(Box::new(channel));
        channels.insert(channel);
        Ok(Channel::Custom(channel))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Quantity;

    #[test]
    fn an_unknown_channel_keeps_its_name_and_unit() {
        let radar = || Channel::custom("radar_height", "Radar height", "m", ChannelKind::Sampled);
        let channel = radar().unwrap();
        assert_eq!(channel, radar().unwrap());
        assert_eq!(channel.id(), "radar_height");
        assert_eq!(channel.label(), "Radar height");
        let info = channel.info();
        assert_eq!((info.quantity, info.unit), (Quantity::Other, "m"));
        assert_eq!(info.kind, ChannelKind::Sampled);

        let state = Channel::custom("radar_mode", "", "", ChannelKind::State).unwrap();
        assert_eq!(state.label(), "radar_mode");
        assert_eq!(state.info().kind, ChannelKind::State);
    }

    #[test]
    fn records_of_their_own_and_abandoned_ids() {
        let targets = Channel::custom("targets", "Targets", "", ChannelKind::Records).unwrap();
        assert_eq!(targets.info().kind, ChannelKind::Records);
        let abandoned = Channel::custom("traffic_count", "", "", ChannelKind::Sampled);
        assert_eq!(abandoned, Err(CustomError::Known("traffic_count".into())));
    }

    #[test]
    fn a_wrong_description_is_refused() {
        let custom = |id: &str, label: &str| Channel::custom(id, label, "", ChannelKind::Sampled);
        assert!(matches!(custom("", ""), Err(CustomError::Id(_))));
        assert!(matches!(
            custom("Radar height", ""),
            Err(CustomError::Id(_))
        ));
        assert!(matches!(custom("latitude", ""), Err(CustomError::Known(_))));
        assert!(matches!(
            custom("battery_2_voltage", ""),
            Err(CustomError::Known(_))
        ));
        assert!(matches!(
            custom("radar", &"x".repeat(65)),
            Err(CustomError::TooLong(_))
        ));
    }
}
