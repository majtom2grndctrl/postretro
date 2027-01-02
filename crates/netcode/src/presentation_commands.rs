// Audience-routed presentation and menu commands and their local client intake.
// See: context/lib/networking.md §Presentation events vs. replicated state

use glam::Vec3;
use postretro_entities::SystemCommandFireContext;
use postretro_entities::reactions::system_commands::{Recipients, SystemCommandQueue};
use postretro_entities::{Emitter, ImpactContact, SystemReactionCommand, ThrowSite};
use postretro_foundation::Seat;
use postretro_net::transport::NetServer;
use postretro_net::wire::{
    PresentationCommand, ServerOpenMenu, ServerPresentationMessage, ServerPresentationPayload,
    presentation_name_fits,
};

use crate::asks::{commit_from_wire, commit_to_wire};
use crate::carried_name::carried_name;
use crate::seat::SeatTable;

/// The wire mirror of a presentation command. `None` for any other command; a
/// menu has its own reliable message (`NetServer::send_open_menu`).
/// Entity anchors carry the position captured at fire time. Weapon contact
/// anchors stay on their every-machine path and are never forwarded. An effect
/// name the wire refuses is not sent, with one warning.
pub fn presentation_command_to_wire(
    command: &SystemReactionCommand,
) -> Option<PresentationCommand> {
    Some(match command {
        SystemReactionCommand::PlaySound { sound, bus, at, .. } => PresentationCommand::PlaySound {
            sound: sound.clone(),
            bus: bus.clone(),
            at: match at {
                Some(Emitter::Entity { origin, .. }) => Some(origin.to_array()),
                Some(Emitter::Contacts(_)) => return None,
                None => None,
            },
        },
        SystemReactionCommand::Rumble {
            strong,
            weak,
            duration_ms,
            ..
        } => PresentationCommand::Rumble {
            strong: *strong,
            weak: *weak,
            duration_ms: *duration_ms,
        },
        SystemReactionCommand::FlashScreen {
            color, duration_ms, ..
        } => PresentationCommand::FlashScreen {
            color: *color,
            duration_ms: *duration_ms,
        },
        SystemReactionCommand::Vignette {
            color,
            strength,
            duration_ms,
            ..
        } => PresentationCommand::Vignette {
            color: *color,
            strength: *strength,
            duration_ms: *duration_ms,
        },
        SystemReactionCommand::ScreenShake {
            amplitude,
            duration_ms,
            frequency,
            ..
        } => PresentationCommand::ScreenShake {
            amplitude: *amplitude,
            duration_ms: *duration_ms,
            frequency: *frequency,
        },
        SystemReactionCommand::SpawnParticles { effect, at, .. } => {
            let (point, normal, direction) = match at {
                ThrowSite::Event {
                    emitter: Emitter::Entity { origin, .. },
                    ..
                } => (*origin, Vec3::ZERO, Vec3::ZERO),
                ThrowSite::Event {
                    emitter: Emitter::Contacts(_),
                    ..
                } => return None,
                ThrowSite::Point {
                    point,
                    normal,
                    direction,
                } => (*point, *normal, *direction),
            };
            PresentationCommand::SpawnParticles {
                effect: carried_name("presentation commands", "particle effect", Some(effect))?,
                point: point.to_array(),
                normal: normal.to_array(),
                direction: direction.to_array(),
            }
        }
        // Listed in full so a new command variant fails to build until it is
        // mapped here or deliberately kept off the wire.
        SystemReactionCommand::PushTree { .. }
        | SystemReactionCommand::LoadLevel { .. }
        | SystemReactionCommand::RestartLevel { .. }
        | SystemReactionCommand::ReturnToFrontend { .. }
        | SystemReactionCommand::LeaveSession { .. }
        | SystemReactionCommand::EndSession { .. }
        | SystemReactionCommand::HostSession { .. }
        | SystemReactionCommand::JoinSession { .. }
        | SystemReactionCommand::ContinueRun { .. }
        | SystemReactionCommand::NewRun { .. }
        | SystemReactionCommand::DeleteRun { .. }
        | SystemReactionCommand::SelectCharacter { .. }
        | SystemReactionCommand::CreateCharacter { .. }
        | SystemReactionCommand::DeleteCharacter { .. }
        | SystemReactionCommand::Checkpoint { .. }
        | SystemReactionCommand::SaveRun { .. }
        | SystemReactionCommand::PopTree
        | SystemReactionCommand::Ask(_)
        | SystemReactionCommand::SetState { .. }
        | SystemReactionCommand::SetSentiment { .. }
        | SystemReactionCommand::AdjustSentiment { .. }
        | SystemReactionCommand::SetFriendlyFire { .. }
        | SystemReactionCommand::SetGhostAudio(_)
        | SystemReactionCommand::SetSkyControl(_)
        | SystemReactionCommand::PlaySkyControl(_)
        | SystemReactionCommand::CellWrite { .. }
        | SystemReactionCommand::AppendText { .. }
        | SystemReactionCommand::BackspaceText { .. }
        | SystemReactionCommand::ClearText { .. } => return None,
    })
}

/// The local command a received presentation command becomes: the same one a
/// local reaction enqueues. `None`, with a warning, when a number is not
/// finite or a name is over the wire's bound.
pub fn presentation_command_from_wire(
    command: PresentationCommand,
) -> Option<SystemReactionCommand> {
    let finite = |values: &[f32]| values.iter().all(|value| value.is_finite());
    let (local, numbers): (SystemReactionCommand, Vec<f32>) = match command {
        PresentationCommand::PlaySound { sound, bus, at } => (
            SystemReactionCommand::PlaySound {
                audience: None,
                sound,
                bus,
                at: at.map(|point| {
                    Emitter::Contacts(vec![ImpactContact::new(
                        Vec3::from_array(point),
                        Vec3::ZERO,
                        None,
                    )])
                }),
            },
            at.into_iter().flatten().collect(),
        ),
        PresentationCommand::Rumble {
            strong,
            weak,
            duration_ms,
        } => (
            SystemReactionCommand::Rumble {
                audience: None,
                strong,
                weak,
                duration_ms,
            },
            [strong, duration_ms].into_iter().chain(weak).collect(),
        ),
        PresentationCommand::FlashScreen { color, duration_ms } => (
            SystemReactionCommand::FlashScreen {
                audience: None,
                color,
                duration_ms,
            },
            color.into_iter().chain([duration_ms]).collect(),
        ),
        PresentationCommand::Vignette {
            color,
            strength,
            duration_ms,
        } => (
            SystemReactionCommand::Vignette {
                audience: None,
                color,
                strength,
                duration_ms,
            },
            [strength, duration_ms]
                .into_iter()
                .chain(color.into_iter().flatten())
                .collect(),
        ),
        PresentationCommand::ScreenShake {
            amplitude,
            duration_ms,
            frequency,
        } => (
            SystemReactionCommand::ScreenShake {
                audience: None,
                amplitude,
                duration_ms,
                frequency,
            },
            [amplitude, duration_ms]
                .into_iter()
                .chain(frequency)
                .collect(),
        ),
        PresentationCommand::SpawnParticles {
            effect,
            point,
            normal,
            direction,
        } => {
            if !presentation_name_fits(&effect)
                || ![point, normal, direction].iter().all(|v| finite(v))
            {
                log::warn!(
                    "[Netcode] dropped a forwarded particle effect with a bad name or a non-finite number"
                );
                return None;
            }
            return Some(SystemReactionCommand::SpawnParticles {
                audience: None,
                effect,
                at: ThrowSite::Point {
                    point: Vec3::from_array(point),
                    normal: Vec3::from_array(normal),
                    direction: Vec3::from_array(direction),
                },
            });
        }
    };
    if !finite(&numbers) {
        log::warn!(
            "[Netcode] dropped a forwarded presentation command carrying a non-finite number"
        );
        return None;
    }
    Some(local)
}

/// Resolve the ordered frame queue at the app boundary, retaining local order.
/// Remote commands go only to participating clients: presentation as disposable
/// cosmetics, a menu reliably.
pub fn route_player_presentation(
    queue: &SystemCommandQueue,
    server: Option<&mut NetServer>,
    seats: Option<&SeatTable>,
) {
    let ordered = queue.take_ordered();
    if ordered.is_empty() {
        return;
    }
    // A caller may still be inside a scoped fire. Local re-pushes must neither
    // route again nor inherit its audience. Restore that caller's context after.
    let previous = queue.replace_fire_context(SystemCommandFireContext::default());
    let mut server = server;
    for (recipients, mut command) in ordered {
        if recipients == Recipients::Skip {
            continue;
        }
        if recipients == Recipients::Peers && server.is_none() {
            continue;
        }
        let for_this_machine = match &recipients {
            Recipients::Seats(seats) => seats.contains(&Seat(0)),
            _ => true,
        };
        if matches!(command, SystemReactionCommand::PushTree { .. })
            && server.is_none()
            && !for_this_machine
        {
            continue;
        }
        if recipients == Recipients::Local || server.is_none() {
            command.clear_audience();
            queue.push(command);
            continue;
        }
        let server = server.as_deref_mut().expect("server present above");
        let (local, clients) = match recipients {
            Recipients::Everyone => (true, server.participating_clients()),
            Recipients::Peers => (false, server.participating_clients()),
            Recipients::Seats(recipients) => {
                let mut clients = Vec::new();
                for seat in recipients {
                    if seat == Seat(0) {
                        continue;
                    }
                    let Some(client) = seats.and_then(|table| table.client_for_seat(seat)) else {
                        continue;
                    };
                    if server.is_participating(client) && !clients.contains(&client) {
                        clients.push(client);
                    }
                }
                (for_this_machine, clients)
            }
            Recipients::Local | Recipients::Skip => unreachable!("handled above"),
        };
        send_to_clients(server, &clients, &command);
        if local {
            command.clear_audience();
            queue.push(command);
        }
    }
    queue.replace_fire_context(previous);
}

fn send_to_clients(server: &mut NetServer, clients: &[u64], command: &SystemReactionCommand) {
    if clients.is_empty() {
        return;
    }
    if let SystemReactionCommand::PushTree {
        tree,
        on_commit,
        commit_target,
        ..
    } = command
    {
        // The field is this machine's to write.
        if let Some(slot) = commit_target {
            log::warn!(
                "[Netcode] text entry for `{slot}` opens only on the host's screen; not sent to clients"
            );
            return;
        }
        let on_commit = on_commit.clone().map(commit_to_wire);
        for &client in clients {
            let _ = server.send_open_menu(client, tree.clone(), on_commit.clone());
        }
        return;
    }
    let Some(wire) = presentation_command_to_wire(command) else {
        return;
    };
    for &client in clients {
        let _ = server.send_presentation(
            client,
            ServerPresentationMessage {
                payload: ServerPresentationPayload::Command(wire.clone()),
            },
        );
    }
}

/// Enqueue the menus the host opened on this client as its own commands, which
/// open once however many arrive.
pub fn ingest_open_menus(
    menus: impl IntoIterator<Item = ServerOpenMenu>,
    queue: &SystemCommandQueue,
) {
    for ServerOpenMenu {
        tree, on_commit, ..
    } in menus
    {
        queue.push(SystemReactionCommand::PushTree {
            audience: None,
            tree,
            on_commit: on_commit.map(commit_from_wire),
            commit_target: None,
            by_event: true,
        });
    }
}

/// Split the commands out of a frame's received presentation; the rest go to
/// the passive intake.
pub fn split_presentation_commands(
    messages: Vec<ServerPresentationMessage>,
) -> (Vec<PresentationCommand>, Vec<ServerPresentationMessage>) {
    let mut commands = Vec::new();
    let mut passive = Vec::with_capacity(messages.len());
    for message in messages {
        match message.payload {
            ServerPresentationPayload::Command(command) => commands.push(command),
            payload => passive.push(ServerPresentationMessage { payload }),
        }
    }
    (commands, passive)
}

/// Enqueue received presentation commands as local commands, so this
/// machine's accommodations (flash limiter, reduce motion) apply to them as to
/// its own.
pub fn ingest_presentation_commands(
    commands: Vec<PresentationCommand>,
    queue: &SystemCommandQueue,
) {
    for command in commands {
        if let Some(local) = presentation_command_from_wire(command) {
            queue.push(local);
        }
    }
}

#[cfg(test)]
mod tests;
