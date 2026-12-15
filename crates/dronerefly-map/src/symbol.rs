//! Symbols over the map: icons at places, of a size on the screen whatever their distance,
//! over the land, the lines and the models. Only the globe hides them.

use std::sync::Arc;

use crate::geo::Local;
use crate::math::Vec3;

/// Symbols over the map, in a frame of their own, each drawn over those before it
#[derive(Debug, Clone)]
pub struct SymbolLayer {
    /// The frame their places are in
    pub origin: Local,
    /// Shared, so that a layer of many that stay as they are is made once, not at each frame
    pub symbols: Arc<[Symbol]>,
}

impl SymbolLayer {
    /// Whether another layer draws the very same symbols
    pub fn same(&self, other: &SymbolLayer) -> bool {
        self.origin == other.origin
            && (Arc::ptr_eq(&self.symbols, &other.symbols) || self.symbols == other.symbols)
    }
}

/// A symbol over the map: an icon at a place
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Symbol {
    /// In its layer's frame, its height above the sea
    pub position: Vec3,
    pub icon: Disc,
}

/// A disc, as an icon: in a color, with a ring around it or not
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Disc {
    /// In pixels, to the middle of its ring
    pub radius: f32,
    /// In sRGB
    pub color: [u8; 4],
    /// The width of the ring over its edge, half of it inside, in pixels; 0: none
    pub ring_width: f32,
    /// The ring's color, in sRGB
    pub ring: [u8; 4],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_draws_the_same_with_the_same_symbols() {
        let symbol = Symbol {
            position: [1.0, 2.0, 300.0],
            icon: Disc {
                radius: 6.0,
                color: [0, 0, 255, 255],
                ring_width: 2.0,
                ring: [0, 0, 0, 255],
            },
        };
        let layer = |symbols: Vec<Symbol>| SymbolLayer {
            origin: Local::new(45.0, 6.0),
            symbols: symbols.into(),
        };
        let one = layer(vec![symbol]);
        assert!(one.same(&one.clone()));
        // Made again as it was
        assert!(one.same(&layer(vec![symbol])));
        let mut larger = symbol;
        larger.icon.radius = 9.0;
        assert!(!one.same(&layer(vec![larger])));
        assert!(!one.same(&layer(vec![symbol, symbol])));
        let elsewhere = SymbolLayer {
            origin: Local::new(46.0, 6.0),
            ..one.clone()
        };
        assert!(!one.same(&elsewhere));
    }
}
