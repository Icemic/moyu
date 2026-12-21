use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoyuLogicalSize(u32, u32);

impl MoyuLogicalSize {
    pub fn width(&self) -> u32 {
        self.0
    }

    pub fn height(&self) -> u32 {
        self.1
    }

    pub fn as_tuple(&self) -> (u32, u32) {
        (self.0, self.1)
    }
}

impl std::str::FromStr for MoyuLogicalSize {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts = s.split('x');
        let x = parts
            .next()
            .map(|s| s.parse())
            .ok_or(anyhow::anyhow!("expected format: <width>x<height>"))??;
        let y = parts
            .next()
            .map(|s| s.parse())
            .ok_or(anyhow::anyhow!("expected format: <width>x<height>"))??;
        if parts.next().is_some() {
            anyhow::bail!("expected format: <width>x<height>");
        }
        Ok(MoyuLogicalSize(x, y))
    }
}

impl std::fmt::Display for MoyuLogicalSize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}x{}", self.0, self.1)
    }
}

impl Serialize for MoyuLogicalSize {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::ser::Serializer,
    {
        self.to_string().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for MoyuLogicalSize {
    fn deserialize<D>(deserializer: D) -> Result<MoyuLogicalSize, D::Error>
    where
        D: serde::de::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

/// How the engine's logical stage coordinate space is sized.
///
/// Configured in `index.json` as either `"<width>x<height>"` (a fixed virtual
/// canvas letterboxed uniformly inside the surface) or `"auto"` (track the
/// surface logical size 1:1 on startup and every resize).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageSizeConfig {
    /// Track the current surface logical size automatically.
    Auto,
    /// Fixed logical stage dimensions uniformly fitted into the surface.
    Fixed(MoyuLogicalSize),
}

impl StageSizeConfig {
    /// Resolve the stage logical dimensions for a given surface logical size.
    pub fn resolve(&self, surface_logical: (f64, f64)) -> (f64, f64) {
        match *self {
            Self::Auto => surface_logical,
            Self::Fixed(size) => (size.width() as f64, size.height() as f64),
        }
    }
}

impl std::str::FromStr for StageSizeConfig {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        if trimmed.eq_ignore_ascii_case("auto") {
            return Ok(Self::Auto);
        }
        trimmed
            .parse::<MoyuLogicalSize>()
            .map(Self::Fixed)
            .map_err(|_| anyhow::anyhow!("expected \"auto\" or <width>x<height>"))
    }
}

impl std::fmt::Display for StageSizeConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Auto => f.write_str("auto"),
            Self::Fixed(size) => size.fmt(f),
        }
    }
}

impl Serialize for StageSizeConfig {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::ser::Serializer,
    {
        self.to_string().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for StageSizeConfig {
    fn deserialize<D>(deserializer: D) -> Result<StageSizeConfig, D::Error>
    where
        D: serde::de::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_size_config_parses_auto_and_fixed() {
        assert_eq!(
            "auto".parse::<StageSizeConfig>().unwrap(),
            StageSizeConfig::Auto
        );
        assert_eq!(
            " AUTO ".parse::<StageSizeConfig>().unwrap(),
            StageSizeConfig::Auto
        );
        assert_eq!(
            "1920x1080".parse::<StageSizeConfig>().unwrap(),
            StageSizeConfig::Fixed(MoyuLogicalSize(1920, 1080))
        );
        assert!("1920x1080x2".parse::<StageSizeConfig>().is_err());
        assert!("invalid".parse::<StageSizeConfig>().is_err());
    }

    #[test]
    fn stage_size_config_json_roundtrip() {
        let auto_json = serde_json::to_string(&StageSizeConfig::Auto).unwrap();
        assert_eq!(auto_json, "\"auto\"");
        assert_eq!(
            serde_json::from_str::<StageSizeConfig>(&auto_json).unwrap(),
            StageSizeConfig::Auto
        );

        let fixed = StageSizeConfig::Fixed(MoyuLogicalSize(1280, 720));
        let fixed_json = serde_json::to_string(&fixed).unwrap();
        assert_eq!(fixed_json, "\"1280x720\"");
        assert_eq!(
            serde_json::from_str::<StageSizeConfig>(&fixed_json).unwrap(),
            fixed
        );
    }

    #[test]
    fn stage_size_config_resolves_surface_or_fixed() {
        assert_eq!(
            StageSizeConfig::Auto.resolve((1440.0, 900.0)),
            (1440.0, 900.0)
        );
        let fixed = StageSizeConfig::Fixed(MoyuLogicalSize(1280, 720));
        assert_eq!(fixed.resolve((1440.0, 900.0)), (1280.0, 720.0));
    }
}
