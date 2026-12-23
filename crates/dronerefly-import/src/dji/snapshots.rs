//! The images of a log: what the pilot saw on the screen, kept by the app at up to four moments of
//! the flight.
//!
//! The app writes them between the records, all the images then their thumbnails, once the aircraft
//! landed: again at each landing, those of the time. The details have the size of each image of the
//! last block, and the position it was taken at, that of a record of the log: its time is found so.

use std::sync::Arc;

use dji_log_parser::frame::Frame;
use dji_log_parser::layout::details::Details;
use dji_log_parser::record::Record;
use dronerefly_model::{Media, MediaKind, MediaTime};

use super::NO_POSITION;

/// An image is a thumbnail when its longest side is under this part of that of the largest one of
/// the log: from a tenth to little more than a half, by the app
const THUMBNAIL: f64 = 2.0 / 3.0;
/// Degrees between a position of the details and that of its record: the same, but for rounding
const SAME_POSITION: f64 = 1e-9;
/// Seconds an aircraft may stay at a position for it to tell the time
const STAY: f64 = 10.0;

/// The images read among the records, and where: gathered as the records go by
#[derive(Default)]
pub(super) struct Snapshots {
    /// The flight time of each OSD record
    osd: Vec<f32>,
    /// Each image, after how many OSD records
    images: Vec<(usize, Vec<u8>)>,
}

impl Snapshots {
    pub fn read(&mut self, record: &Record) {
        match record {
            Record::OSD(osd) => self.osd.push(osd.fly_time),
            Record::JPEG(image) => self.images.push((self.osd.len(), image.clone())),
            _ => {}
        }
    }

    /// The images, without their thumbnails nor those written again
    pub fn media(self, frames: &[Frame], details: &Details) -> Vec<Media> {
        if self.images.is_empty() || frames.is_empty() {
            return Vec::new();
        }
        let positions = self.positions(details);
        let written = self.frames_written(frames);
        let sizes: Vec<_> = self.images.iter().map(|(_, i)| jpeg_size(i)).collect();
        let side = |(width, height): (u32, u32)| f64::from(width.max(height));
        let largest = sizes.iter().flatten().map(|&size| side(size));
        let largest = largest.fold(0.0, f64::max);
        let mut media: Vec<Media> = Vec::new();
        for (((_, image), size), frame) in self.images.iter().zip(sizes).zip(written) {
            let thumbnail = size.is_some_and(|size| side(size) < largest * THUMBNAIL);
            if thumbnail || media.iter().any(|known| known.data[..] == image[..]) {
                continue;
            }
            let position = positions
                .iter()
                .find(|(data, _)| *data == image.as_slice())
                .map(|(_, position)| *position);
            let taken = position.and_then(|position| time_at(&frames[..=frame], position));
            media.push(Media {
                t: taken.unwrap_or(frames[frame].custom.time),
                time: match taken {
                    Some(_) => MediaTime::Taken,
                    None => MediaTime::Written,
                },
                kind: MediaKind::Snapshot,
                mime: "image/jpeg".into(),
                width: size.map(|(width, _)| width),
                height: size.map(|(_, height)| height),
                latitude: position.map(|(latitude, _)| latitude),
                longitude: position.map(|(_, longitude)| longitude),
                data: Arc::from(image.as_slice()),
            });
        }
        media
    }

    /// The images of the last block whose position the details give
    fn positions(&self, details: &Details) -> Vec<(&[u8], (f64, f64))> {
        let sizes = details.moment_pic_image_buffer_len;
        let thumbnails = details.moment_pic_shrink_image_buffer_len;
        let count = |sizes: [i32; 4]| sizes.iter().filter(|&&size| size > 0).count();
        let Some(first) = self
            .images
            .len()
            .checked_sub(count(sizes) + count(thumbnails))
        else {
            return Vec::new();
        };
        let given = (0..sizes.len()).filter(|&i| sizes[i] > 0);
        self.images[first..]
            .iter()
            .zip(given)
            .filter(|((_, image), i)| i32::try_from(image.len()) == Ok(sizes[*i]))
            .map(|((_, image), i)| {
                let position = (
                    details.moment_pic_latitude[i],
                    details.moment_pic_longitude[i],
                );
                (image.as_slice(), position)
            })
            .filter(|(_, (latitude, longitude))| {
                let null_island = latitude.abs() < NO_POSITION && longitude.abs() < NO_POSITION;
                !null_island && latitude.abs() <= 90.0 && longitude.abs() <= 180.0
            })
            .collect()
    }

    /// The frame each image was written after: that of the last OSD record before it. A frame may
    /// be of several of them.
    fn frames_written(&self, frames: &[Frame]) -> Vec<usize> {
        let mut read = 0;
        let mut frame = 0;
        self.images
            .iter()
            .map(|(osd, _)| {
                for &time in &self.osd[read..*osd] {
                    let is = |index: usize| {
                        frames
                            .get(index)
                            .is_some_and(|f: &Frame| f.osd.fly_time == time)
                    };
                    // Without flight time, each record has a frame
                    if is(frame + 1) && (time == 0.0 || !is(frame)) {
                        frame += 1;
                    }
                }
                read = *osd;
                frame
            })
            .collect()
    }
}

/// When the aircraft was at a position a record of the log has, unless it was there at several
/// moments, or stayed
fn time_at(frames: &[Frame], (latitude, longitude): (f64, f64)) -> Option<f64> {
    let mut times = frames
        .iter()
        .filter(|frame| {
            (frame.osd.latitude - latitude).abs() < SAME_POSITION
                && (frame.osd.longitude - longitude).abs() < SAME_POSITION
        })
        .map(|frame| frame.custom.time);
    let first = times.next()?;
    let last = times.next_back().unwrap_or(first);
    (last - first <= STAY).then_some(first)
}

/// Width and height of a JPEG image, from its frame header
fn jpeg_size(image: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    loop {
        let &[0xFF, marker] = image.get(at..at + 2)? else {
            return None;
        };
        // Fill bytes before a marker
        if marker == 0xFF {
            at += 1;
            continue;
        }
        let u16_at = |at: usize| Some(u16::from_be_bytes(image.get(at..at + 2)?.try_into().ok()?));
        // The frame headers, among which are the tables of Huffman and of the arithmetic coding
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            return Some((u32::from(u16_at(at + 7)?), u32::from(u16_at(at + 5)?)));
        }
        at += 2 + usize::from(u16_at(at + 2)?);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(t: f64, latitude: f64) -> Frame {
        let mut frame = Frame::default();
        frame.custom.time = t;
        frame.osd.fly_time = t as f32;
        frame.osd.latitude = latitude;
        frame.osd.longitude = 6.0;
        frame
    }

    /// The start of an image of a size, told from others by its last byte
    fn image(width: u16, height: u16, id: u8) -> Vec<u8> {
        let mut image = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xC0, 0, 17, 8];
        image.extend(height.to_be_bytes());
        image.extend(width.to_be_bytes());
        image.push(id);
        image
    }

    #[test]
    fn an_image_is_dated_by_its_position_and_kept_once() {
        let frames: Vec<Frame> = (0..100)
            .map(|i| {
                // Back over 47.02 at the end, and still from the 30th second to the 60th
                let latitude = match i {
                    30..=60 => 47.3,
                    99 => 47.02,
                    _ => 47.0 + f64::from(i) / 100.0,
                };
                frame(f64::from(i), latitude)
            })
            .collect();
        let osd: Vec<f32> = (0..100).map(|i| i as f32).collect();
        let (flying, hovering) = (image(1280, 720, 1), image(1280, 720, 2));
        let (dropped, thumbnail) = (image(1280, 720, 3), image(720, 540, 4));
        let snapshots = Snapshots {
            osd,
            images: vec![
                // A first landing, and an image the last block no longer has
                (71, flying.clone()),
                (71, dropped),
                (71, thumbnail.clone()),
                (71, thumbnail.clone()),
                (100, flying.clone()),
                (100, hovering.clone()),
                (100, thumbnail.clone()),
                (100, thumbnail.clone()),
            ],
        };
        let size = |image: &Vec<u8>| image.len() as i32;
        let details = Details {
            moment_pic_image_buffer_len: [size(&flying), size(&hovering), 0, 0],
            moment_pic_shrink_image_buffer_len: [size(&thumbnail), size(&thumbnail), 0, 0],
            moment_pic_latitude: [47.1, 47.3, 0.0, 0.0],
            moment_pic_longitude: [6.0, 6.0, 0.0, 0.0],
            ..Details::default()
        };
        let media = snapshots.media(&frames, &details);
        let told: Vec<_> = media
            .iter()
            .map(|m| (m.t, m.time, m.latitude, m.data[m.data.len() - 1]))
            .collect();
        assert_eq!(
            told,
            [
                (10.0, MediaTime::Taken, Some(47.1), 1),
                (70.0, MediaTime::Written, None, 3),
                (99.0, MediaTime::Written, Some(47.3), 2),
            ]
        );
        assert_eq!((media[0].width, media[0].height), (Some(1280), Some(720)));
        assert_eq!(time_at(&frames, (47.02, 6.0)), None);
    }

    #[test]
    fn a_size_is_not_found_in_a_cut_image() {
        assert_eq!(jpeg_size(&image(640, 360, 0)), Some((640, 360)));
        assert_eq!(jpeg_size(&image(640, 360, 0)[..14]), None);
        assert_eq!(jpeg_size(&[0xFF, 0xD8]), None);
    }
}
