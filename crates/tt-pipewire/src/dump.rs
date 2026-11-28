//! Parsing of `pw-dump` JSON output into [`AudioNode`]s.

use serde_json::Value;

use crate::error::{BackendError, Result};
use crate::types::{AudioNode, Direction, NodeKind};

/// Parse the output of `pw-dump` and return all audio input / output nodes.
///
/// Volumes are left as `None`; they are filled in via `wpctl get-volume`.
pub fn parse_nodes(json: &str) -> Result<Vec<AudioNode>> {
    let objects: Vec<Value> = serde_json::from_str(json)
        .map_err(|e| BackendError::Parse { cmd: "pw-dump".into(), reason: e.to_string() })?;

    let mut nodes: Vec<AudioNode> = objects.iter().filter_map(node_from_object).collect();
    nodes.sort_by(|a, b| {
        (a.direction as u8, a.description.to_lowercase())
            .cmp(&(b.direction as u8, b.description.to_lowercase()))
    });
    Ok(nodes)
}

fn node_from_object(obj: &Value) -> Option<AudioNode> {
    if obj.get("type")?.as_str()? != "PipeWire:Interface:Node" {
        return None;
    }
    let id = u32::try_from(obj.get("id")?.as_u64()?).ok()?;
    let props = obj.get("info")?.get("props")?;
    let prop = |key: &str| props.get(key).and_then(Value::as_str);

    let media_class = prop("media.class")?.to_string();
    let direction = match media_class.as_str() {
        "Audio/Source" | "Audio/Source/Virtual" => Direction::Input,
        "Audio/Sink" => Direction::Output,
        // Streams (including our own pw-loopback / pw-record), video, MIDI, ...
        _ => return None,
    };

    let name = prop("node.name")?.to_string();
    let description = prop("node.description").or_else(|| prop("node.nick")).unwrap_or(&name).to_string();
    let kind = classify(&name, props);

    Some(AudioNode { id, name, description, direction, kind, media_class, volume: None, muted: None })
}

/// Best-effort guess of where a node lives, based on its name and properties.
pub fn classify(name: &str, props: &Value) -> NodeKind {
    let prop = |key: &str| props.get(key).and_then(Value::as_str).unwrap_or("");
    let has = |key: &str| props.get(key).is_some();

    let api = prop("device.api");
    let factory = prop("factory.name");

    if api == "bluez5" || name.starts_with("bluez_") {
        NodeKind::Bluetooth
    } else if name.starts_with("raop_sink")
        || name.starts_with("tunnel.")
        || name.starts_with("roc")
        || name.starts_with("rtp")
        || has("raop.ip")
        || has("tunnel.server")
        || factory.contains("raop")
        || props.get("node.network").and_then(Value::as_bool).unwrap_or(false)
    {
        NodeKind::Network
    } else if api == "alsa" || name.starts_with("alsa_") {
        NodeKind::Local
    } else {
        NodeKind::Virtual
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"[
      {"id": 0, "type": "PipeWire:Interface:Core", "info": {}},
      {"id": 42, "type": "PipeWire:Interface:Node", "info": {"props": {
          "media.class": "Audio/Source",
          "node.name": "alsa_input.usb-BurrBrown_from_Texas_Instruments_USB_AUDIO_CODEC-00.analog-stereo",
          "node.description": "USB AUDIO  CODEC Analog Stereo",
          "device.api": "alsa"}}},
      {"id": 57, "type": "PipeWire:Interface:Node", "info": {"props": {
          "media.class": "Audio/Sink",
          "node.name": "raop_sink.Sonos-5E8D2A7C91B3.local.192.168.1.42.7000",
          "node.description": "Sonos Living Room",
          "raop.ip": "192.168.1.42"}}},
      {"id": 60, "type": "PipeWire:Interface:Node", "info": {"props": {
          "media.class": "Audio/Sink",
          "node.name": "bluez_output.00_11_22_33_44_55.1",
          "device.api": "bluez5"}}},
      {"id": 61, "type": "PipeWire:Interface:Node", "info": {"props": {
          "media.class": "Stream/Output/Audio",
          "node.name": "output.loopback-1234-18"}}},
      {"id": 62, "type": "PipeWire:Interface:Node", "info": {"props": {
          "media.class": "Audio/Sink",
          "node.name": "my-null-sink"}}}
    ]"#;

    #[test]
    fn parses_inputs_and_outputs() {
        let nodes = parse_nodes(SAMPLE).unwrap();
        assert_eq!(nodes.len(), 4, "streams and non-nodes are skipped");

        let input = nodes.iter().find(|n| n.id == 42).unwrap();
        assert_eq!(input.direction, Direction::Input);
        assert_eq!(input.kind, NodeKind::Local);

        let sonos = nodes.iter().find(|n| n.id == 57).unwrap();
        assert_eq!(sonos.direction, Direction::Output);
        assert_eq!(sonos.kind, NodeKind::Network);
        assert_eq!(sonos.description, "Sonos Living Room");

        let bt = nodes.iter().find(|n| n.id == 60).unwrap();
        assert_eq!(bt.kind, NodeKind::Bluetooth);
        assert_eq!(bt.description, bt.name, "falls back to node.name");

        assert_eq!(nodes.iter().find(|n| n.id == 62).unwrap().kind, NodeKind::Virtual);
    }

    #[test]
    fn inputs_sort_before_outputs() {
        let nodes = parse_nodes(SAMPLE).unwrap();
        assert_eq!(nodes[0].direction, Direction::Input);
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_nodes("not json").is_err());
    }
}
