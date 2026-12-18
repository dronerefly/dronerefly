//! What a canvas shows, by the name JavaScript gives it

use dronerefly_player::panels::Pane;

/// A panel of the player, or the timeline
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Pane(Pane),
    Timeline,
}

impl Kind {
    /// From the panel's id, as `map` or `chart_height`, or `timeline`
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
    pub fn from_name(name: &str) -> Option<Kind> {
        if name == "timeline" {
            return Some(Kind::Timeline);
        }
        match Pane::from(name.to_owned()) {
            Pane::Unknown => None,
            pane => Some(Kind::Pane(pane)),
        }
    }
}

#[cfg(test)]
mod tests {
    use dronerefly_player::panels::charts::Chart;

    use super::*;

    #[test]
    fn a_view_is_named_as_its_panel() {
        assert_eq!(Kind::from_name("map"), Some(Kind::Pane(Pane::Map)));
        let height = Kind::from_name("chart_height");
        assert_eq!(height, Some(Kind::Pane(Pane::Chart(Chart::Height))));
        assert_eq!(Kind::from_name("timeline"), Some(Kind::Timeline));
        assert_eq!(Kind::from_name("unknown"), None);
        assert_eq!(Kind::from_name("Map"), None);
    }
}
