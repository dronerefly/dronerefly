//! Flight logs read in JavaScript, their values at any rate, and written in other formats: the
//! package `@dronerefly/flight-log`.
//!
//! What is here runs at once and waits for nothing. What has to wait, the keys of an encrypted log
//! and the map of the time zones, is asked from JavaScript between two calls (`js/flight.js`): a
//! panic on a damaged file is then an error of the call, where it would leave a promise of ours
//! pending for ever.

#[cfg(target_arch = "wasm32")]
mod web;

/// The types of the channels, `js/channels.d.ts`, from the model
#[cfg(test)]
mod channels {
    use dronerefly_model::{BatteryChannel, BatteryId, Channel, ChannelKind, MotorChannel};

    fn types() -> String {
        let numbered = [
            Channel::Battery(BatteryId::Total, BatteryChannel::CellVoltage(1)),
            Channel::Motor(1, MotorChannel::Output),
            Channel::Motor(1, MotorChannel::Rpm),
            Channel::Servo(1),
        ];
        let mut text = String::from(
            "// The channels of the Refly format, written from the model by the tests of this crate:\n\
             // `UPDATE=1 cargo test -p dronerefly-flight-log-js`\n",
        );
        for (name, doc, kind) in [
            (
                "NumberChannelId",
                "The channels whose values are numbers",
                ChannelKind::Sampled,
            ),
            (
                "StateChannelId",
                "The channels whose values are the names of states",
                ChannelKind::State,
            ),
        ] {
            text.push_str(&format!("\n/** {doc} */\nexport type {name} =\n"));
            let of = |channel: &Channel| channel.info().kind == kind;
            let fixed = Channel::catalog().filter(of);
            let mut ids: Vec<String> = fixed.map(|c| format!("\"{}\"", c.id())).collect();
            ids.extend(
                numbered
                    .iter()
                    .filter(|c| of(c))
                    .map(|channel| format!("`{}`", channel.id().replace("_1_", "_${number}_"))),
            );
            for id in &ids {
                text.push_str(&format!("  | {id}\n"));
            }
            text.pop();
            text.push_str(";\n");
        }
        text
    }

    #[test]
    fn the_types_have_the_channels_of_the_model() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/js/channels.d.ts");
        if std::env::var_os("UPDATE").is_some() {
            std::fs::write(path, types()).unwrap();
        }
        let written = std::fs::read_to_string(path).unwrap_or_default();
        assert!(
            written == types(),
            "js/channels.d.ts is behind the model: UPDATE=1 cargo test -p dronerefly-flight-log-js"
        );
    }
}
