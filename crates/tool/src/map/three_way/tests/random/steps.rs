//! One step of a run: an edit verb over named objects, chosen at random from
//! what the map then holds.
//!
//! See: context/lib/testing_guide.md

use glam::DVec3;

use super::tags::{self, Name, TAG, brush_tag, texture};
use super::world::{EACH_ROOM, ROOM, ROOMS, SPAN};
use crate::map::document::Document;
use crate::map::index::Index;
use crate::map::prefab::test_mod::Mod;
use crate::map::view::{Bounds, Container, ObjectId, Owner, View};

/// A tiny deterministic generator, so that a seed repeats a case.
pub(super) struct Dice(u64);

impl Dice {
    pub(super) fn new(seed: u64) -> Self {
        let mut dice = Self(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        for _ in 0..4 {
            dice.below(2);
        }
        dice
    }

    pub(super) fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 16) % bound as u64) as usize
    }

    pub(super) fn one_in(&mut self, count: usize) -> bool {
        self.below(count) == 0
    }

    fn pick<T: Clone>(&mut self, held: &[T]) -> Option<T> {
        (!held.is_empty()).then(|| held[self.below(held.len())].clone())
    }

    /// One of `-count..=count`, but 0.
    fn offset(&mut self, count: i32) -> i32 {
        let at = self.below(2 * count as usize) as i32 - count;
        if at >= 0 { at + 1 } else { at }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Word {
    Text(String),
    Object(Name),
    /// A face of a brush, by the sign and axis it looks along.
    Face(Name, &'static str),
}

/// A verb and its words after the map.
type Line = (&'static str, Vec<Word>);

/// Locks a region, which no verb does: an author ticks it in the editor.
const LOCK: &str = "(lock)";

fn locked(index: &Index<'_>, region: ObjectId) -> String {
    let ObjectId::Entity(region) = region else {
        panic!("a region is an entity");
    };
    let mut document = index.view.document.clone();
    let source = index.view.entities[region].source;
    document.entities[source].edit().set_property("locked", "1");
    document.print()
}

#[derive(Clone)]
pub(super) struct Step {
    lines: Vec<Line>,
    /// What tells the copies this step makes from what they copy.
    stamp: String,
}

impl std::fmt::Debug for Step {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (at, (verb, words)) in self.lines.iter().enumerate() {
            let then = if at > 0 { ", then " } else { "" };
            write!(formatter, "{then}{verb}")?;
            for word in words {
                match word {
                    Word::Text(text) => write!(formatter, " {text}")?,
                    Word::Object(name) => write!(formatter, " {name:?}")?,
                    Word::Face(name, side) => write!(formatter, " {name:?}:{side}")?,
                }
            }
        }
        Ok(())
    }
}

impl Step {
    /// Whether the two do the same.
    pub(super) fn is_as(&self, other: &Self) -> bool {
        self.lines == other.lines
    }

    /// The step with one of the objects it gathers left out.
    pub(super) fn parts(&self) -> Vec<Self> {
        let last = self.lines.len() - 1;
        let (verb, words) = &self.lines[last];
        if *verb != "group" {
            return Vec::new();
        }
        let without = |at: usize| {
            let mut part = self.clone();
            part.lines[last].1.remove(at);
            part
        };
        let held = words.iter().enumerate();
        let held = held.filter(|(_, word)| matches!(word, Word::Object(_)));
        held.map(|(at, _)| without(at)).collect()
    }

    /// The step that takes this one back, if it moved something whole.
    pub(super) fn undone(&self) -> Option<Self> {
        let [(verb, words)] = self.lines.as_slice() else {
            return None;
        };
        let mut words = words.clone();
        match (*verb, words.as_mut_slice()) {
            ("move", [_, Word::Text(by)]) => {
                let back = by.split(',').map(|number| match number.strip_prefix('-') {
                    Some(number) => number.to_string(),
                    None => format!("-{number}"),
                });
                *by = back.collect::<Vec<_>>().join(",");
            }
            ("rotate", [_, Word::Text(degrees), ..]) => {
                let turn: i32 = degrees.parse().expect("a whole turn");
                *degrees = (360 - turn).to_string();
            }
            ("mirror", _) => {}
            _ => return None,
        }
        Some(Self {
            lines: vec![(*verb, words)],
            stamp: self.stamp.clone(),
        })
    }

    /// Whether the step makes a link, or takes something out of one.
    pub(super) fn links(&self) -> [bool; 2] {
        let holds = |verbs: &[&str]| self.lines.iter().any(|(verb, _)| verbs.contains(verb));
        [holds(&["clone"]), holds(&["ungroup", "unlink"])]
    }

    /// Whether the step locks a region.
    pub(super) fn locks(&self) -> bool {
        self.lines.iter().any(|(verb, _)| *verb == LOCK)
    }

    /// `text` with this step taken, or `None` where it cannot be: over a lock
    /// too, where `force` is set.
    pub(super) fn run(&self, hall: &Mod, text: &str, force: bool) -> Option<String> {
        const FILE: &str = "maps/step.map";
        hall.write(FILE, text);
        for (verb, held) in &self.lines {
            let document = Document::parse(hall.read(FILE)).expect("a map");
            let index = Index::build(&document);
            if *verb == LOCK {
                let [Word::Object(region)] = held.as_slice() else {
                    panic!("a lock takes one region");
                };
                let region = region.find(&index)?;
                hall.write(FILE, &locked(&index, region));
                continue;
            }
            let mut words = vec![FILE.to_string()];
            for word in held {
                match word {
                    Word::Text(text) => words.push(text.clone()),
                    Word::Object(name) => {
                        let pieces = name.pieces(&index);
                        // What the other run cut up moves as one all the same.
                        let moves = force && matches!(*verb, "move" | "rotate" | "mirror");
                        // The other run took it out already, a copy of it
                        // maybe, and so each.
                        if pieces.is_empty() && force && *verb == "remove" {
                            return Some(text.to_string());
                        }
                        if pieces.is_empty() || pieces.len() > 1 && !moves {
                            return None;
                        }
                        let pieces = pieces.into_iter();
                        words.extend(pieces.map(|piece| index.descriptor(piece).to_string()));
                    }
                    Word::Face(name, side) => {
                        let brush = index.descriptor(name.find(&index)?).to_string();
                        words.push(format!("{brush}:{side}"));
                    }
                }
            }
            // `brush` and `face` take their own verb before the map.
            let mut verb = *verb;
            if let Some((family, shape)) = verb.split_once(' ') {
                verb = family;
                words.insert(0, shape.to_string());
            }
            if force {
                words.push("--force-lock".to_string());
            }
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            if hall.run(verb, &words).code != 0 {
                return None;
            }
        }
        Some(tags::apart(&hall.read(FILE), &self.stamp))
    }
}

/// What a run may take its next step on.
struct Held {
    regions: Vec<Name>,
    entities: Vec<Name>,
    brushes: Vec<(Name, Bounds)>,
    groups: Vec<Name>,
}

impl Held {
    /// All that `text` holds in `rooms`.
    fn of(index: &Index<'_>, rooms: &[usize]) -> Self {
        let view = &index.view;
        let here = |at: DVec3| rooms.iter().any(|&room| room_at(at) == room);
        let tag = |entity: usize| view.entity(entity).property(TAG);
        let mut held = Self {
            regions: Vec::new(),
            entities: Vec::new(),
            brushes: Vec::new(),
            groups: Vec::new(),
        };
        for entity in 0..view.entities.len() {
            let mut brushes = view.brushes.iter();
            let first = brushes.find(|brush| brush.owner == Owner::Entity(entity));
            let at = view.entities[entity].origin;
            let at = at.or(first.map(|brush| brush.bounds.min));
            let Some(tag) = tag(entity).filter(|_| at.is_some_and(here)) else {
                continue;
            };
            let mut name = Name::Entity(tag.to_string());
            if tags::is_region(Some(tag)) {
                held.regions.push(name);
                continue;
            }
            if tag.starts_with('m') {
                name = Name::Group(tag.to_string());
                if name.find(index).is_some() {
                    held.groups.push(name);
                }
            } else {
                held.entities.push(name);
            }
        }
        for brush in 0..view.brushes.len() {
            let bounds = view.brushes[brush].bounds;
            let tag = brush_tag(index, brush).filter(|_| here(bounds.min));
            let Some(tag) = tag.filter(|_| !tags::is_of_region(index, brush)) else {
                continue;
            };
            let name = match mark_around(view, ObjectId::Brush(brush)) {
                Some(mark) => Name::BrushBeside(tag.to_string(), mark),
                None => Name::Brush(tag.to_string()),
            };
            if name.find(index).is_some() {
                held.brushes.push((name, bounds));
            }
        }
        held
    }
}

/// The mark of the innermost group of a link around `object`, if any is.
fn mark_around(view: &View<'_>, object: ObjectId) -> Option<String> {
    let shared = |group: usize| {
        let link = view.groups[group].link_id.as_deref();
        link.is_some_and(|link| {
            let copies = view.groups.iter();
            copies
                .filter(|held| held.link_id.as_deref() == Some(link))
                .count()
                > 1
        })
    };
    let group = view.enclosing_groups(object).find(|&group| shared(group))?;
    (0..view.entities.len())
        .filter(|&entity| view.entities[entity].container == Container::Group(group))
        .filter_map(|entity| view.entity(entity).property(TAG))
        .find(|tag| tag.starts_with('m'))
        .map(str::to_string)
}

fn room_at(at: DVec3) -> usize {
    ((at.x + f64::from(ROOM - SPAN) / 2.0) / f64::from(ROOM))
        .floor()
        .clamp(0.0, ROOMS as f64 - 1.0) as usize
}

/// Whose run a step is in. No two runs write one value or go one way.
pub(super) struct Run<'r> {
    pub(super) side: usize,
    pub(super) rooms: &'r [usize],
    /// How many steps it has taken.
    pub(super) taken: usize,
}

fn text(word: impl Into<String>) -> Word {
    Word::Text(word.into())
}

fn triple(x: i32, y: i32, z: i32) -> Word {
    text(format!("{x},{y},{z}"))
}

impl Run<'_> {
    /// A step over what `map` holds. It may turn out not to run.
    pub(super) fn step(&self, map: &str, dice: &mut Dice) -> Option<Step> {
        let document = Document::parse(map.to_string()).expect("a map");
        let index = Index::build(&document);
        let held = Held::of(&index, self.rooms);
        let number = 10 * (self.side * 30 + self.taken);
        let stamp = format!("{}{}", ["o", "t", "s"][self.side], self.taken);
        let object = |dice: &mut Dice| -> Option<Name> {
            match dice.below(6) {
                0 | 1 => dice.pick(&held.entities),
                2 | 3 => dice.pick(&held.brushes).map(|(name, _)| name),
                _ => dice.pick(&held.groups),
            }
        };
        let room = dice.pick(self.rooms)? as i32 * ROOM;
        let spot = |dice: &mut Dice| {
            let step = |dice: &mut Dice| 16 * dice.below(31) as i32;
            (
                room + step(dice) + 2 * self.side as i32,
                step(dice),
                16 * dice.below(8) as i32,
            )
        };
        let away = |dice: &mut Dice| {
            // Ways of its own, so that two runs do not meet by chance alone.
            let mut way = || 16 * dice.offset(4) + 4 * self.side as i32;
            let (x, y, z) = (way(), way(), way());
            match dice.below(4) {
                0 => triple(x, 0, 0),
                1 => triple(0, y, 0),
                2 => triple(0, 0, z),
                _ => triple(x, y, 0),
            }
        };
        let into = |dice: &mut Dice| match dice.one_in(2) {
            true => dice.pick(&held.groups),
            false => None,
        };
        let lamp = |tag: String, dice: &mut Dice| {
            let (x, y, z) = spot(dice);
            let keys = [
                format!("light={}", 1000 + number),
                "_falloff_range=256".to_string(),
                format!("tag={tag}"),
                "--undeclared".to_string(),
            ];
            let mut words = vec![text("light"), text("--origin"), triple(x, y, z)];
            words.extend(keys.map(text));
            words
        };
        let lines: Vec<Line> = match dice.below(26) {
            0..=2 => {
                let key = ["light", "_falloff_range", "mood"][dice.below(3)];
                let Name::Entity(tag) = dice.pick(&held.entities)? else {
                    return None;
                };
                let key = match tag.starts_with('d') && key != "mood" {
                    true => "speed",
                    false => key,
                };
                let value = text(format!("{key}={}", 500 + number));
                let words = vec![Word::Object(Name::Entity(tag)), value, text("--undeclared")];
                vec![("set", words)]
            }
            3..=6 => vec![("move", vec![Word::Object(object(dice)?), away(dice)])],
            7 | 8 => {
                let (x, y, _) = spot(dice);
                let turn = text(["90", "180", "270"][dice.below(3)]);
                let about = [text("--about"), triple(x, y, 0)];
                vec![(
                    "rotate",
                    [vec![Word::Object(object(dice)?), turn], about.to_vec()].concat(),
                )]
            }
            9 => {
                let (x, _, _) = spot(dice);
                let about = [text("x"), text("--about"), text(x.to_string())];
                vec![(
                    "mirror",
                    [vec![Word::Object(object(dice)?)], about.to_vec()].concat(),
                )]
            }
            10 | 11 => vec![("remove", vec![Word::Object(object(dice)?)])],
            12 | 13 => {
                let mut words = lamp(format!("e{stamp}"), dice);
                if let Some(group) = into(dice) {
                    words.extend([text("--into"), Word::Object(group)]);
                }
                vec![("add", words)]
            }
            14 | 15 => {
                let (x, y, z) = spot(dice);
                let size = || 16 * (1 + 2);
                let (w, d, h) = (size(), 16 * (1 + dice.below(4) as i32), 32);
                let bounds = format!("{x},{y},{z}..{},{},{}", x + w, y + d, z + h);
                let brush = texture(ROOMS * EACH_ROOM + 4 * self.side + self.taken);
                let mut words = vec![text(bounds), text("--texture"), text(brush)];
                if let Some(group) = into(dice) {
                    words.extend([text("--into"), Word::Object(group)]);
                }
                vec![("brush box", words)]
            }
            16 => {
                let (name, _) = dice.pick(&held.brushes)?;
                let side = ["+x", "-x", "+y", "-y", "+z"][dice.below(5)];
                let far = 8 * (1 + dice.below(4)) + 2 * self.side;
                vec![("push", vec![Word::Face(name, side), text(far.to_string())])]
            }
            17 => {
                let (name, bounds) = dice.pick(&held.brushes)?;
                let middle = (bounds.min.y + bounds.max.y) / 2.0;
                let wide = 4.0 + 2.0 * self.side as f64;
                let cut = format!(
                    "{},{},{}..{},{},{}",
                    bounds.min.x - 8.0,
                    (middle - wide).round(),
                    bounds.min.z,
                    bounds.max.x + 8.0,
                    (middle + wide).round(),
                    bounds.min.z + 24.0,
                );
                vec![("carve", vec![Word::Object(name), text(cut)])]
            }
            18 => {
                let (name, _) = dice.pick(&held.brushes)?;
                let offset = text(format!("offset={},0", 5 + number % 31));
                vec![("face set", vec![Word::Object(name), offset, text("--all")])]
            }
            19 => {
                let mark = format!("m{stamp}");
                let name = object(dice)?;
                let words = vec![
                    Word::Object(Name::Entity(mark.clone())),
                    Word::Object(name),
                    text("--name"),
                    text(format!("new{stamp}")),
                    text("--all"),
                ];
                vec![("add", lamp(mark, dice)), ("group", words)]
            }
            20 => {
                let to = match dice.pick(&held.groups).filter(|_| !dice.one_in(3)) {
                    Some(group) => Word::Object(group),
                    None => text("layer#default"),
                };
                vec![("put", vec![Word::Object(object(dice)?), text("--into"), to])]
            }
            21 => vec![("ungroup", vec![Word::Object(dice.pick(&held.groups)?)])],
            22 => {
                let group = dice.pick(&held.groups)?;
                let by = format!("{},{},0", 4 * self.side as i32, 128 + 32 * dice.offset(3));
                let copy = [text("--linked"), text("--by"), text(by)];
                let copy = [vec![Word::Object(group)], copy.to_vec()].concat();
                vec![("clone", copy)]
            }
            23 => vec![(LOCK, vec![Word::Object(dice.pick(&held.regions)?)])],
            24 => {
                let layer = vec![text("--name"), text(format!("floor{stamp}"))];
                let to = text(format!("layer:floor{stamp}"));
                let put = vec![Word::Object(object(dice)?), text("--into"), to];
                vec![("layer", layer), ("put", put)]
            }
            _ => vec![("unlink", vec![Word::Object(dice.pick(&held.groups)?)])],
        };
        Some(Step { lines, stamp })
    }
}
