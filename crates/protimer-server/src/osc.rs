//! OSC control surface, Bitfocus-Companion-generic-OSC friendly: flat
//! addresses, simple i32/string args, no wildcards required.
//!
//! /protimer/timer/start|pause|toggle|reset
//! /protimer/timer/adjust <i32 seconds>
//! /protimer/cue/next|prev
//! /protimer/cue/jump <i32 index, 0-based>
//! /protimer/trt/start|pause|reset
//! /protimer/message/set <s text> [i32 flash] [i32 autoclear_s]
//! /protimer/message/preset <i32 n, 1-based>   (resolved app-side)
//! /protimer/message/clear
//! /protimer/display/blackout <i32 0|1>
//! /protimer/display/flash

use crate::ack::{make_request, RemoteRequest};
use crate::remote::RemoteCommandV1;
use protimer_core::CommandSource;
use rosc::{OscMessage, OscPacket, OscType};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;

fn arg_i32(msg: &OscMessage, idx: usize) -> Option<i32> {
    match msg.args.get(idx)? {
        OscType::Int(i) => Some(*i),
        OscType::Long(l) => Some(*l as i32),
        OscType::Float(f) => Some(*f as i32),
        OscType::Double(d) => Some(*d as i32),
        _ => None,
    }
}

fn arg_str(msg: &OscMessage, idx: usize) -> Option<String> {
    match msg.args.get(idx)? {
        OscType::String(s) => Some(s.clone()),
        _ => None,
    }
}

/// OSC goes through the same `RemoteCommandV1` allowlist + bounds as
/// HTTP/WS — it is a remote surface, not an internal one.
pub fn translate(msg: &OscMessage) -> Option<RemoteCommandV1> {
    use RemoteCommandV1::*;
    let cmd = match msg.addr.as_str() {
        "/protimer/timer/start" => StartTimer,
        "/protimer/timer/pause" => PauseTimer,
        "/protimer/timer/toggle" => ToggleTimer,
        "/protimer/timer/reset" => ResetTimer,
        "/protimer/timer/adjust" => AdjustTimer {
            delta_ms: arg_i32(msg, 0)? as i64 * 1000,
        },
        "/protimer/cue/next" => NextCue,
        "/protimer/cue/prev" => PrevCue,
        "/protimer/cue/jump" => JumpToIndex {
            index: arg_i32(msg, 0)?.max(0) as usize,
        },
        "/protimer/trt/start" => StartTrt,
        "/protimer/trt/pause" => PauseTrt,
        "/protimer/trt/reset" => ResetTrt,
        "/protimer/message/set" => SetMessage {
            text: arg_str(msg, 0)?,
            flash: arg_i32(msg, 1).unwrap_or(0) != 0,
            auto_clear_ms: arg_i32(msg, 2).map(|s| s.max(0) as u64 * 1000),
        },
        "/protimer/message/preset" => MessagePreset {
            n: arg_i32(msg, 0)?.max(1) as u32,
        },
        "/protimer/message/clear" => ClearMessage,
        "/protimer/display/blackout" => Blackout {
            on: arg_i32(msg, 0)? != 0,
        },
        "/protimer/display/flash" => FlashDisplays,
        _ => return None,
    };
    Some(cmd)
}

/// Deepest bundle nesting accepted. Real controllers send flat messages or a
/// single bundle.
const MAX_BUNDLE_DEPTH: usize = 16;

/// The OSC decoder recurses once per nested bundle, and one datagram has room
/// for thousands — enough to overflow the stack, which aborts the process.
/// Every level needs its own `#bundle` tag, so counting tags bounds the depth
/// without parsing anything.
fn nesting_is_sane(datagram: &[u8]) -> bool {
    const TAG: &[u8] = b"#bundle";
    datagram
        .windows(TAG.len())
        .filter(|w| *w == TAG)
        .nth(MAX_BUNDLE_DEPTH)
        .is_none()
}

fn flatten(packet: OscPacket, out: &mut Vec<OscMessage>) {
    match packet {
        OscPacket::Message(msg) => out.push(msg),
        OscPacket::Bundle(bundle) => {
            for inner in bundle.content {
                flatten(inner, out);
            }
        }
    }
}

/// Every message in one datagram; empty if it is malformed or hostile.
fn decode(datagram: &[u8]) -> Vec<OscMessage> {
    let mut messages = Vec::new();
    if nesting_is_sane(datagram) {
        if let Ok((_, packet)) = rosc::decoder::decode_udp(datagram) {
            flatten(packet, &mut messages);
        }
    }
    messages
}

pub async fn run_osc_listener(socket: UdpSocket, cmd_tx: mpsc::Sender<RemoteRequest>) {
    let mut buf = vec![0u8; 65_536];
    loop {
        let Ok((len, _peer)) = socket.recv_from(&mut buf).await else {
            continue;
        };
        for msg in &decode(&buf[..len]) {
            if let Some(remote) = translate(msg) {
                // Bounds enforced at the same boundary as HTTP/WS.
                let Ok(cmd) = remote.into_command() else {
                    continue;
                };
                // OSC is fire-and-forget (UDP); no ack reply path.
                let (req, _) = make_request(None, cmd, CommandSource::Osc, false);
                let _ = cmd_tx.send(req).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(addr: &str, args: Vec<OscType>) -> OscMessage {
        OscMessage {
            addr: addr.to_string(),
            args,
        }
    }

    #[test]
    fn nested_bundles_are_bounded() {
        let nest = |levels: usize| {
            let mut packet = b"/protimer/timer/start\0\0\0,\0\0\0".to_vec();
            for _ in 0..levels {
                let mut outer = b"#bundle\0\0\0\0\0\0\0\0\x01".to_vec();
                outer.extend((packet.len() as u32).to_be_bytes());
                outer.extend(&packet);
                packet = outer;
            }
            packet
        };
        assert_eq!(decode(&nest(0)).len(), 1);
        assert_eq!(decode(&nest(MAX_BUNDLE_DEPTH)).len(), 1);
        assert_eq!(decode(&nest(MAX_BUNDLE_DEPTH + 1)).len(), 0);
        // As deep as one datagram can hold: overflows the stack, and so aborts
        // the process, if it ever reaches the decoder.
        assert_eq!(decode(&nest(3_200)).len(), 0);
    }

    #[test]
    fn transport_addresses() {
        assert_eq!(
            translate(&msg("/protimer/timer/start", vec![])),
            Some(RemoteCommandV1::StartTimer)
        );
        assert_eq!(
            translate(&msg("/protimer/timer/toggle", vec![])),
            Some(RemoteCommandV1::ToggleTimer)
        );
        assert_eq!(
            translate(&msg("/protimer/cue/next", vec![])),
            Some(RemoteCommandV1::NextCue)
        );
    }

    #[test]
    fn adjust_seconds_to_ms() {
        assert_eq!(
            translate(&msg("/protimer/timer/adjust", vec![OscType::Int(-60)])),
            Some(RemoteCommandV1::AdjustTimer { delta_ms: -60_000 })
        );
        // Companion sometimes sends floats.
        assert_eq!(
            translate(&msg("/protimer/timer/adjust", vec![OscType::Float(30.0)])),
            Some(RemoteCommandV1::AdjustTimer { delta_ms: 30_000 })
        );
        // Missing arg -> ignored, not a crash.
        assert_eq!(translate(&msg("/protimer/timer/adjust", vec![])), None);
    }

    #[test]
    fn message_set_variants() {
        assert_eq!(
            translate(&msg(
                "/protimer/message/set",
                vec![
                    OscType::String("WRAP UP".into()),
                    OscType::Int(1),
                    OscType::Int(30)
                ]
            )),
            Some(RemoteCommandV1::SetMessage {
                text: "WRAP UP".into(),
                flash: true,
                auto_clear_ms: Some(30_000),
            })
        );
        assert_eq!(
            translate(&msg(
                "/protimer/message/set",
                vec![OscType::String("HI".into())]
            )),
            Some(RemoteCommandV1::SetMessage {
                text: "HI".into(),
                flash: false,
                auto_clear_ms: None,
            })
        );
    }

    #[test]
    fn message_preset_translates() {
        assert_eq!(
            translate(&msg("/protimer/message/preset", vec![OscType::Int(2)])),
            Some(RemoteCommandV1::MessagePreset { n: 2 })
        );
        // Bounds enforced at into_command: preset 99 is rejected there.
        assert!(RemoteCommandV1::MessagePreset { n: 99 }
            .into_command()
            .is_err());
        assert!(RemoteCommandV1::MessagePreset { n: 1 }
            .into_command()
            .is_ok());
    }

    #[test]
    fn blackout_and_unknown() {
        assert_eq!(
            translate(&msg("/protimer/display/blackout", vec![OscType::Int(1)])),
            Some(RemoteCommandV1::Blackout { on: true })
        );
        assert_eq!(translate(&msg("/some/other/thing", vec![])), None);
    }
}
