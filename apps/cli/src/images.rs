//! `dronerefly images`: the images a log holds, a file each, with their date and their place.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Args;
use dronerefly_model::{Channel, FlightLog, Media, MediaTime};

use crate::exif::{self, Taken};
use crate::{open, report, Logs};

#[derive(Args)]
pub(crate) struct ImagesArgs {
    #[command(flatten)]
    logs: Logs,

    /// The folder to write the images to. Without it, they go beside their log
    #[arg(short, long, value_name = "DIR")]
    output: Option<PathBuf>,

    /// Write the images as the log holds them, without adding their date and their place
    #[arg(long)]
    no_exif: bool,
}

pub(crate) fn run(args: &ImagesArgs) -> bool {
    let mut ok = true;
    let mut written = HashSet::new();
    for path in &args.logs.paths {
        let result = open::flight(path, &args.logs)
            .and_then(|flight| write(path, &flight, args, &mut written));
        if let Err(error) = result {
            report(path, &error);
            ok = false;
        }
    }
    ok
}

/// Writes the images of a log, and tells where
fn write(
    log: &Path,
    flight: &FlightLog,
    args: &ImagesArgs,
    written: &mut HashSet<PathBuf>,
) -> Result<(), String> {
    if flight.media().is_empty() {
        // Most logs have none: nothing went wrong
        eprintln!("{}: no images", log.display());
        return Ok(());
    }
    let stem = log.file_stem().unwrap_or_default().to_string_lossy();
    let files: Vec<(PathBuf, &Media)> = names(flight.media())
        .into_iter()
        .map(|name| format!("{stem}_{name}"))
        .map(|name| match &args.output {
            Some(folder) => folder.join(name),
            None => log.with_file_name(name),
        })
        .zip(flight.media())
        .collect();
    // Never over the images of another log of the same name
    if let Some((path, _)) = files.iter().find(|(path, _)| written.contains(path)) {
        return Err(format!(
            "{} is already written, from another log",
            path.display()
        ));
    }
    if let Some(folder) = &args.output {
        fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    }
    for (path, image) in files {
        let with_exif = match args.no_exif {
            true => None,
            false => exif::with(&image.data, &taken(flight, image)),
        };
        let content = with_exif.as_deref().unwrap_or(&image.data);
        fs::write(&path, content).map_err(|error| format!("{}: {error}", path.display()))?;
        println!("{}", path.display());
        written.insert(path);
    }
    Ok(())
}

/// What the flight knows of an image: its date only when its time is that it was taken at
fn taken(flight: &FlightLog, image: &Media) -> Taken {
    let t = (image.time == MediaTime::Taken).then_some(image.t);
    Taken {
        date: t
            .and_then(|t| flight.date_time(t))
            .map(|date| flight.meta.local_time(date)),
        position: image.latitude.zip(image.longitude),
        altitude: t.and_then(|t| flight.value_at(Channel::AltitudeMsl, t)),
    }
}

/// The end of the name of each image: its time in the flight, or its number among those whose time
/// isn't known
fn names(images: &[Media]) -> Vec<String> {
    let mut used = HashSet::new();
    let mut unknown = 0;
    let name = |image: &Media| {
        let time = match image.time {
            MediaTime::Taken => {
                // To the nearest second, as the app shows it
                let s = image.t.round() as u64;
                format!("{:02}-{:02}-{:02}", s / 3600, s / 60 % 60, s % 60)
            }
            MediaTime::Written => {
                unknown += 1;
                format!("unknown-time-{unknown}")
            }
        };
        // Those of the same second are numbered from the second one
        let names = (1..).map(|n| match n {
            1 => time.clone(),
            n => format!("{time}-{n}"),
        });
        let name = names.into_iter().find(|name| used.insert(name.clone()));
        format!("{}.{}", name.unwrap_or(time), image.extension())
    };
    images.iter().map(name).collect()
}

#[cfg(test)]
mod tests {
    use dronerefly_model::MediaKind;

    use super::*;

    #[test]
    fn each_image_has_a_name_of_its_own() {
        let image = |t: f64, time: MediaTime, mime: &str| Media {
            t,
            time,
            kind: MediaKind::Snapshot,
            mime: mime.into(),
            width: None,
            height: None,
            latitude: None,
            longitude: None,
            data: [1].into(),
        };
        let images = [
            image(360.6, MediaTime::Taken, "image/jpeg"),
            image(361.2, MediaTime::Taken, "image/jpeg"),
            image(3725.0, MediaTime::Taken, "image/png"),
            image(4000.0, MediaTime::Written, "image/jpeg"),
            image(4000.0, MediaTime::Written, "image/jpeg"),
        ];
        assert_eq!(
            names(&images),
            [
                "00-06-01.jpg",
                "00-06-01-2.jpg",
                "01-02-05.png",
                "unknown-time-1.jpg",
                "unknown-time-2.jpg",
            ]
        );
    }
}
