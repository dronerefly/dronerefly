//! The tiles that are images, imagery and elevation: decoded by the platform, where its work
//! goes on without holding up the frames. As bytes too, for a platform that decodes them apart
//! from the map, in another memory: packed there, unpacked here.

use crate::geo::TileId;
use crate::terrain::Dem;
use crate::tiles::ImageTile;

/// What an image of a tile is
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Raster {
    Imagery,
    Elevation,
}

impl Raster {
    /// Its number in [`pack`]'s bytes, and back
    pub fn number(self) -> u8 {
        match self {
            Raster::Imagery => 0,
            Raster::Elevation => 1,
        }
    }

    pub fn from_number(number: u8) -> Option<Raster> {
        match number {
            0 => Some(Raster::Imagery),
            1 => Some(Raster::Elevation),
            _ => None,
        }
    }
}

/// A tile decoded from its image
#[derive(Debug)]
pub enum RasterTile {
    Image(ImageTile),
    Elevation(Dem),
}

/// The tile in an image (PNG, JPEG, WebP); none if it doesn't decode or isn't square
pub fn decode(raster: Raster, id: TileId, bytes: &[u8]) -> Option<RasterTile> {
    match raster {
        Raster::Imagery => ImageTile::decode(id, bytes).map(RasterTile::Image),
        Raster::Elevation => Dem::decode(id, bytes).map(RasterTile::Elevation),
    }
}

/// A decoded tile as bytes: its size, then its pixels, or its heights
pub fn pack(tile: &RasterTile) -> Vec<u8> {
    let mut out = Vec::new();
    match tile {
        RasterTile::Image(image) => {
            let length = image.rgba.len() + image.mips.iter().map(|m| 8 + m.2.len()).sum::<usize>();
            out.reserve(8 + length);
            out.extend(image.size.to_le_bytes());
            out.extend(&image.rgba);
            out.extend((image.mips.len() as u32).to_le_bytes());
            for (width, height, rgba) in &image.mips {
                out.extend(width.to_le_bytes());
                out.extend(height.to_le_bytes());
                out.extend(rgba);
            }
        }
        RasterTile::Elevation(dem) => {
            out.reserve(4 + dem.heights().len() * 4);
            out.extend(dem.size.to_le_bytes());
            for height in dem.heights() {
                out.extend(height.to_le_bytes());
            }
        }
    }
    out
}

/// The tile [`pack`] made bytes of; none if they aren't one
pub fn unpack(raster: Raster, id: TileId, bytes: &[u8]) -> Option<RasterTile> {
    let mut rest = Reader(bytes);
    let size = rest.number()?;
    let side = size as usize;
    match raster {
        Raster::Imagery => {
            let rgba = rest.take(side * side * 4)?.to_vec();
            let count = rest.number()?;
            let mut mips = Vec::with_capacity(count.min(16) as usize);
            for _ in 0..count {
                let (width, height) = (rest.number()?, rest.number()?);
                let pixels = rest.take(width as usize * height as usize * 4)?.to_vec();
                mips.push((width, height, pixels));
            }
            Some(RasterTile::Image(ImageTile {
                id,
                size,
                rgba,
                mips,
            }))
        }
        Raster::Elevation => {
            let heights = rest
                .take(side * side * 4)?
                .as_chunks::<4>()
                .0
                .iter()
                .map(|bytes| f32::from_le_bytes(*bytes))
                .collect();
            Dem::from_heights(id, size, heights).map(RasterTile::Elevation)
        }
    }
}

/// What is left of packed bytes to read
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(length)?;
        self.0 = tail;
        Some(head)
    }

    fn number(&mut self) -> Option<u32> {
        let (head, tail) = self.0.split_first_chunk::<4>()?;
        self.0 = tail;
        Some(u32::from_le_bytes(*head))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(size: u32, pixel: [u8; 3]) -> Vec<u8> {
        let image = image::RgbImage::from_pixel(size, size, image::Rgb(pixel));
        let mut bytes = Vec::new();
        image
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    }

    #[test]
    fn a_tile_packed_unpacks_the_same() {
        let id = TileId { z: 3, x: 1, y: 2 };
        let bytes = png(8, [128, 10, 0]);
        let Some(RasterTile::Image(image)) = decode(Raster::Imagery, id, &bytes) else {
            panic!("an image");
        };
        let packed = pack(&RasterTile::Image(image.clone()));
        let Some(RasterTile::Image(back)) = unpack(Raster::Imagery, id, &packed) else {
            panic!("an image back");
        };
        assert_eq!(
            (back.size, &back.rgba, &back.mips),
            (image.size, &image.rgba, &image.mips)
        );

        let Some(RasterTile::Elevation(dem)) = decode(Raster::Elevation, id, &bytes) else {
            panic!("heights");
        };
        let packed = pack(&RasterTile::Elevation(dem.clone()));
        let Some(RasterTile::Elevation(back)) = unpack(Raster::Elevation, id, &packed) else {
            panic!("heights back");
        };
        assert_eq!((back.size, back.heights()), (dem.size, dem.heights()));
        assert!(unpack(Raster::Elevation, id, &packed[..packed.len() - 1]).is_none());
    }
}
