//! The images a log holds: the records of the channel `media`, in a stream of their own.

use std::fmt;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// An image of the log
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Media {
    /// Seconds since the flight's time 0: when it was taken, or when the log wrote it, as `time`
    /// tells
    pub t: f64,
    pub time: MediaTime,
    pub kind: MediaKind,
    /// The type of its content: `image/jpeg`
    pub mime: String,
    /// Pixels
    #[serde(default)]
    pub width: Option<u32>,
    /// Pixels
    #[serde(default)]
    pub height: Option<u32>,
    /// Degrees, where it was taken, when the log tells
    #[serde(default)]
    pub latitude: Option<f64>,
    /// Degrees
    #[serde(default)]
    pub longitude: Option<f64>,
    /// Its file, as the log holds it. Apart from the other fields, which are written as text
    #[serde(skip, default = "no_data")]
    pub data: Arc<[u8]>,
}

impl Media {
    /// The extension of its file, that of a JPEG when its type isn't known
    pub fn extension(&self) -> &'static str {
        match self.mime.as_str() {
            "image/png" => "png",
            "image/webp" => "webp",
            _ => "jpg",
        }
    }
}

fn no_data() -> Arc<[u8]> {
    Arc::from([])
}

/// Without the bytes of its file, but their number
impl fmt::Debug for Media {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Media")
            .field("t", &self.t)
            .field("time", &self.time)
            .field("kind", &self.kind)
            .field("mime", &self.mime)
            .field("size", &(self.width, self.height))
            .field("position", &(self.latitude, self.longitude))
            .field("bytes", &self.data.len())
            .finish()
    }
}

/// What the time of an image is
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaTime {
    /// When it was taken: found from where it was, or told by the log
    Taken,
    /// When the log wrote it, some time after it was taken. Also what a reader takes one of a
    /// later version for: nothing it can rely on
    #[serde(other)]
    Written,
}

/// What an image is
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    /// What the pilot saw on the screen, kept by the app: smaller than a photo of the camera
    Snapshot,
    /// A photo of the camera
    Photo,
    /// One of a later version
    #[serde(other)]
    Other,
}
