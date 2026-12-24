//! Typed access to the channels that code reads by name, as Sam's `MetricTrait`: a type per
//! channel, so that a misspelled channel doesn't compile.
//!
//! ```
//! # use dronerefly_model::{Flight, typed::HeightAboveTakeoff};
//! # fn show(log: &Flight) {
//! let height = log.typed::<HeightAboveTakeoff>();
//! # }
//! ```

use crate::{Angle, BatteryChannel, BatteryId, Channel, Flight, States, Values};

/// A sampled channel known at compile time
pub trait Sampled {
    const CHANNEL: Channel;
}

/// A state channel known at compile time
pub trait State {
    const CHANNEL: Channel;
}

macro_rules! channels {
    ($trait:ident: $($name:ident => $channel:expr),* $(,)?) => {
        $(
            #[doc = concat!("`", stringify!($channel), "`")]
            pub struct $name;
            impl $trait for $name {
                const CHANNEL: Channel = $channel;
            }
        )*
    };
}

channels! { Sampled:
    Latitude => Channel::Latitude,
    Longitude => Channel::Longitude,
    HeightAboveTakeoff => Channel::HeightAboveTakeoff,
    AltitudeMsl => Channel::AltitudeMsl,
    HorizontalSpeed => Channel::HorizontalSpeed,
    VerticalSpeed => Channel::VerticalSpeed,
    Yaw => Channel::Attitude(Angle::Yaw),
    Pitch => Channel::Attitude(Angle::Pitch),
    Roll => Channel::Attitude(Angle::Roll),
    DistanceToHome => Channel::DistanceToHome,
    ChargeLevel => Channel::Battery(BatteryId::Total, BatteryChannel::ChargeLevel),
    BatteryVoltage => Channel::Battery(BatteryId::Total, BatteryChannel::Voltage),
}

channels! { State:
    FlightMode => Channel::FlightMode,
    MotorsOn => Channel::MotorsOn,
    OnGround => Channel::OnGround,
}

impl Flight {
    pub fn typed<C: Sampled>(&self) -> Option<&Values> {
        self.values(C::CHANNEL)
    }

    pub fn state<C: State>(&self) -> Option<&States> {
        self.states(C::CHANNEL)
    }
}
