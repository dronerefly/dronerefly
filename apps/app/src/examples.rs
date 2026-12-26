//! The example flights of the web app, under what it opens while no flight is: a card each, with a
//! picture of its map. The flights and their pictures are files beside the app (`assets/examples`),
//! fetched when they are shown or opened.

/// An example flight, and what its card says of it
pub struct Example {
    /// Its files: `<id>.refly` and `<id>.jpg`
    pub id: &'static str,
    pub place: &'static str,
    pub aircraft: &'static str,
    /// Seconds
    pub duration: f64,
    /// Meters flown
    pub distance: f64,
}

pub const EXAMPLES: [Example; 3] = [
    Example {
        id: "foothills",
        place: "Front Range foothills",
        aircraft: "Mavic 2 Enterprise",
        duration: 182.4,
        distance: 1995.0,
    },
    Example {
        id: "rockies",
        place: "Rocky Mountains",
        aircraft: "Phantom 4 Pro",
        duration: 483.5,
        distance: 2985.0,
    },
    Example {
        id: "plains",
        place: "High Plains",
        aircraft: "Mavic 2",
        duration: 389.8,
        distance: 4146.0,
    },
];

#[cfg(target_arch = "wasm32")]
pub use cards::{height, Examples};

#[cfg(target_arch = "wasm32")]
mod cards {
    use dronerefly_flight_views::internal::jobs::Jobs;
    use dronerefly_flight_views::internal::theme;
    use dronerefly_flight_views::internal::widgets;
    use dronerefly_flight_views::Units;
    use egui::{
        Align2, Color32, ColorImage, CornerRadius, Rect, Sense, Stroke, StrokeKind, TextureHandle,
        Ui, Vec2,
    };

    use super::{Example, EXAMPLES};

    /// The width of a card: three in a row from the least, one under the other below
    const LEAST: f32 = 210.0;
    const MOST: f32 = 260.0;
    const GAP: f32 = 16.0;
    /// Kept free on each side of the cards
    const SIDE: f32 = 24.0;
    /// The heading, and the room under it
    const HEADING: f32 = 32.0;
    /// What the card says, under its picture
    const CAPTION: f32 = 58.0;
    /// The pictures' height over their width
    const RATIO: f32 = 10.0 / 16.0;

    /// The cards' columns and their size, in a room this wide
    fn layout(width: f32) -> (usize, Vec2) {
        let room = width - 2.0 * SIDE;
        let count = EXAMPLES.len();
        let each = (room - (count - 1) as f32 * GAP) / count as f32;
        let (columns, width) = if each >= LEAST {
            (count, each.min(MOST))
        } else {
            (1, room.clamp(0.0, 1.3 * MOST))
        };
        (columns, Vec2::new(width, width * RATIO + CAPTION))
    }

    /// How tall the examples are in a room this wide
    pub fn height(width: f32) -> f32 {
        let (columns, card) = layout(width);
        let rows = EXAMPLES.len().div_ceil(columns) as f32;
        HEADING + rows * card.y + (rows - 1.0) * GAP
    }

    /// The pictures of the examples, once fetched
    pub struct Examples {
        pictures: [Option<TextureHandle>; EXAMPLES.len()],
        asked: bool,
        jobs: Jobs<(usize, Option<ColorImage>)>,
    }

    impl Examples {
        pub fn new(ctx: &egui::Context) -> Self {
            Examples {
                pictures: Default::default(),
                asked: false,
                jobs: Jobs::new(ctx),
            }
        }

        /// The cards, centered from the top of `rect`: the one clicked
        pub fn ui(&mut self, ui: &mut Ui, rect: Rect, units: Units) -> Option<&'static Example> {
            self.fetch(ui.ctx());
            let (columns, card) = layout(rect.width());
            let width = columns as f32 * card.x + (columns - 1) as f32 * GAP;
            let start = egui::pos2(rect.center().x - width / 2.0, rect.top());
            ui.painter().text(
                start,
                Align2::LEFT_TOP,
                "Or explore an example flight",
                theme::semibold(14.0),
                theme::ink(),
            );
            let mut clicked = None;
            for (i, example) in EXAMPLES.iter().enumerate() {
                let (column, row) = ((i % columns) as f32, (i / columns) as f32);
                let at = Vec2::new(column * (card.x + GAP), HEADING + row * (card.y + GAP));
                let rect = Rect::from_min_size(start + at, card);
                if example_card(ui, rect, example, self.pictures[i].as_ref(), units) {
                    clicked = Some(example);
                }
            }
            clicked
        }

        /// Asks for the pictures the first time, and takes those that came
        fn fetch(&mut self, ctx: &egui::Context) {
            if !self.asked {
                self.asked = true;
                for (i, example) in EXAMPLES.iter().enumerate() {
                    self.jobs
                        .spawn(async move { (i, picture(example.id).await) });
                }
            }
            for (i, picture) in self.jobs.poll().into_iter().flatten() {
                self.pictures[i] = picture.map(|picture| {
                    let name = format!("example_{}", EXAMPLES[i].id);
                    ctx.load_texture(name, picture, egui::TextureOptions::LINEAR)
                });
            }
        }
    }

    /// The picture of an example. Without it, its card has only its words.
    async fn picture(id: &str) -> Option<ColorImage> {
        let request = ehttp::Request::get(format!("examples/{id}.jpg"));
        let response = ehttp::fetch_async(request).await.ok()?;
        if !response.ok {
            return None;
        }
        let picture = image::load_from_memory(&response.bytes).ok()?.to_rgb8();
        let size = [picture.width() as usize, picture.height() as usize];
        Some(ColorImage::from_rgb(size, picture.as_raw()))
    }

    fn example_card(
        ui: &mut Ui,
        rect: Rect,
        example: &Example,
        picture: Option<&TextureHandle>,
        units: Units,
    ) -> bool {
        const PAD: f32 = 12.0;
        let id = ui.scope_id().with(("example", example.id));
        let response = ui.interact(rect, id, Sense::click());
        response.widget_info(|| {
            let label = format!("Example flight: {}, {}", example.place, example.aircraft);
            egui::WidgetInfo::labeled(egui::Role::Button, true, label)
        });
        let lit = response.hovered() || response.has_focus();
        let radius = theme::PANEL_RADIUS;
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(radius), theme::panel());
        if lit {
            painter.rect_filled(rect, CornerRadius::same(radius), theme::wash_hover());
        }
        let shown = ui
            .ctx()
            .animate_bool_with_time(id.with("picture"), picture.is_some(), 0.2);
        let top = Rect::from_min_size(rect.min, Vec2::new(rect.width(), rect.height() - CAPTION));
        if let Some(picture) = picture {
            egui::Image::new(picture)
                .corner_radius(CornerRadius {
                    nw: radius,
                    ne: radius,
                    sw: 0,
                    se: 0,
                })
                .tint(Color32::WHITE.gamma_multiply(shown))
                .paint_at(ui, top);
        }
        let painter = ui.painter();
        let stroke = if lit { theme::ink_4() } else { theme::line() };
        painter.rect_stroke(
            rect,
            CornerRadius::same(radius),
            Stroke::new(1.0, stroke),
            StrokeKind::Inside,
        );
        let (left, right) = (rect.left() + PAD, rect.right() - PAD);
        let (first, second) = (top.bottom() + 20.0, top.bottom() + 39.0);
        let (distance, unit) = units.distance(example.distance);
        let left_of = |y, text, font, color| {
            painter.text(egui::pos2(left, y), Align2::LEFT_CENTER, text, font, color)
        };
        left_of(first, example.place, theme::medium(13.5), theme::ink());
        left_of(second, example.aircraft, theme::body(12.5), theme::ink_3());
        let duration = dronerefly_flight_views::internal::clock(example.duration);
        let distance = format!("{} {unit}", widgets::number(distance, 1));
        for (y, text) in [(first, duration), (second, distance)] {
            painter.text(
                egui::pos2(right, y),
                Align2::RIGHT_CENTER,
                text,
                theme::mono(12.0),
                theme::ink_3(),
            );
        }
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    }
}

/// Native only: the import is awaited with pollster
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use dronerefly_flight_log::NoKeychains;
    use pollster::block_on;

    use super::EXAMPLES;
    use crate::flights::{open, Opened};

    #[test]
    fn the_examples_open_and_are_as_their_cards_say() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/examples");
        for example in &EXAMPLES {
            let path = folder.join(example.id);
            assert!(path.with_extension("jpg").is_file(), "{}", example.place);
            let source =
                block_on(crate::platform::files::read(path.with_extension("refly"))).unwrap();
            let Ok(Opened::Flight(flight)) = block_on(open(&source, None, &NoKeychains)) else {
                panic!("{} doesn't open", example.id);
            };
            assert_eq!(
                flight.meta.aircraft.model.as_deref(),
                Some(example.aircraft)
            );
            assert!((flight.summary.duration - example.duration).abs() < 1.0);
            let flown = flight.summary.distance_traveled.unwrap();
            assert!((flown - example.distance).abs() < 10.0);
        }
    }
}
