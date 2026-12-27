//! Which way an entity of an instance faces, in the prefab's frame. A turn
//! rounds every facing to whole degrees, and gives an entity with no facing
//! key one, so a value is judged by what the turn would have written.

use glam::DMat3;

use super::content::{Placed, Reads};
use crate::map::edit::facing::{self, FACING_KEYS, Facing, unturned};
use crate::map::fgd::ClassUse;
use crate::map::merge::linked::Motion;

/// How far apart two facings may lie, in degrees, where turns off the
/// quarter turns rounded one of them. Each rounds the last one's rounding:
/// eight about all three axes left 1.63 in a map TrenchBroom saved.
const ROUNDED: f64 = 2.0;

/// The facing keys of `placed` that say something, as text, but for `except`
/// and the protected ones. No key and one that says no turn are alike.
pub(super) fn stated<'d>(placed: &Placed<'d>, except: Option<&str>) -> Vec<(&'d str, String)> {
    let properties = placed.entity.properties.iter();
    let mut stated: Vec<_> = properties
        .filter(|(key, _)| facing::is_facing_key(key) && except != Some(key.as_str()))
        .filter(|(key, _)| !placed.protects(key))
        .map(|(key, value)| (key.as_str(), numbers(value)))
        .filter(|(key, value)| value != unturned(key))
        .collect();
    stated.sort_unstable();
    stated
}

/// `value` with each number in its shortest form, so `0.0 90 0` is `0 90 0`.
fn numbers(value: &str) -> String {
    let words = value.split_whitespace().map(|word| {
        let number: Option<f64> = word.parse().ok();
        number.map_or_else(|| word.to_string(), |number| format!("{}", number + 0.0))
    });
    words.collect::<Vec<_>>().join(" ")
}

/// The facing a motion turns on `placed`: `None` when it turns none, or one
/// the instance keeps for itself.
pub(super) fn turning(placed: &Placed<'_>, reads: &Reads<'_>) -> Option<Facing> {
    let facing = facing::facing(&placed.class(reads), &placed.entity.properties).ok()??;
    (!placed.protects(facing.key)).then_some(facing)
}

/// Whether `copy`, in an instance standing in `frame`, faces as `original`
/// does in the prefab.
pub(super) fn alike(
    original: &Placed<'_>,
    copy: &Placed<'_>,
    frame: &Motion,
    reads: &Reads<'_>,
) -> bool {
    let turning = (!frame.is_shift())
        .then(|| turning(original, reads))
        .flatten();
    let Some(turning) = turning else {
        return stated(original, None) == stated(copy, None);
    };
    let key = turning.key;
    if stated(original, Some(key)) != stated(copy, Some(key)) {
        return false;
    }
    let held = copy.entity.property(key);
    let class = original.class(reads);
    let written = facing::turned(&class, &original.entity.properties, frame.rotation);
    let value = |value: Option<&str>| numbers(value.unwrap_or(unturned(key)));
    match written {
        Ok(Some((_, written))) if numbers(&written) == value(held) => return true,
        Err(_) => return false,
        _ => {}
    }
    // Off the quarter turns each motion rounds the last one's rounding.
    if quarter(frame.rotation) {
        return false;
    }
    undeclared(&class, key)
        || self::turning(copy, reads).is_some_and(|copy| {
            copy.key == key && apart(copy.rotation, frame.rotation * turning.rotation) <= ROUNDED
        })
}

/// Whether `key` is an `angle` that means nothing to `class`: a turn gives
/// one to every point entity that has no facing key of its own.
fn undeclared(class: &ClassUse<'_>, key: &str) -> bool {
    key == "angle" && class.found.is_some_and(|class| class.key(key).is_none())
}

/// Whether `rotation` takes each axis onto an axis.
pub(super) fn quarter(rotation: DMat3) -> bool {
    let entries = rotation.to_cols_array();
    entries
        .iter()
        .all(|entry| (entry - entry.round()).abs() < 1e-9)
}

/// The angle, in degrees, between two orientations as they send +x and +z.
fn apart(a: DMat3, b: DMat3) -> f64 {
    let between = |a: glam::DVec3, b: glam::DVec3| a.angle_between(b).to_degrees();
    between(a.x_axis, b.x_axis).max(between(a.z_axis, b.z_axis))
}

/// Each facing the entity `placed` may have in the prefab, given what it
/// holds in an instance standing in `frame`: one a turn by `frame` would
/// write as held. In the prefab itself, the one it holds.
pub(super) fn before(
    placed: &Placed<'_>,
    frame: &Motion,
    reads: &Reads<'_>,
) -> Vec<Option<Facing>> {
    let Some(held) = turning(placed, reads) else {
        return vec![None];
    };
    let said = |facing: Facing| (facing.rotation != DMat3::IDENTITY).then_some(facing);
    if frame.is_shift() {
        return vec![said(held)];
    }
    let class = placed.class(reads);
    let key = held.key;
    let with = |value: String| {
        let others = placed
            .entity
            .properties
            .iter()
            .filter(|(name, _)| name != key);
        let mut properties: Vec<_> = others.cloned().collect();
        properties.push((key.to_string(), value));
        properties
    };
    let value = numbers(placed.entity.property(key).unwrap_or(unturned(key)));
    let back = frame.inverse().rotation;
    let mut found = Vec::new();
    for tried in near(&class, placed, back, key) {
        let properties = with(tried);
        let Ok(Some((_, written))) = facing::turned(&class, &properties, frame.rotation) else {
            continue;
        };
        if numbers(&written) != value {
            continue;
        }
        let Ok(Some(facing)) = facing::facing(&class, &properties) else {
            continue;
        };
        found.push(said(facing));
    }
    if found.is_empty() {
        found.push(said(held));
        // An `angle` the class does not declare is one a turn wrote, and
        // turn upon turn may write any.
        if undeclared(&class, key) && !quarter(frame.rotation) {
            found.push(None);
        }
    }
    found
}

/// The values to try for `key` before a turn: those near the one that a turn
/// back writes, in half degrees, since authors turn things by 22.5.
fn near(class: &ClassUse<'_>, placed: &Placed<'_>, back: DMat3, key: &str) -> Vec<String> {
    debug_assert!(FACING_KEYS.contains(&key));
    let Ok(Some((_, value))) = facing::turned(class, &placed.entity.properties, back) else {
        return Vec::new();
    };
    let parts: Option<Vec<f64>> = value.split(' ').map(|part| part.parse().ok()).collect();
    let parts = parts.unwrap_or_default();
    let steps = [0.0, -0.5, 0.5, -1.0, 1.0];
    let mut tried = vec![String::new()];
    for part in parts {
        tried = tried
            .iter()
            .flat_map(|before| {
                steps.map(|step| format!("{before} {}", part + step).trim_start().to_string())
            })
            .collect();
    }
    if key == "angle" {
        tried.extend(["-1", "-2"].map(String::from));
    }
    tried
}
