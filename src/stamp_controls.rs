use implicit_forge::scene::{Stamp, StampOp, StampShape};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Center(usize),
    Radius,
    CornerRadius,
    Extent(usize),
    Height,
    SegmentHalfLength,
    Blend,
}

impl Field {
    pub fn dimensions(stamp: Stamp) -> &'static [Self] {
        use Field::*;
        let smooth = matches!(stamp.op, StampOp::Smooth | StampOp::SmoothSubtract);
        match (stamp.shape, smooth) {
            (StampShape::Box, false) => &[Extent(0), Extent(1), Extent(2)],
            (StampShape::Box, true) => &[Extent(0), Extent(1), Extent(2), Blend],
            (StampShape::Cylinder, false) => &[Radius, Height],
            (StampShape::Cylinder, true) => &[Radius, Height, Blend],
            (StampShape::Capsule, false) => &[Radius, SegmentHalfLength],
            (StampShape::Capsule, true) => &[Radius, SegmentHalfLength, Blend],
            (StampShape::RoundedBox, false) => &[Extent(0), Extent(1), Extent(2), CornerRadius],
            (StampShape::RoundedBox, true) => {
                &[Extent(0), Extent(1), Extent(2), CornerRadius, Blend]
            }
            (_, false) => &[Radius],
            (_, true) => &[Radius, Blend],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Center(i) => ["Center X", "Center Y", "Center Z"][i],
            Self::Extent(i) => ["Outer width", "Outer height", "Outer depth"][i],
            Self::Radius => "Radius",
            Self::CornerRadius => "Corner radius",
            Self::Height => "Height",
            Self::SegmentHalfLength => "Segment half-length",
            Self::Blend => "Blend width",
        }
    }

    pub fn value(self, stamp: Stamp) -> f32 {
        match self {
            Self::Center(i) => stamp.center[i],
            Self::Extent(i) => stamp.half_extents[i] * 2.,
            Self::Radius => stamp.size,
            Self::CornerRadius => stamp.size,
            Self::Height => stamp.half_height * 2.,
            Self::SegmentHalfLength => stamp.half_height,
            Self::Blend => stamp.blend,
        }
    }

    pub fn range(self) -> (f32, f32) {
        match self {
            Self::Center(_) => (-2., 2.),
            Self::Extent(_) | Self::Height => (0.10, 4.),
            Self::Radius => (0.15, 1.5),
            Self::CornerRadius => (0.02, 1.5),
            Self::SegmentHalfLength => (0.05, 2.),
            Self::Blend => (0., 1.),
        }
    }

    pub fn fraction(self, stamp: Stamp) -> f32 {
        let (min, max) = self.range();
        (self.value(stamp) - min) / (max - min)
    }

    pub fn set(self, stamp: &mut Stamp, fraction: f32) {
        let (min, max) = self.range();
        self.set_value(stamp, min + (max - min) * fraction.clamp(0., 1.));
    }

    pub fn set_value(self, stamp: &mut Stamp, value: f32) {
        match self {
            Self::Center(i) => stamp.center[i] = value,
            Self::Extent(i) => stamp.half_extents[i] = value * 0.5,
            Self::Radius | Self::CornerRadius => stamp.size = value,
            Self::Height => stamp.half_height = value * 0.5,
            Self::SegmentHalfLength => stamp.half_height = value,
            Self::Blend => stamp.blend = value,
        }
    }
}
