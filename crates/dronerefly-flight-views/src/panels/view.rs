//! A view: a panel where its host puts it, with what the user chose in it. Two views of a same
//! panel are apart: each has its own options, which the host keeps with it.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};

use dronerefly_model::Airframe;
use serde::{Deserialize, Serialize};

use super::analyser::AnalyserOptions;
use super::charts::ChartOptions;
use super::frames::FramesOptions;
use super::map::MapOverlays;
use super::tuning::StepOptions;
use super::Pane;

/// Names a view while the app runs: what it keeps between frames is found by it. Not saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ViewId(u64);

impl ViewId {
    fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        ViewId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// A panel and its options. An option its panel has is none until the view is first shown: it
/// starts then from what was last chosen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "Saved", into = "Saved")]
pub struct View {
    id: ViewId,
    pub pane: Pane,
    /// What a map shows
    pub map: Option<MapOverlays>,
    pub chart: Option<ChartOptions>,
    pub frames: Option<FramesOptions>,
    pub analyser: Option<AnalyserOptions>,
    pub step: Option<StepOptions>,
    /// The shape an attitude draws the aircraft in, rather than its log's
    pub airframe: Option<Airframe>,
}

impl View {
    /// What its tab reads: what a spectrum analyser shows, else its panel's title
    pub fn title(&self) -> String {
        match (&self.pane, &self.analyser) {
            (Pane::Analyser, Some(options)) => options.title(),
            (pane, _) => pane.title().to_owned(),
        }
    }

    pub fn new(pane: Pane) -> Self {
        View {
            id: ViewId::next(),
            pane,
            map: None,
            chart: None,
            frames: None,
            analyser: None,
            step: None,
            airframe: None,
        }
    }

    pub fn id(&self) -> ViewId {
        self.id
    }

    /// Another view, with the same options
    pub fn renew(&mut self) {
        self.id = ViewId::next();
    }

    /// Gives the options it doesn't have yet: `map` to a map, the lines last hidden to a chart,
    /// the columns last chosen to the frames
    pub fn settle(&mut self, map: MapOverlays, hidden: &BTreeSet<String>, frames: &FramesOptions) {
        match self.pane {
            Pane::Map => {
                self.map.get_or_insert(map);
            }
            Pane::Chart(chart) => {
                self.chart
                    .get_or_insert_with(|| ChartOptions::of(chart, hidden));
            }
            Pane::Frames => {
                self.frames.get_or_insert_with(|| frames.clone());
            }
            _ => {}
        }
    }
}

/// A view as saved: its panel's id alone, or with the options it has
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
// Larger only on 64 bits, where an expectation would go unfulfilled on the web
#[allow(
    clippy::large_enum_variant,
    reason = "only while views are read or saved, a few views at a time"
)]
enum Saved {
    Panel(Pane),
    View {
        panel: Pane,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        map: Option<MapOverlays>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chart: Option<ChartOptions>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        frames: Option<FramesOptions>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        analyser: Option<AnalyserOptions>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<StepOptions>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        airframe: Option<Airframe>,
    },
}

impl From<Saved> for View {
    fn from(saved: Saved) -> Self {
        match saved {
            Saved::Panel(pane) => View::new(pane),
            Saved::View {
                panel,
                map,
                chart,
                frames,
                analyser,
                step,
                airframe,
            } => View {
                map,
                chart,
                frames,
                analyser,
                step,
                airframe,
                ..View::new(panel)
            },
        }
    }
}

impl From<View> for Saved {
    fn from(view: View) -> Self {
        let View {
            id: _,
            pane: panel,
            map,
            chart,
            frames,
            analyser,
            step,
            airframe,
        } = view;
        let none = map.is_none() && chart.is_none() && frames.is_none() && analyser.is_none();
        if none && step.is_none() && airframe.is_none() {
            return Saved::Panel(panel);
        }
        Saved::View {
            panel,
            map,
            chart,
            frames,
            analyser,
            step,
            airframe,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::charts::Chart;

    #[test]
    fn a_view_is_saved_by_its_panel_with_the_options_it_has() {
        let mut view = View::new(Pane::Chart(Chart::Cells(1)));
        let saved = |view: &View| serde_json::to_string(view).unwrap();
        assert_eq!(saved(&view), r#""chart_cells""#);
        let hidden = BTreeSet::from(["cells_2/b".into(), "cells/a".into(), "speed/c".into()]);
        view.settle(MapOverlays::default(), &hidden, &FramesOptions::default());
        let json = saved(&view);
        assert_eq!(
            json,
            r#"{"panel":"chart_cells","chart":{"hidden":["a","b"]}}"#
        );
        let back: View = serde_json::from_str(&json).unwrap();
        assert_eq!((back.pane, &back.chart), (view.pane, &view.chart));
        assert_ne!(back.id(), view.id());
        // Its own from then on
        view.settle(
            MapOverlays::default(),
            &BTreeSet::new(),
            &FramesOptions::default(),
        );
        assert_eq!(back.chart, view.chart);
    }

    #[test]
    fn a_step_response_keeps_what_it_is_over_and_its_hidden_axes() {
        use crate::panels::tuning::Over;
        use dronerefly_model::Angle;
        let mut view = View::new(Pane::StepResponse);
        view.step = Some(StepOptions {
            over: Over::Shown,
            hidden: BTreeSet::from([Angle::Yaw]),
        });
        let json = serde_json::to_string(&view).unwrap();
        let back: View = serde_json::from_str(&json).unwrap();
        assert_eq!(back.step, view.step);
        assert_eq!(StepOptions::default().over, Over::Flight);
    }
}
