//! Wrappers around `wpctl` (WirePlumber control).

use crate::command::run;
use crate::error::{BackendError, Result};

/// Upper bound passed to `wpctl set-volume --limit`.
pub const MAX_VOLUME: f32 = 1.5;

/// Parse `wpctl get-volume` output, e.g. `Volume: 0.40` or `Volume: 0.40 [MUTED]`.
pub fn parse_volume(output: &str) -> Result<(f32, bool)> {
    let err = || BackendError::Parse { cmd: "wpctl get-volume".into(), reason: output.trim().into() };
    let rest = output.trim().strip_prefix("Volume:").ok_or_else(err)?;
    let mut parts = rest.split_whitespace();
    let volume: f32 = parts.next().ok_or_else(err)?.parse().map_err(|_| err())?;
    let muted = parts.any(|p| p == "[MUTED]");
    Ok((volume, muted))
}

pub async fn get_volume(wpctl: &str, id: u32) -> Result<(f32, bool)> {
    parse_volume(&run(wpctl, &["get-volume", &id.to_string()]).await?)
}

pub async fn set_volume(wpctl: &str, id: u32, volume: f32) -> Result<()> {
    if !volume.is_finite() || !(0.0..=MAX_VOLUME).contains(&volume) {
        return Err(BackendError::InvalidArgument(format!(
            "volume must be between 0.0 and {MAX_VOLUME}, got {volume}"
        )));
    }
    let limit = MAX_VOLUME.to_string();
    let vol = format!("{volume:.3}");
    run(wpctl, &["set-volume", "--limit", &limit, &id.to_string(), &vol]).await?;
    Ok(())
}

pub async fn set_mute(wpctl: &str, id: u32, muted: bool) -> Result<()> {
    run(wpctl, &["set-mute", &id.to_string(), if muted { "1" } else { "0" }]).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_volume() {
        assert_eq!(parse_volume("Volume: 0.40\n").unwrap(), (0.40, false));
    }

    #[test]
    fn parses_muted_volume() {
        assert_eq!(parse_volume("Volume: 1.00 [MUTED]").unwrap(), (1.0, true));
    }

    #[test]
    fn rejects_unexpected_output() {
        assert!(parse_volume("Translate ID failed").is_err());
    }
}
