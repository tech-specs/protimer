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

use crate::remote::RemoteCommandV1;
use protimer_core::{Command, CommandSource};
use rosc::{OscMessage, OscPacket, OscType};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;

/// Extra OSC intents that need app-side context to resolve into commands.
/// OSC goes through the same `RemoteCommandV1` allowlist + bounds as
/// HTTP/WS — it is a remote surface, not an internal one.
#[derive(Debug, Clone, PartialEq)]
pub enum OscIntent {
    Command(RemoteCommandV1),
    /// 1-based preset number; the app resolves it against project settings.
    MessagePreset(u32),
}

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

pub fn translate(msg: &OscMessage) -> Option<OscIntent> {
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
        "/protimer/message/preset" => {
            return Some(OscIntent::MessagePreset(arg_i32(msg, 0)?.max(1) as u32))
        }
        "/protimer/message/clear" => ClearMessage,
        "/protimer/display/blackout" => Blackout {
            on: arg_i32(msg, 0)? != 0,
        },
        "/protimer/display/flash" => FlashDisplays,
        _ => return None,
    };
    Some(OscIntent::Command(cmd))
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

pub async fn run_osc_listener(
    socket: UdpSocket,
    cmd_tx: mpsc::Sender<(Command, CommandSource)>,
) {
    let mut buf = vec![0u8; 65_536];
    loop {
        let Ok((len, _peer)) = socket.recv_from(&mut buf).await else {
            continue;
        };
        let Ok((_, packet)) = rosc::decoder::decode_udp(&buf[..len]) else {
            continue;
        };
        let mut messages = Vec::new();
        flatten(packet, &mut messages);
        for msg in &messages {
            match translate(msg) {
                Some(OscIntent::Command(remote)) => {
                    // Bounds enforced at the same boundary as HTTP/WS.
                    let Ok(cmd) = remote.into_command() else {
                        continue;
                    };
                    let _ = cmd_tx.send((cmd, CommandSource::Osc)).await;
                }
                Some(OscIntent::MessagePreset(_)) => {
                    // Needs project context; app layer subscribes via a
                    // dedicated channel in a later iteration. For now the
                    // explicit /message/set path covers Companion setups.
                }
                None => {}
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
    fn transport_addresses() {
        assert_eq!(
            translate(&msg("/protimer/timer/start", vec![])),
            Some(OscIntent::Command(RemoteCommandV1::StartTimer))
        );
        assert_eq!(
            translate(&msg("/protimer/timer/toggle", vec![])),
            Some(OscIntent::Command(RemoteCommandV1::ToggleTimer))
        );
        assert_eq!(
            translate(&msg("/protimer/cue/next", vec![])),
            Some(OscIntent::Command(RemoteCommandV1::NextCue))
        );
    }

    #[test]
    fn adjust_seconds_to_ms() {
        assert_eq!(
            translate(&msg("/protimer/timer/adjust", vec![OscType::Int(-60)])),
            Some(OscIntent::Command(RemoteCommandV1::AdjustTimer { delta_ms: -60_000 }))
        );
        // Companion sometimes sends floats.
        assert_eq!(
            translate(&msg("/protimer/timer/adjust", vec![OscType::Float(30.0)])),
            Some(OscIntent::Command(RemoteCommandV1::AdjustTimer { delta_ms: 30_000 }))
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
            Some(OscIntent::Command(RemoteCommandV1::SetMessage {
                text: "WRAP UP".into(),
                flash: true,
                auto_clear_ms: Some(30_000),
            }))
        );
        assert_eq!(
            translate(&msg(
                "/protimer/message/set",
                vec![OscType::String("HI".into())]
            )),
            Some(OscIntent::Command(RemoteCommandV1::SetMessage {
                text: "HI".into(),
                flash: false,
                auto_clear_ms: None,
            }))
        );
    }

    #[test]
    fn blackout_and_unknown() {
        assert_eq!(
            translate(&msg("/protimer/display/blackout", vec![OscType::Int(1)])),
            Some(OscIntent::Command(RemoteCommandV1::Blackout { on: true }))
        );
        assert_eq!(translate(&msg("/some/other/thing", vec![])), None);
    }
}
