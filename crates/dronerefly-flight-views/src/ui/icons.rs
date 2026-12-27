//! Line icons drawn as vectors on a 24-unit grid, so they stay sharp at any size and need no
//! font or image.

use egui::{vec2, Color32, Painter, Pos2, Rect, Shape, Stroke};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Open,
    Play,
    Pause,
    Previous,
    Next,
    Map,
    Chart,
    /// Three bars, for totals
    Bars,
    List,
    Warning,
    /// A plus, to add
    Add,
    /// A frame split in panels
    Panels,
    /// Arrows out to the corners, to show alone
    Maximize,
    /// Arrows in from the corners, to show among the others again
    Restore,
    Close,
    Aircraft,
    Fit,
    /// Lanes of spans, for the states
    Lanes,
    /// Sliders, for the settings
    Settings,
    Battery,
    /// Two sticks in their gates
    Sticks,
    /// A crosshair, for the position and the signals
    Navigation,
    /// A path from a point to another, for where the aircraft went
    Route,
    /// A paper plane, for the whole flight: not the aircraft, which is the app's own mark
    Flight,
    /// An i in a circle, for the details
    Info,
    /// An arrow out of a tray, to export
    Export,
    /// A minus, to take away
    Remove,
    /// Sheets stacked, for what a map shows
    Layers,
    /// A film camera, for how a view's camera moves
    Camera,
    /// A key, for what opens the encrypted logs
    Key,
    /// Arcs over a dot, for the obstacles around the aircraft
    Proximity,
    /// A grid of cells, for the frames
    Table,
    /// A tick, for what is done or set
    Check,
    /// Three sliders, as a mixing desk: the PID tuning
    Tuning,
    /// The gyro's noise going into a funnel: the filters
    Filter,
    /// A propeller: the motors
    Fan,
    /// A globe, for what comes from the web
    Globe,
    /// A sheet over another, to copy
    Copy,
    /// A picture of a hill under the sun, for the images
    Image,
    /// Chevrons, to the one before and the one after
    Left,
    Right,
    /// A magnifying glass
    Search,
    /// A bin, for what was deleted
    Trash,
    /// A label with its hole
    Tag,
    /// A window with a column at its left
    Sidebar,
    Calendar,
    /// A disk drive, for a library on this computer
    Disk,
    /// A cloud, for a library on a server
    Cloud,
    /// The same, crossed out: the server can't be reached
    CloudOff,
    /// An arrow up to the right, for a page that opens in the browser
    External,
    /// An arrow into a tray, to import
    Import,
    /// Three dots, for more actions
    More,
}

/// The outline of a cloud
const CLOUD: [(f32, f32); 15] = [
    (6.5, 19.0),
    (3.9, 17.8),
    (2.8, 15.2),
    (3.6, 12.5),
    (6.2, 11.0),
    (6.9, 8.2),
    (9.0, 6.1),
    (12.0, 5.4),
    (15.0, 6.3),
    (16.9, 8.6),
    (17.4, 11.0),
    (20.0, 11.8),
    (21.3, 14.4),
    (20.6, 17.4),
    (17.8, 19.0),
];

/// Paints `icon` in the square `rect`. A translucent color is first made opaque over the panel
/// background, so that the overlapping shapes of an icon don't show.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let color = crate::theme::over(color, crate::theme::bg());
    let scale = rect.width().min(rect.height()) / 24.0;
    let origin = rect.center() - vec2(12.0, 12.0) * scale;
    let p = |x: f32, y: f32| -> Pos2 { origin + vec2(x, y) * scale };
    let stroke = Stroke::new((1.75 * scale).max(1.0), color);
    let line =
        |points: &[(f32, f32)]| Shape::line(points.iter().map(|&(x, y)| p(x, y)).collect(), stroke);
    let closed = |points: &[(f32, f32)]| {
        Shape::closed_line(points.iter().map(|&(x, y)| p(x, y)).collect(), stroke)
    };
    let filled = |points: &[(f32, f32)]| {
        Shape::convex_polygon(
            points.iter().map(|&(x, y)| p(x, y)).collect(),
            color,
            Stroke::NONE,
        )
    };
    let dot = |x: f32, y: f32, r: f32| Shape::circle_filled(p(x, y), r * scale, color);
    let ring = |x: f32, y: f32, r: f32| Shape::circle_stroke(p(x, y), r * scale, stroke);

    let shapes = match icon {
        Icon::Open => vec![closed(&[
            (3.0, 6.0),
            (9.0, 6.0),
            (11.0, 8.5),
            (21.0, 8.5),
            (21.0, 19.0),
            (3.0, 19.0),
        ])],
        Icon::Play => vec![filled(&[(7.0, 4.5), (19.5, 12.0), (7.0, 19.5)])],
        Icon::Pause => vec![
            filled(&[(6.5, 5.0), (10.0, 5.0), (10.0, 19.0), (6.5, 19.0)]),
            filled(&[(14.0, 5.0), (17.5, 5.0), (17.5, 19.0), (14.0, 19.0)]),
        ],
        Icon::Previous => vec![
            filled(&[(19.0, 5.5), (19.0, 18.5), (9.0, 12.0)]),
            line(&[(6.0, 5.5), (6.0, 18.5)]),
        ],
        Icon::Next => vec![
            filled(&[(5.0, 5.5), (15.0, 12.0), (5.0, 18.5)]),
            line(&[(18.0, 5.5), (18.0, 18.5)]),
        ],
        Icon::Map => vec![
            closed(&[
                (3.0, 6.0),
                (9.0, 4.0),
                (15.0, 6.0),
                (21.0, 4.0),
                (21.0, 18.0),
                (15.0, 20.0),
                (9.0, 18.0),
                (3.0, 20.0),
            ]),
            line(&[(9.0, 4.0), (9.0, 18.0)]),
            line(&[(15.0, 6.0), (15.0, 20.0)]),
        ],
        Icon::Image => vec![
            closed(&[(3.0, 4.0), (21.0, 4.0), (21.0, 20.0), (3.0, 20.0)]),
            ring(8.5, 9.0, 1.75),
            line(&[(4.0, 19.0), (14.5, 10.5), (21.0, 16.0)]),
        ],
        Icon::Left => vec![line(&[(14.5, 5.0), (8.0, 12.0), (14.5, 19.0)])],
        Icon::Right => vec![line(&[(9.5, 5.0), (16.0, 12.0), (9.5, 19.0)])],
        Icon::Bars => vec![
            line(&[(3.0, 20.5), (21.0, 20.5)]),
            line(&[(6.5, 16.5), (6.5, 12.0)]),
            line(&[(12.0, 16.5), (12.0, 4.0)]),
            line(&[(17.5, 16.5), (17.5, 8.5)]),
        ],
        Icon::Chart => vec![
            line(&[(3.0, 3.0), (3.0, 21.0), (21.0, 21.0)]),
            line(&[(6.5, 16.0), (10.5, 10.5), (14.0, 13.5), (20.0, 6.0)]),
        ],
        Icon::Proximity => {
            // Two arcs in front of the aircraft, and one behind
            let arc = |r: f32, from: f32, to: f32| {
                let points: Vec<(f32, f32)> = (0..=12)
                    .map(|i| {
                        let a = (from + (to - from) * i as f32 / 12.0).to_radians();
                        (12.0 + a.sin() * r, 14.0 - a.cos() * r)
                    })
                    .collect();
                line(&points)
            };
            vec![
                dot(12.0, 14.0, 2.0),
                arc(5.5, -45.0, 45.0),
                arc(10.0, -40.0, 40.0),
                arc(5.5, 140.0, 220.0),
            ]
        }
        Icon::Key => vec![
            ring(8.0, 12.0, 4.5),
            line(&[(12.5, 12.0), (21.0, 12.0)]),
            line(&[(17.0, 12.0), (17.0, 15.5)]),
            line(&[(20.0, 12.0), (20.0, 15.0)]),
        ],
        Icon::Tuning => vec![
            // Three sliders, as a mixing desk: what the pilot tunes
            line(&[(10.0, 8.0), (14.0, 8.0)]),
            line(&[(12.0, 21.0), (12.0, 12.0)]),
            line(&[(12.0, 8.0), (12.0, 3.0)]),
            line(&[(17.0, 16.0), (21.0, 16.0)]),
            line(&[(19.0, 12.0), (19.0, 3.0)]),
            line(&[(19.0, 21.0), (19.0, 16.0)]),
            line(&[(3.0, 14.0), (7.0, 14.0)]),
            line(&[(5.0, 10.0), (5.0, 3.0)]),
            line(&[(5.0, 21.0), (5.0, 14.0)]),
        ],
        Icon::Filter => vec![
            // The gyro's noise going into a funnel
            line(&[
                (4.0, 6.0),
                (6.0, 3.0),
                (8.0, 6.0),
                (10.0, 3.0),
                (12.0, 6.0),
                (14.0, 3.0),
                (16.0, 6.0),
                (18.0, 3.0),
                (20.0, 6.0),
            ]),
            closed(&[
                (4.0, 10.0),
                (20.0, 10.0),
                (14.0, 16.0),
                (14.0, 21.0),
                (10.0, 19.0),
                (10.0, 16.0),
            ]),
        ],
        Icon::Fan => vec![
            // A propeller: the motors
            closed(&[
                (10.83, 16.38),
                (9.89, 16.76),
                (8.93, 16.97),
                (7.93, 17.03),
                (6.94, 16.92),
                (5.98, 16.66),
                (5.09, 16.24),
                (4.25, 15.67),
                (3.52, 14.97),
                (2.93, 14.18),
                (2.47, 13.29),
                (2.16, 12.35),
                (2.01, 11.36),
                (2.03, 10.38),
                (2.21, 9.38),
                (7.62, 10.83),
                (7.24, 9.89),
                (7.03, 8.93),
                (6.97, 7.93),
                (7.08, 6.94),
                (7.34, 5.98),
                (7.76, 5.09),
                (8.33, 4.25),
                (9.03, 3.52),
                (9.82, 2.93),
                (10.71, 2.47),
                (11.65, 2.16),
                (12.64, 2.01),
                (13.62, 2.03),
                (14.62, 2.21),
                (13.17, 7.62),
                (14.11, 7.24),
                (15.07, 7.03),
                (16.07, 6.97),
                (17.06, 7.08),
                (18.02, 7.34),
                (18.91, 7.76),
                (19.75, 8.33),
                (20.48, 9.03),
                (21.07, 9.82),
                (21.53, 10.71),
                (21.84, 11.65),
                (21.99, 12.64),
                (21.97, 13.62),
                (21.79, 14.62),
                (16.38, 13.17),
                (16.76, 14.11),
                (16.97, 15.07),
                (17.03, 16.07),
                (16.92, 17.06),
                (16.66, 18.02),
                (16.24, 18.91),
                (15.67, 19.75),
                (14.97, 20.48),
                (14.18, 21.07),
                (13.29, 21.53),
                (12.35, 21.84),
                (11.36, 21.99),
                (10.38, 21.97),
                (9.38, 21.79),
            ]),
            dot(12.0, 12.0, 1.2),
        ],
        Icon::Settings => vec![
            line(&[(3.0, 6.0), (21.0, 6.0)]),
            line(&[(3.0, 12.0), (21.0, 12.0)]),
            line(&[(3.0, 18.0), (21.0, 18.0)]),
            dot(15.0, 6.0, 2.6),
            dot(8.0, 12.0, 2.6),
            dot(17.0, 18.0, 2.6),
        ],
        Icon::Lanes => vec![
            line(&[(3.0, 6.0), (9.0, 6.0)]),
            line(&[(12.0, 6.0), (21.0, 6.0)]),
            line(&[(3.0, 12.0), (15.0, 12.0)]),
            line(&[(18.0, 12.0), (21.0, 12.0)]),
            line(&[(3.0, 18.0), (6.0, 18.0)]),
            line(&[(9.0, 18.0), (21.0, 18.0)]),
        ],
        Icon::Battery => vec![
            closed(&[(3.0, 7.5), (19.0, 7.5), (19.0, 16.5), (3.0, 16.5)]),
            line(&[(21.5, 10.5), (21.5, 13.5)]),
            filled(&[(6.0, 10.5), (12.0, 10.5), (12.0, 13.5), (6.0, 13.5)]),
        ],
        Icon::Sticks => vec![
            ring(7.0, 12.0, 5.0),
            ring(17.0, 12.0, 5.0),
            dot(7.0, 10.0, 1.6),
            dot(18.5, 12.5, 1.6),
        ],
        Icon::Navigation => vec![
            ring(12.0, 12.0, 6.5),
            line(&[(12.0, 2.5), (12.0, 7.0)]),
            line(&[(12.0, 17.0), (12.0, 21.5)]),
            line(&[(2.5, 12.0), (7.0, 12.0)]),
            line(&[(17.0, 12.0), (21.5, 12.0)]),
            dot(12.0, 12.0, 1.5),
        ],
        Icon::Flight => vec![
            closed(&[(21.0, 3.0), (3.0, 10.5), (10.5, 13.5), (13.5, 21.0)]),
            line(&[(10.5, 13.5), (21.0, 3.0)]),
        ],
        Icon::Route => vec![
            ring(5.5, 18.5, 2.3),
            ring(18.5, 5.5, 2.3),
            line(&[
                (8.0, 18.5),
                (16.0, 18.5),
                (18.3, 17.6),
                (19.2, 15.3),
                (18.3, 13.0),
                (16.0, 12.0),
                (8.0, 12.0),
                (5.7, 11.0),
                (4.8, 8.7),
                (5.7, 6.4),
                (8.0, 5.5),
                (16.0, 5.5),
            ]),
        ],
        Icon::Export => vec![
            line(&[(12.0, 15.0), (12.0, 4.0)]),
            line(&[(8.0, 8.0), (12.0, 4.0), (16.0, 8.0)]),
            line(&[(4.0, 13.0), (4.0, 20.0), (20.0, 20.0), (20.0, 13.0)]),
        ],
        Icon::Check => vec![line(&[(5.0, 12.5), (10.0, 17.5), (19.0, 7.0)])],
        Icon::Table => vec![
            closed(&[(3.5, 4.5), (20.5, 4.5), (20.5, 19.5), (3.5, 19.5)]),
            line(&[(3.5, 9.5), (20.5, 9.5)]),
            line(&[(3.5, 14.5), (20.5, 14.5)]),
            line(&[(9.5, 4.5), (9.5, 19.5)]),
        ],
        Icon::Copy => vec![
            closed(&[(9.0, 9.0), (20.0, 9.0), (20.0, 20.0), (9.0, 20.0)]),
            line(&[
                (5.5, 15.0),
                (4.0, 15.0),
                (4.0, 4.0),
                (15.0, 4.0),
                (15.0, 5.5),
            ]),
        ],
        Icon::Globe => vec![
            ring(12.0, 12.0, 9.0),
            closed(&[
                (16.0, 12.0),
                (15.8, 14.8),
                (15.2, 17.3),
                (14.4, 19.3),
                (13.2, 20.6),
                (12.0, 21.0),
                (10.8, 20.6),
                (9.6, 19.3),
                (8.8, 17.3),
                (8.2, 14.8),
                (8.0, 12.0),
                (8.2, 9.2),
                (8.8, 6.7),
                (9.6, 4.7),
                (10.8, 3.4),
                (12.0, 3.0),
                (13.2, 3.4),
                (14.4, 4.7),
                (15.2, 6.7),
                (15.8, 9.2),
            ]),
            line(&[(3.0, 12.0), (21.0, 12.0)]),
        ],
        Icon::Info => vec![
            ring(12.0, 12.0, 9.0),
            line(&[(12.0, 11.0), (12.0, 16.5)]),
            dot(12.0, 7.8, 1.3),
        ],
        Icon::List => vec![
            line(&[(9.0, 6.0), (21.0, 6.0)]),
            line(&[(9.0, 12.0), (21.0, 12.0)]),
            line(&[(9.0, 18.0), (21.0, 18.0)]),
            dot(4.5, 6.0, 1.3),
            dot(4.5, 12.0, 1.3),
            dot(4.5, 18.0, 1.3),
        ],
        Icon::Warning => vec![
            closed(&[(12.0, 3.5), (21.5, 20.0), (2.5, 20.0)]),
            line(&[(12.0, 9.5), (12.0, 14.0)]),
            dot(12.0, 17.0, 1.2),
        ],
        Icon::Add => vec![
            line(&[(12.0, 5.0), (12.0, 19.0)]),
            line(&[(5.0, 12.0), (19.0, 12.0)]),
        ],
        Icon::Panels => vec![
            closed(&[(3.5, 4.5), (20.5, 4.5), (20.5, 19.5), (3.5, 19.5)]),
            line(&[(10.5, 4.5), (10.5, 19.5)]),
            line(&[(10.5, 12.0), (20.5, 12.0)]),
        ],
        Icon::Maximize => vec![
            line(&[(14.0, 10.0), (20.0, 4.0)]),
            line(&[(14.5, 4.0), (20.0, 4.0), (20.0, 9.5)]),
            line(&[(10.0, 14.0), (4.0, 20.0)]),
            line(&[(4.0, 14.5), (4.0, 20.0), (9.5, 20.0)]),
        ],
        Icon::Restore => vec![
            line(&[(20.0, 4.0), (14.0, 10.0)]),
            line(&[(14.0, 4.5), (14.0, 10.0), (19.5, 10.0)]),
            line(&[(4.0, 20.0), (10.0, 14.0)]),
            line(&[(4.5, 14.0), (10.0, 14.0), (10.0, 19.5)]),
        ],
        Icon::Close => vec![
            line(&[(6.0, 6.0), (18.0, 18.0)]),
            line(&[(18.0, 6.0), (6.0, 18.0)]),
        ],
        Icon::Aircraft => vec![
            line(&[(7.0, 7.0), (17.0, 17.0)]),
            line(&[(17.0, 7.0), (7.0, 17.0)]),
            ring(5.5, 5.5, 3.0),
            ring(18.5, 5.5, 3.0),
            ring(5.5, 18.5, 3.0),
            ring(18.5, 18.5, 3.0),
            filled(&[(10.0, 10.0), (14.0, 10.0), (14.0, 14.0), (10.0, 14.0)]),
        ],
        Icon::Remove => vec![line(&[(5.0, 12.0), (19.0, 12.0)])],
        Icon::Layers => vec![
            closed(&[(12.0, 4.0), (21.0, 9.0), (12.0, 14.0), (3.0, 9.0)]),
            line(&[(3.0, 13.5), (12.0, 18.5), (21.0, 13.5)]),
        ],
        Icon::Camera => vec![
            closed(&[(3.0, 7.0), (15.0, 7.0), (15.0, 17.0), (3.0, 17.0)]),
            closed(&[(15.0, 10.5), (21.0, 7.5), (21.0, 16.5), (15.0, 13.5)]),
        ],
        Icon::Fit => vec![
            line(&[(4.0, 9.0), (4.0, 4.0), (9.0, 4.0)]),
            line(&[(15.0, 4.0), (20.0, 4.0), (20.0, 9.0)]),
            line(&[(20.0, 15.0), (20.0, 20.0), (15.0, 20.0)]),
            line(&[(9.0, 20.0), (4.0, 20.0), (4.0, 15.0)]),
            ring(12.0, 12.0, 2.5),
        ],
        Icon::Search => vec![ring(10.5, 10.5, 6.5), line(&[(15.2, 15.2), (20.5, 20.5)])],
        Icon::Trash => vec![
            line(&[(4.0, 6.5), (20.0, 6.5)]),
            line(&[(9.0, 6.5), (9.0, 3.5), (15.0, 3.5), (15.0, 6.5)]),
            line(&[(6.0, 6.5), (7.0, 20.5), (17.0, 20.5), (18.0, 6.5)]),
        ],
        Icon::Tag => vec![
            closed(&[
                (3.5, 3.5),
                (12.0, 3.5),
                (21.0, 12.5),
                (12.5, 21.0),
                (3.5, 12.0),
            ]),
            dot(8.0, 8.0, 1.4),
        ],
        Icon::Sidebar => vec![
            closed(&[(3.5, 4.5), (20.5, 4.5), (20.5, 19.5), (3.5, 19.5)]),
            line(&[(9.5, 4.5), (9.5, 19.5)]),
        ],
        Icon::Calendar => vec![
            closed(&[(4.0, 5.5), (20.0, 5.5), (20.0, 20.5), (4.0, 20.5)]),
            line(&[(4.0, 10.5), (20.0, 10.5)]),
            line(&[(8.5, 3.0), (8.5, 7.5)]),
            line(&[(15.5, 3.0), (15.5, 7.5)]),
        ],
        Icon::Disk => vec![
            closed(&[(3.0, 13.0), (21.0, 13.0), (21.0, 20.0), (3.0, 20.0)]),
            line(&[(3.0, 13.0), (7.0, 4.0), (17.0, 4.0), (21.0, 13.0)]),
            dot(7.0, 16.5, 1.2),
        ],
        Icon::Cloud => vec![closed(&CLOUD)],
        Icon::CloudOff => vec![closed(&CLOUD), line(&[(4.0, 3.5), (20.0, 21.5)])],
        Icon::External => vec![
            line(&[(7.5, 16.5), (16.5, 7.5)]),
            line(&[(9.0, 7.5), (16.5, 7.5), (16.5, 15.0)]),
        ],
        Icon::Import => vec![
            line(&[(12.0, 4.0), (12.0, 15.0)]),
            line(&[(8.0, 11.0), (12.0, 15.0), (16.0, 11.0)]),
            line(&[(4.0, 13.0), (4.0, 20.0), (20.0, 20.0), (20.0, 13.0)]),
        ],
        Icon::More => vec![
            dot(5.0, 12.0, 1.6),
            dot(12.0, 12.0, 1.6),
            dot(19.0, 12.0, 1.6),
        ],
    };
    painter.extend(shapes);
}
