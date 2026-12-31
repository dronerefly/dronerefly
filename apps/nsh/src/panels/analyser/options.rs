//! What is set once in an analyser: which analysis, how it is worked out and what is over it.

use std::rc::Rc;

use dronerefly_flight_display::analysis::{
    CURVES, Imported, KINDS, Kind, OVERLAYS, Overlay, Worked, before_after, csv,
};
use dronerefly_model::analyser::DENSITY_SEGMENT_MIN;
use nsh_core::prelude::*;

use super::super::overs;
use super::{Analyser, maps};
use crate::export;
use crate::flight::Say;
use crate::icons::{self, icon};
use crate::look;
use crate::menu::{Lead, Row, menu_of, menu_under};
use crate::notices::More;
use crate::opening::ask_files;
use crate::phone::is_phone;
use crate::player::Player;
use crate::sounds::Tone;

/// The longest segments offered, as a power of two
const SEGMENT_MOST: u32 = 14;

impl Analyser {
    /// Its title, which drops the analyses there are
    pub fn title(&self) -> View {
        let kind = self.kind;
        let name = text(move || SharedString::from(kind.get().label()))
            .font_weight(FontWeight::SEMIBOLD)
            .number_of_lines(1u32);
        menu_of(name, "Analysis", false, move || {
            let rows = KINDS.into_iter().map(|(other, name)| {
                Row::choice(name, kind.get() == other, move || kind.set(other))
            });
            rows.collect()
        })
    }

    /// The button of what is set once
    pub fn settings(self: &Rc<Self>, player: &Rc<Player>, say: &Say) -> View {
        let button = view()
            .size(px(if untracked(is_phone) { 36.0 } else { 22.0 }))
            .items_center()
            .justify_center()
            .opacity(0.7)
            .child(
                icon(icons::SETTINGS)
                    .size(px(16.0))
                    .text_color(look::ink_2()),
            );
        let (analyser, player, say) = (self.clone(), player.clone(), say.clone());
        // Several are set at once. Its rows are those of the analysis it is opened on.
        menu_under(button, "Analysis settings", true, move || {
            analyser.rows(&player, &say)
        })
    }

    fn rows(self: &Rc<Self>, player: &Rc<Player>, say: &Say) -> Vec<Row> {
        let kind = self.kind.get();
        let Some(channel) = self.channel(&player.flight) else {
            return Vec::new();
        };
        let (pair, hann) = (self.pair, self.hann);
        let mut rows = vec![Row::Lead(overs(self.over))];
        let has_both = before_after(&player.flight, channel, &self.available).is_some();
        if kind.map().is_some() && has_both {
            rows.push(Row::choice(
                "Before and after the filters",
                pair.get(),
                move || pair.update(|pair| *pair = !*pair),
            ));
        }
        if kind != Kind::ErrorBySetpoint {
            rows.push(Row::choice("Hann window", hann.get(), move || {
                hann.update(|hann| *hann = !*hann);
            }));
            rows.push(Row::Lead(filters(self.overlay)));
        }
        if kind == Kind::Density {
            rows.push(Row::Lead(segments(self.segment)));
        }
        if let Some(back) = maps::first_colors(self, player) {
            rows.push(Row::act(icons::RESET, "Reset colors", "", back));
        }
        if !kind.has_curves() {
            return rows;
        }
        rows.push(Row::Line);
        rows.push(Row::Lead(self.others(player)));
        let compared = self.compared;
        if compared.with(|compared| !compared.is_empty()) {
            rows.push(Row::act(icons::CLOSE, "Compare with none", "", move || {
                compared.set(Vec::new());
            }));
        }
        if untracked(is_phone) {
            return rows;
        }
        rows.push(Row::Line);
        let (of, played, told) = (self.clone(), player.clone(), say.clone());
        rows.push(Row::act(
            icons::EXPORT,
            "Export the curve…",
            "",
            move || of.export(&played, &told),
        ));
        let (of, told) = (self.clone(), say.clone());
        rows.push(Row::act(icons::OPEN, "Import curves…", "", move || {
            of.import(&told);
        }));
        let imported = self.imported;
        if imported.with(|imported| !imported.is_empty()) {
            let clear = move || imported.set(Vec::new());
            rows.push(Row::act(icons::TRASH, "Clear imported curves", "", clear));
        }
        rows
    }

    /// The other channels over the curve
    fn others(self: &Rc<Self>, player: &Rc<Player>) -> Lead {
        let compared = self.compared;
        let (of, player) = (self.clone(), player.clone());
        Lead {
            name: "Compare with",
            now: Rc::new(move || match compared.with(Vec::len) {
                0 => "None".to_owned(),
                count => count.to_string(),
            }),
            rows: Rc::new(move || {
                let own = of.channel(&player.flight);
                let others = of.available.iter().copied().filter(|c| Some(*c) != own);
                let rows = others.map(|other| {
                    let on = compared.with(|compared| compared.contains(&other));
                    Row::choice(other.label(), on, move || {
                        compared.update(|compared| match compared.contains(&other) {
                            true => compared.retain(|c| *c != other),
                            false => {
                                compared.push(other);
                                // One more than there are colors for: the first goes
                                if compared.len() >= CURVES {
                                    compared.remove(0);
                                }
                            }
                        });
                    })
                });
                rows.collect()
            }),
        }
    }

    fn export(self: &Rc<Self>, player: &Rc<Player>, say: &Say) {
        let Some(done) = self.desk.result.get_untracked() else {
            return;
        };
        let Worked::Curves(curves) = &done.0.worked else {
            return;
        };
        let (channel, curve) = &curves[0];
        let kind = match done.0.key.kind {
            Kind::Density => "psd",
            _ => "sp",
        };
        let log = player.flight.meta.source.format_label().replace(' ', "_");
        let name = format!("{log}_{}_{kind}.csv", channel.id());
        let (text, say) = (csv(curve), say.clone());
        self.owner.run(|| {
            spawn(async move {
                match export::curve(&name, text).await {
                    Ok(Some((says, more))) => say(says, more),
                    // No place was chosen
                    Ok(None) => {}
                    Err(why) => say(failed(why), More::Nothing),
                }
            })
        });
    }

    fn import(self: &Rc<Self>, say: &Say) {
        let density = self.kind.get_untracked() == Kind::Density;
        let (imported, say) = (self.imported, say.clone());
        self.owner.run(|| {
            spawn(async move {
                let files = match ask_files("Import curves").await {
                    Ok(files) => files,
                    Err(why) => return say(failed(why), More::Nothing),
                };
                let mut wrong = Vec::new();
                for file in files {
                    let name = file.name();
                    let text = match file.bytes(&name).await {
                        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                        Err(why) => {
                            wrong.push(why);
                            continue;
                        }
                    };
                    let is_full = imported.with_untracked(|all| all.len() + 1 >= CURVES);
                    match Imported::of(&name, &text, density) {
                        _ if is_full => {
                            wrong.push(format!("{name}: you can compare up to {CURVES} curves."));
                        }
                        Some(curve) => imported.update(|all| all.push(curve)),
                        None => wrong.push(format!("{name} isn't a curve exported from this app.")),
                    }
                }
                match wrong.len() {
                    0 => {}
                    1 => say(failed(wrong.remove(0)), More::Nothing),
                    count => {
                        let more = More::Reasons("Failed files", wrong);
                        say(failed(format!("Couldn't import {count} files")), more);
                    }
                }
            })
        });
    }
}

fn failed(why: String) -> crate::notices::Says {
    crate::notices::Says::from(why).tone(Tone::Failed)
}

fn filters(overlay: Signal<Overlay>) -> Lead {
    Lead {
        name: "Filters shown",
        now: Rc::new(move || {
            let known = OVERLAYS.iter().find(|(of, _)| *of == overlay.get());
            known.map_or("", |(_, name)| *name).to_owned()
        }),
        rows: Rc::new(move || {
            let rows = OVERLAYS
                .into_iter()
                .map(|(of, name)| Row::choice(name, overlay.get() == of, move || overlay.set(of)));
            rows.collect()
        }),
    }
}

fn segments(segment: Signal<u32>) -> Lead {
    let name = |power: u32| format!("{} records", 1_u32 << power);
    Lead {
        name: "Segments",
        now: Rc::new(move || name(segment.get())),
        rows: Rc::new(move || {
            let rows = (DENSITY_SEGMENT_MIN..=SEGMENT_MOST).map(|power| {
                Row::choice(name(power), segment.get() == power, move || {
                    segment.set(power);
                })
            });
            rows.collect()
        }),
    }
}
