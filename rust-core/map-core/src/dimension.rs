//! Vanilla dimensions and their vertical extents.

/// Half-open vertical block range `[min_y, max_y)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HeightRange {
    /// Lowest buildable Y (inclusive).
    pub min_y: i32,
    /// Build limit (exclusive).
    pub max_y: i32,
}

impl HeightRange {
    /// Number of block layers in the range.
    pub const fn height(self) -> u32 {
        self.max_y.abs_diff(self.min_y)
    }

    /// Whether `y` lies inside the range.
    pub const fn contains(self, y: i32) -> bool {
        y >= self.min_y && y < self.max_y
    }
}

/// One of the three vanilla dimensions.
///
/// The numeric ids are part of the C ABI (see `map-ffi`) and must stay stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(i32)]
pub enum Dimension {
    /// `minecraft:overworld`.
    Overworld = 0,
    /// `minecraft:the_nether`.
    Nether = 1,
    /// `minecraft:the_end`.
    End = 2,
}

impl Dimension {
    /// All dimensions, in id order.
    pub const ALL: [Self; 3] = [Self::Overworld, Self::Nether, Self::End];

    /// Stable numeric id used across the FFI boundary.
    pub const fn id(self) -> i32 {
        self as i32
    }

    /// Inverse of [`Dimension::id`].
    pub const fn from_id(id: i32) -> Option<Self> {
        match id {
            0 => Some(Self::Overworld),
            1 => Some(Self::Nether),
            2 => Some(Self::End),
            _ => None,
        }
    }

    /// Namespaced registry key, e.g. `minecraft:the_nether`.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Overworld => "minecraft:overworld",
            Self::Nether => "minecraft:the_nether",
            Self::End => "minecraft:the_end",
        }
    }

    /// Parses a registry key. A missing namespace defaults to `minecraft`.
    pub fn from_key(key: &str) -> Option<Self> {
        let path = match key.split_once(':') {
            Some(("minecraft", path)) => path,
            Some(_) => return None,
            None => key,
        };
        match path {
            "overworld" => Some(Self::Overworld),
            "the_nether" => Some(Self::Nether),
            "the_end" => Some(Self::End),
            _ => None,
        }
    }

    /// Default vertical extent of the dimension (vanilla 1.18+ values).
    pub const fn height_range(self) -> HeightRange {
        match self {
            Self::Overworld => HeightRange {
                min_y: -64,
                max_y: 320,
            },
            Self::Nether | Self::End => HeightRange {
                min_y: 0,
                max_y: 256,
            },
        }
    }

    /// Whether the dimension has a solid bedrock ceiling that hides the terrain from above.
    pub const fn has_ceiling(self) -> bool {
        matches!(self, Self::Nether)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_roundtrip_is_stable() {
        assert_eq!(Dimension::Overworld.id(), 0);
        assert_eq!(Dimension::Nether.id(), 1);
        assert_eq!(Dimension::End.id(), 2);
        for d in Dimension::ALL {
            assert_eq!(Dimension::from_id(d.id()), Some(d));
        }
        assert_eq!(Dimension::from_id(-1), None);
        assert_eq!(Dimension::from_id(3), None);
    }

    #[test]
    fn key_roundtrip() {
        for d in Dimension::ALL {
            assert_eq!(Dimension::from_key(d.key()), Some(d));
        }
        assert_eq!(Dimension::from_key("the_end"), Some(Dimension::End));
        assert_eq!(Dimension::from_key("nether"), None);
        assert_eq!(Dimension::from_key("mymod:the_nether"), None);
        assert_eq!(Dimension::from_key(""), None);
    }

    #[test]
    fn height_ranges() {
        let ow = Dimension::Overworld.height_range();
        assert_eq!((ow.min_y, ow.max_y, ow.height()), (-64, 320, 384));
        let nether = Dimension::Nether.height_range();
        assert_eq!((nether.min_y, nether.max_y, nether.height()), (0, 256, 256));
        assert_eq!(Dimension::End.height_range(), nether);
    }

    #[test]
    fn height_range_contains_is_half_open() {
        let r = Dimension::Overworld.height_range();
        assert!(r.contains(-64));
        assert!(r.contains(0));
        assert!(r.contains(319));
        assert!(!r.contains(320));
        assert!(!r.contains(-65));
    }

    #[test]
    fn only_nether_has_ceiling() {
        assert!(Dimension::Nether.has_ceiling());
        assert!(!Dimension::Overworld.has_ceiling());
        assert!(!Dimension::End.has_ceiling());
    }
}
