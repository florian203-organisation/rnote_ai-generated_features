// Imports
use core::fmt::Display;
use serde::{Deserialize, Serialize};

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    num_derive::FromPrimitive,
    num_derive::ToPrimitive,
)]
#[serde(rename = "layout")]
pub enum Layout {
    #[serde(rename = "fixed_size")]
    FixedSize,
    #[serde(rename = "continuous_vertical", alias = "endless_vertical")]
    ContinuousVertical,
    #[serde(rename = "semi_infinite")]
    SemiInfinite,
    #[serde(rename = "infinite")]
    Infinite,
    #[serde(rename = "fixed_with_margin")]
    FixedWithMargin,
}

impl Default for Layout {
    fn default() -> Self {
        Self::Infinite
    }
}

impl TryFrom<u32> for Layout {
    type Error = anyhow::Error;

    fn try_from(value: u32) -> Result<Self, Self::Error> {
        num_traits::FromPrimitive::from_u32(value)
            .ok_or_else(|| anyhow::anyhow!("Layout try_from::<u32>() for value {} failed", value))
    }
}

impl std::str::FromStr for Layout {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "fixed-size" => Ok(Self::FixedSize),
            "continuous-vertical" => Ok(Self::ContinuousVertical),
            "semi-infinite" => Ok(Self::SemiInfinite),
            "infinite" => Ok(Self::Infinite),
            "fixed-with-margin" => Ok(Self::FixedWithMargin),
            s => Err(anyhow::anyhow!(
                "Layout from_string failed, invalid name: {s}"
            )),
        }
    }
}

impl Display for Layout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Layout::FixedSize => write!(f, "fixed-size"),
            Layout::ContinuousVertical => write!(f, "continuous-vertical"),
            Layout::SemiInfinite => write!(f, "semi-infinite"),
            Layout::Infinite => write!(f, "infinite"),
            Layout::FixedWithMargin => write!(f, "fixed-with-margin"),
        }
    }
}

impl Layout {
    /// checks if the layout is constrained in the horizontal direction
    pub fn is_fixed_width(&self) -> bool {
        self.is_paged() || *self == Layout::ContinuousVertical
    }

    pub fn is_paged(self) -> bool {
        matches!(self, Self::FixedSize | Self::FixedWithMargin)
    }

    pub fn writable_margin(self) -> bool {
        self == Self::FixedWithMargin
    }
}
