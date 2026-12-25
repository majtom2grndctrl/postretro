//! Trigger-volume PRL section (ID 44). Invisible brush AABBs and declarative direct commands.

use crate::FormatError;

pub const TRIGGER_VOLUMES_VERSION: u16 = 3;
/// A trigger with every string and list empty: six lengths, two corners, the
/// rearm time, and one byte each for activation, command, fire mode, enabled
/// and target scope.
const TRIGGER_MIN_ENCODED_BYTES: usize = 6 * 4 + 24 + 4 + 5;

/// The largest valid `command` value: `fire`. Widening the closed vocabulary
/// leaves the entry layout unchanged, so the section version holds.
pub const MAX_TRIGGER_COMMAND: u8 = 4;

/// Which carriers of its `target_tag` a trigger's command reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum TargetScope {
    #[default]
    Map = 0,
    /// Those inside the trigger's own map group, at any depth. The Assemblies
    /// section (id 67) gives the group.
    Group = 1,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TriggerVolumesSection {
    pub triggers: Vec<TriggerVolumeRecord>,
}

/// Field order is persistent wire layout. Do not reorder.
#[derive(Debug, Clone, PartialEq)]
pub struct TriggerVolumeRecord {
    pub name: String,
    pub tags: Vec<String>,
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
    pub activation: u8,
    pub target_tag: String,
    /// 0 `start`, 1 `stop`, 2 `reverse`, 3 `go_to_path_node`, 4 `fire`.
    pub command: u8,
    pub command_arg: String,
    pub fire_mode: u8,
    pub rearm_ms: f32,
    pub enabled_on_spawn: bool,
    pub on_fire: String,
    pub on_exit: String,
    pub target_scope: TargetScope,
}

impl TriggerVolumesSection {
    pub fn byte_len(&self) -> usize {
        6 + self
            .triggers
            .iter()
            .map(|trigger| {
                4 + trigger.name.len()
                    + 4
                    + trigger.tags.iter().map(|tag| 4 + tag.len()).sum::<usize>()
                    + 24
                    + 1
                    + 4
                    + trigger.target_tag.len()
                    + 1
                    + 4
                    + trigger.command_arg.len()
                    + 1
                    + 4
                    + 1
                    + 4
                    + trigger.on_fire.len()
                    + 4
                    + trigger.on_exit.len()
                    + 1
            })
            .sum::<usize>()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&TRIGGER_VOLUMES_VERSION.to_le_bytes());
        count(&mut out, self.triggers.len());
        for trigger in &self.triggers {
            string(&mut out, &trigger.name);
            count(&mut out, trigger.tags.len());
            for tag in &trigger.tags {
                string(&mut out, tag);
            }
            vec3(&mut out, trigger.aabb_min);
            vec3(&mut out, trigger.aabb_max);
            out.push(trigger.activation);
            string(&mut out, &trigger.target_tag);
            out.push(trigger.command);
            string(&mut out, &trigger.command_arg);
            out.push(trigger.fire_mode);
            out.extend_from_slice(&trigger.rearm_ms.to_le_bytes());
            out.push(u8::from(trigger.enabled_on_spawn));
            string(&mut out, &trigger.on_fire);
            string(&mut out, &trigger.on_exit);
            out.push(trigger.target_scope as u8);
        }
        out
    }

    pub fn from_bytes(data: &[u8]) -> crate::Result<Self> {
        let mut o = 0;
        let version = u16_(&mut o, data, "version")?;
        if version != TRIGGER_VOLUMES_VERSION {
            return invalid(format!(
                "trigger volumes: unsupported version {version} (expected {TRIGGER_VOLUMES_VERSION})"
            ));
        }
        let n = entries_(&mut o, data, "trigger count", TRIGGER_MIN_ENCODED_BYTES)?;
        let mut triggers = Vec::with_capacity(n);
        for i in 0..n {
            let name = string_(&mut o, data, &format!("trigger {i} name"))?;
            let tags_n = entries_(&mut o, data, &format!("trigger {i} tag count"), 4)?;
            let mut tags = Vec::with_capacity(tags_n);
            for j in 0..tags_n {
                tags.push(string_(&mut o, data, &format!("trigger {i} tag {j}"))?);
            }
            let aabb_min = vec3_(&mut o, data, &format!("trigger {i} min"))?;
            let aabb_max = vec3_(&mut o, data, &format!("trigger {i} max"))?;
            if !aabb_min
                .iter()
                .chain(aabb_max.iter())
                .all(|v| v.is_finite())
            {
                return invalid(format!("trigger volumes: trigger {i} AABB is non-finite"));
            }
            if aabb_min.iter().zip(aabb_max).any(|(min, max)| min > &max) {
                return invalid(format!("trigger volumes: trigger {i} AABB min exceeds max"));
            }
            let activation = u8_(&mut o, data, &format!("trigger {i} activation"))?;
            if activation > 1 {
                return invalid(format!(
                    "trigger volumes: trigger {i} has invalid activation {activation}"
                ));
            }
            let target_tag = string_(&mut o, data, &format!("trigger {i} target tag"))?;
            let command = u8_(&mut o, data, &format!("trigger {i} command"))?;
            if command > MAX_TRIGGER_COMMAND {
                return invalid(format!(
                    "trigger volumes: trigger {i} has invalid command {command}"
                ));
            }
            let command_arg = string_(&mut o, data, &format!("trigger {i} command arg"))?;
            let fire_mode = u8_(&mut o, data, &format!("trigger {i} fire mode"))?;
            if fire_mode > 1 {
                return invalid(format!(
                    "trigger volumes: trigger {i} has invalid fire mode {fire_mode}"
                ));
            }
            let rearm_ms = f32_(&mut o, data, &format!("trigger {i} rearm"))?;
            if !rearm_ms.is_finite() || rearm_ms < 0.0 {
                return invalid(format!(
                    "trigger volumes: trigger {i} rearm_ms must be finite and non-negative"
                ));
            }
            let enabled_on_spawn = match u8_(&mut o, data, &format!("trigger {i} enabled"))? {
                0 => false,
                1 => true,
                v => {
                    return invalid(format!(
                        "trigger volumes: trigger {i} has invalid enabled byte {v}"
                    ));
                }
            };
            let on_fire = string_(&mut o, data, &format!("trigger {i} on_fire"))?;
            let on_exit = string_(&mut o, data, &format!("trigger {i} on_exit"))?;
            let target_scope = match u8_(&mut o, data, &format!("trigger {i} target scope"))? {
                0 => TargetScope::Map,
                1 if target_tag.trim().is_empty() => {
                    return invalid(format!(
                        "trigger volumes: trigger {i} scopes a blank target tag"
                    ));
                }
                1 => TargetScope::Group,
                v => {
                    return invalid(format!(
                        "trigger volumes: trigger {i} has invalid target scope {v}"
                    ));
                }
            };
            triggers.push(TriggerVolumeRecord {
                name,
                tags,
                aabb_min,
                aabb_max,
                activation,
                target_tag,
                command,
                command_arg,
                fire_mode,
                rearm_ms,
                enabled_on_spawn,
                on_fire,
                on_exit,
                target_scope,
            });
        }
        if o != data.len() {
            return invalid(format!(
                "trigger volumes: trailing bytes: expected {o}, got {}",
                data.len()
            ));
        }
        Ok(Self { triggers })
    }
}

fn invalid<T>(message: String) -> crate::Result<T> {
    Err(FormatError::Io(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        message,
    )))
}
fn count(out: &mut Vec<u8>, n: usize) {
    out.extend_from_slice(&(n as u32).to_le_bytes());
}
fn string(out: &mut Vec<u8>, s: &str) {
    count(out, s.len());
    out.extend_from_slice(s.as_bytes());
}
fn vec3(out: &mut Vec<u8>, value: [f32; 3]) {
    for v in value {
        out.extend_from_slice(&v.to_le_bytes());
    }
}
fn take<'a>(o: &mut usize, data: &'a [u8], n: usize, what: &str) -> crate::Result<&'a [u8]> {
    let end = o
        .checked_add(n)
        .filter(|end| *end <= data.len())
        .ok_or_else(|| {
            FormatError::Io(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                format!("trigger volumes: truncated {what}"),
            ))
        })?;
    let slice = &data[*o..end];
    *o = end;
    Ok(slice)
}
fn u8_(o: &mut usize, d: &[u8], what: &str) -> crate::Result<u8> {
    Ok(take(o, d, 1, what)?[0])
}
fn u16_(o: &mut usize, d: &[u8], what: &str) -> crate::Result<u16> {
    let b = take(o, d, 2, what)?;
    Ok(u16::from_le_bytes([b[0], b[1]]))
}
fn u32_(o: &mut usize, d: &[u8], what: &str) -> crate::Result<u32> {
    let b = take(o, d, 4, what)?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}
fn f32_(o: &mut usize, d: &[u8], what: &str) -> crate::Result<f32> {
    Ok(f32::from_bits(u32_(o, d, what)?))
}
fn count_(o: &mut usize, d: &[u8], what: &str) -> crate::Result<usize> {
    Ok(u32_(o, d, what)? as usize)
}
/// A list's length, refused when the bytes left cannot hold that many entries:
/// a corrupt count must not size an allocation.
fn entries_(o: &mut usize, d: &[u8], what: &str, min_bytes: usize) -> crate::Result<usize> {
    let n = count_(o, d, what)?;
    let left = d.len().saturating_sub(*o);
    if n > left / min_bytes {
        return invalid(format!(
            "trigger volumes: {what} {n} exceeds the {left} bytes remaining"
        ));
    }
    Ok(n)
}
fn vec3_(o: &mut usize, d: &[u8], what: &str) -> crate::Result<[f32; 3]> {
    Ok([f32_(o, d, what)?, f32_(o, d, what)?, f32_(o, d, what)?])
}
fn string_(o: &mut usize, d: &[u8], what: &str) -> crate::Result<String> {
    let n = count_(o, d, &format!("{what} length"))?;
    let b = take(o, d, n, what)?;
    std::str::from_utf8(b).map(str::to_owned).map_err(|_| {
        FormatError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("trigger volumes: invalid UTF-8 in {what}"),
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> TriggerVolumesSection {
        TriggerVolumesSection {
            triggers: vec![TriggerVolumeRecord {
                name: "pad".into(),
                tags: vec!["event".into()],
                aabb_min: [-1.0, 2.0, 3.0],
                aabb_max: [4.0, 5.0, 6.0],
                activation: 0,
                target_tag: "lift".into(),
                command: 3,
                command_arg: "top".into(),
                fire_mode: 1,
                rearm_ms: 200.0,
                enabled_on_spawn: true,
                on_fire: "open_lift".into(),
                on_exit: "close_lift".into(),
                target_scope: TargetScope::Group,
            }],
        }
    }

    fn refusal(bytes: &[u8]) -> String {
        TriggerVolumesSection::from_bytes(bytes)
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn trigger_volumes_round_trip_in_either_scope() {
        for target_scope in [TargetScope::Map, TargetScope::Group] {
            let mut section = sample();
            section.triggers[0].target_scope = target_scope;
            let bytes = section.to_bytes();
            assert_eq!(section.byte_len(), bytes.len());
            assert_eq!(TriggerVolumesSection::from_bytes(&bytes).unwrap(), section);
        }
    }

    // The scope byte follows `on_exit`, so it is the record's last.
    #[test]
    fn a_scope_that_means_nothing_is_refused() {
        let mut bytes = sample().to_bytes();
        *bytes.last_mut().unwrap() = 2;
        assert!(refusal(&bytes).contains("invalid target scope 2"));

        for blank in ["", " "] {
            let mut section = sample();
            section.triggers[0].target_tag = blank.into();
            assert!(refusal(&section.to_bytes()).contains("blank target tag"));
        }
    }

    #[test]
    fn rejects_invalid_enabled_byte() {
        let mut section = sample();
        section.triggers[0].on_fire.clear();
        section.triggers[0].on_exit.clear();
        let mut bytes = section.to_bytes();
        // Two empty strings and the scope byte follow it.
        let enabled = bytes.len() - 1 - 4 - 4 - 1;
        bytes[enabled] = 2;
        assert!(refusal(&bytes).contains("invalid enabled byte 2"));
    }

    #[test]
    fn rejects_trailing_and_missing_bytes() {
        let mut bytes = sample().to_bytes();
        bytes.pop();
        assert!(refusal(&bytes).contains("truncated trigger 0 target scope"));
        bytes.extend([1, 0]);
        assert!(refusal(&bytes).contains("trailing bytes"));
    }

    // The `fire` command (4) round-trips; anything past it fails to load.
    #[test]
    fn fire_command_round_trips_and_larger_values_fail() {
        let mut section = sample();
        section.triggers[0].command = 4;
        section.triggers[0].command_arg.clear();
        let bytes = section.to_bytes();
        assert_eq!(TriggerVolumesSection::from_bytes(&bytes).unwrap(), section);

        section.triggers[0].command = 5;
        assert!(refusal(&section.to_bytes()).contains("invalid command 5"));
    }

    #[test]
    fn a_count_the_section_cannot_hold_is_refused_before_reserving() {
        let mut section = sample();
        section.triggers.truncate(1);
        section.triggers[0].name = String::new();
        let bytes = section.to_bytes();
        // After the version, then after the trigger count and an empty name.
        for (count, what) in [(2, "trigger count"), (2 + 4 + 4, "tag count")] {
            let mut bytes = bytes.clone();
            bytes[count..count + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            let error = refusal(&bytes);
            assert!(error.contains(what) && error.contains("exceeds"), "{error}");
        }
    }

    #[test]
    fn the_smallest_trigger_fits_its_own_bound() {
        let mut section = sample();
        section.triggers.truncate(1);
        let trigger = &mut section.triggers[0];
        trigger.tags.clear();
        for text in [
            &mut trigger.name,
            &mut trigger.target_tag,
            &mut trigger.command_arg,
            &mut trigger.on_fire,
            &mut trigger.on_exit,
        ] {
            text.clear();
        }
        trigger.target_scope = TargetScope::Map;
        let bytes = section.to_bytes();
        assert_eq!(bytes.len(), 2 + 4 + TRIGGER_MIN_ENCODED_BYTES);
        assert_eq!(TriggerVolumesSection::from_bytes(&bytes).unwrap(), section);
    }

    #[test]
    fn rejects_every_other_version() {
        for version in [0_u16, 1, 2, 4] {
            let mut bytes = sample().to_bytes();
            bytes[..2].copy_from_slice(&version.to_le_bytes());
            assert!(refusal(&bytes).contains(&format!("unsupported version {version}")));
        }
    }
}
