// Which letter's shadow mask sits where in the atlas, which letters are still
// on screen, and which go without a shadow when the atlas is too small. CPU
// only; `build.rs` fills the texture.
// See: context/lib/ui.md §5

use std::cmp::Reverse;
use std::collections::HashMap;

use etagere::{AllocId, AtlasAllocator, size2};
use glyphon::{CacheKey, SubpixelBin};

use super::mask_plan::MaskPlan;

/// 8 MiB at two 8-bit channels: over a thousand default shadows at 4K HUD size.
const ATLAS_SIZE: u32 = 2048;

/// Every input a mask's texels depend on. Position, color, opacity, strength
/// and offset are absent, so changing them builds nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct MaskKey {
    letter: CacheKey,
    font_generation: u64,
    blur_bits: u32,
    outline_reach: u32,
}

impl MaskKey {
    pub(super) fn new(letter: CacheKey, font_generation: u64, blur: f32, outline: f32) -> Self {
        Self {
            letter: CacheKey {
                x_bin: SubpixelBin::Zero,
                y_bin: SubpixelBin::Zero,
                ..letter
            },
            font_generation,
            blur_bits: blur.to_bits(),
            outline_reach: outline.ceil() as u32,
        }
    }

    /// The letter as the mask draws it, on whole pixels.
    pub(super) fn letter(&self) -> CacheKey {
        self.letter
    }

    pub(super) fn plan(&self) -> MaskPlan {
        MaskPlan::new(f32::from_bits(self.blur_bits), self.outline_reach)
    }
}

/// Where a letter's image sits against its pen position, in device px, y down.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LetterBox {
    pub(super) offset: [i32; 2],
    pub(super) size: [u32; 2],
}

/// One mask in the atlas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Mask {
    pub(super) plan: MaskPlan,
    pub(super) letter: LetterBox,
    /// The tile's first texel.
    pub(super) origin: [u32; 2],
}

/// Names a letter the atlas knows. A held letter keeps its id; any other may
/// lose it in `settle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct MaskId(u32);

struct Letter {
    key: MaskKey,
    /// Shadows on screen that draw from it. Above zero, the letter is live.
    uses: u32,
    state: LetterState,
}

#[derive(Clone, Copy)]
enum LetterState {
    /// First seen this encode.
    New,
    /// No ink, such as a space.
    Inkless,
    /// No tile, so it draws without a shadow.
    Denied(LetterBox),
    Placed {
        mask: Mask,
        tile: AllocId,
    },
}

impl Letter {
    fn ink(&self) -> Option<LetterBox> {
        match self.state {
            LetterState::New | LetterState::Inkless => None,
            LetterState::Denied(letter) => Some(letter),
            LetterState::Placed { mask, .. } => Some(mask.letter),
        }
    }

    /// The tile it has or lacks.
    fn tile_size(&self) -> Option<[u32; 2]> {
        Some(self.key.plan().tile_size(self.ink()?.size))
    }
}

/// What `settle` leaves to do.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Settled {
    /// Masks to build, each in a tile no other live mask holds.
    pub(super) builds: Vec<(MaskKey, Mask)>,
    /// A letter already on screen got its mask, or its mask moved, so spans
    /// whose text did not change must place their shadows again.
    pub(super) disturbs_unchanged_spans: bool,
}

/// Keeps every letter that is known, and of those that are not live only the
/// ones still holding a tile, for a text that returns.
pub(super) struct ShadowAtlas {
    size: u32,
    packing: AtlasAllocator,
    ids: HashMap<MaskKey, MaskId>,
    /// Indexed by `MaskId`; `None` where `free` offers the slot.
    letters: Vec<Option<Letter>>,
    free: Vec<MaskId>,
    /// Live letters without a tile. While it is not empty, only a letter new to
    /// the screen may take room, until they all fit.
    denied: Vec<MaskId>,
    live_set_changed: bool,
    #[cfg(test)]
    pub(super) effort: Effort,
}

/// The atlas's costly steps since it was made.
#[cfg(test)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(in crate::render::ui) struct Effort {
    pub(in crate::render::ui) trials: usize,
    pub(in crate::render::ui) evictions: usize,
    pub(in crate::render::ui) repacks: usize,
}

impl ShadowAtlas {
    pub(super) fn new(max_texture_size: u32) -> Self {
        let size = ATLAS_SIZE.min(max_texture_size);
        Self {
            size,
            packing: new_packing(size),
            ids: HashMap::new(),
            letters: Vec::new(),
            free: Vec::new(),
            denied: Vec::new(),
            live_set_changed: false,
            #[cfg(test)]
            effort: Effort::default(),
        }
    }

    pub(super) fn size(&self) -> u32 {
        self.size
    }

    /// The id of `key`, and whether the atlas had not seen it, in which case
    /// the next `settle` must be told what it draws.
    pub(super) fn id(&mut self, key: MaskKey) -> (MaskId, bool) {
        if let Some(&id) = self.ids.get(&key) {
            return (id, false);
        }
        let letter = Some(Letter {
            key,
            uses: 0,
            state: LetterState::New,
        });
        let id = if let Some(id) = self.free.pop() {
            self.letters[id.0 as usize] = letter;
            id
        } else {
            self.letters.push(letter);
            MaskId(self.letters.len() as u32 - 1)
        };
        self.ids.insert(key, id);
        (id, true)
    }

    /// `None` for a letter with no ink, and for one the atlas has no room for.
    pub(super) fn mask(&self, id: MaskId) -> Option<Mask> {
        match self.letter(id).state {
            LetterState::Placed { mask, .. } => Some(mask),
            _ => None,
        }
    }

    /// Live letters that draw without a shadow for want of room.
    pub(super) fn denied(&self) -> usize {
        self.denied.len()
    }

    /// Those of `denied` that no room would help.
    pub(super) fn oversized(&self) -> usize {
        let oversized = |id: &&MaskId| !self.could_ever_fit(**id);
        self.denied.iter().filter(oversized).count()
    }

    /// One more shadow on screen draws from the letter.
    pub(super) fn hold(&mut self, id: MaskId) {
        let letter = self.letter_mut(id);
        letter.uses += 1;
        let arrived = letter.uses == 1;
        self.live_set_changed |= arrived;
    }

    /// Give every live letter its mask, or decide which go without. Call it
    /// once an encode, after `hold` for all that the screen now draws.
    ///
    /// `released` are the ids earlier `hold`s took that no longer draw.
    /// `new` are the encode's new letters in painter order, each with its box,
    /// or `None` for no ink.
    ///
    /// In order of preference: take free room; free the masks no live text
    /// uses; pack every live mask afresh. When not even that holds them all,
    /// the letters new to the screen take what room there is, and no other
    /// letter gains or loses a shadow until the live set fits.
    pub(super) fn settle(
        &mut self,
        released: &[MaskId],
        new: impl IntoIterator<Item = (MaskId, Option<LetterBox>)>,
    ) -> Settled {
        self.release(released);
        let arrived = self.admit(new);
        let mut settled = Settled::default();
        if !std::mem::take(&mut self.live_set_changed) {
            return settled;
        }
        let waiting: Vec<MaskId> = self
            .denied
            .iter()
            .chain(&arrived)
            .copied()
            .filter(|&id| self.could_ever_fit(id))
            .collect();
        let already_shown = self.denied.len();
        self.denied.extend(&arrived);
        if waiting.is_empty() {
            return settled;
        }

        if self.place_together(&waiting, &mut settled.builds)
            || self.make_room(&waiting, &mut settled)
        {
            settled.disturbs_unchanged_spans |= self.denied[..already_shown]
                .iter()
                .any(|&id| self.mask(id).is_some());
        } else {
            self.place_each(&arrived, &mut settled.builds);
        }
        let letters = &self.letters;
        self.denied.retain(|&id| {
            let letter = letters[id.0 as usize].as_ref();
            letter.is_some_and(|letter| matches!(letter.state, LetterState::Denied(_)))
        });
        settled
    }

    /// Drop holds. A letter nothing holds is forgotten unless it has a tile.
    fn release(&mut self, released: &[MaskId]) {
        let mut gone = Vec::new();
        for &id in released {
            let letter = self.letter_mut(id);
            letter.uses -= 1;
            if letter.uses == 0 {
                let placed = matches!(letter.state, LetterState::Placed { .. });
                self.live_set_changed = true;
                if !placed {
                    gone.push(id);
                }
            }
        }
        if gone.is_empty() {
            return;
        }
        let letters = &self.letters;
        self.denied
            .retain(|id| letters[id.0 as usize].as_ref().is_some_and(|l| l.uses > 0));
        for id in gone {
            self.forget(id);
        }
    }

    /// Record what the new letters draw and return the live ones with ink. One
    /// that nothing holds belongs to a span that did not prepare.
    fn admit(&mut self, new: impl IntoIterator<Item = (MaskId, Option<LetterBox>)>) -> Vec<MaskId> {
        let mut arrived = Vec::new();
        for (id, drawn) in new {
            let letter = self.letter_mut(id);
            if letter.uses == 0 {
                self.forget(id);
                continue;
            }
            letter.state = match drawn {
                None => LetterState::Inkless,
                Some(letter) => {
                    arrived.push(id);
                    LetterState::Denied(letter)
                }
            };
        }
        arrived
    }

    /// A letter larger than the whole atlas never gets a mask, and does not
    /// count when the others ask whether they fit.
    fn could_ever_fit(&self, id: MaskId) -> bool {
        self.letter(id)
            .tile_size()
            .is_some_and(|tile| tile[0] <= self.size && tile[1] <= self.size)
    }

    /// Place all of `ids` in the room there is, or none.
    fn place_together(&mut self, ids: &[MaskId], builds: &mut Vec<(MaskKey, Mask)>) -> bool {
        let Some((packing, tiles)) = self.pack(&self.packing, ids) else {
            return false;
        };
        self.packing = packing;
        for (id, tile) in tiles {
            self.put(id, tile, builds);
        }
        true
    }

    /// Place all of `waiting` by freeing the masks no live text uses, or by
    /// packing every live mask afresh if that is not enough. Does nothing when
    /// the live set does not fit an empty atlas.
    fn make_room(&mut self, waiting: &[MaskId], settled: &mut Settled) -> bool {
        #[cfg(test)]
        {
            self.effort.trials += 1;
        }
        let mut live = waiting.to_vec();
        live.extend(self.placed().filter(|&id| self.letter(id).uses > 0));
        let Some((afresh, tiles)) = self.pack(&new_packing(self.size), &live) else {
            return false;
        };

        self.evict_unused();
        if self.place_together(waiting, &mut settled.builds) {
            return true;
        }
        #[cfg(test)]
        {
            self.effort.repacks += 1;
        }
        self.packing = afresh;
        for (id, tile) in tiles {
            if let LetterState::Placed { mask, tile: held } = &mut self.letter_mut(id).state
                && mask.origin == tile.origin
            {
                *held = tile.id;
                continue;
            }
            settled.disturbs_unchanged_spans |= self.mask(id).is_some();
            self.put(id, tile, &mut settled.builds);
        }
        true
    }

    /// Place each of `ids` that finds room, in order. The unused masks make
    /// way once, and never for one an empty atlas could not hold.
    fn place_each(&mut self, ids: &[MaskId], builds: &mut Vec<(MaskKey, Mask)>) {
        let mut evicted = false;
        for &id in ids {
            let size = match self.letter(id).tile_size() {
                Some(size) if self.could_ever_fit(id) => size,
                _ => continue,
            };
            let mut tile = place(&mut self.packing, size);
            if tile.is_none() && !evicted {
                self.evict_unused();
                evicted = true;
                tile = place(&mut self.packing, size);
            }
            if let Some(tile) = tile {
                self.put(id, tile, builds);
            }
        }
    }

    /// `packing` with tiles for all of `ids` added. `None` when neither order
    /// fits them; no order of placing tiles is best for every set.
    fn pack(
        &self,
        packing: &AtlasAllocator,
        ids: &[MaskId],
    ) -> Option<(AtlasAllocator, Vec<(MaskId, Tile)>)> {
        let mut sizes: Vec<(MaskId, [u32; 2])> = ids
            .iter()
            .filter_map(|&id| Some((id, self.letter(id).tile_size()?)))
            .collect();
        let area: u64 = sizes
            .iter()
            .map(|(_, [width, height])| u64::from(*width) * u64::from(*height))
            .sum();
        if area > u64::from(self.size).pow(2) {
            return None;
        }
        // By id last, so masks that stay from one packing to the next tend to
        // keep their tiles.
        let tallest_first =
            |&(id, [width, height]): &(MaskId, [u32; 2])| (Reverse(height), Reverse(width), id);
        let widest_first =
            |&(id, [width, height]): &(MaskId, [u32; 2])| (Reverse(width), Reverse(height), id);
        let fill = |sizes: &[(MaskId, [u32; 2])]| {
            let mut packing = packing.clone();
            let tiles: Option<Vec<_>> = sizes
                .iter()
                .map(|&(id, size)| Some((id, place(&mut packing, size)?)))
                .collect();
            Some((packing, tiles?))
        };
        sizes.sort_unstable_by_key(tallest_first);
        fill(&sizes).or_else(|| {
            sizes.sort_unstable_by_key(widest_first);
            fill(&sizes)
        })
    }

    fn put(&mut self, id: MaskId, tile: Tile, builds: &mut Vec<(MaskKey, Mask)>) {
        let letter = self.letter_mut(id);
        let mask = Mask {
            plan: letter.key.plan(),
            letter: letter.ink().expect("a letter without ink takes no tile"),
            origin: tile.origin,
        };
        letter.state = LetterState::Placed {
            mask,
            tile: tile.id,
        };
        builds.push((letter.key, mask));
    }

    fn evict_unused(&mut self) {
        #[cfg(test)]
        {
            self.effort.evictions += 1;
        }
        let unused: Vec<MaskId> = self
            .placed()
            .filter(|&id| self.letter(id).uses == 0)
            .collect();
        for id in unused {
            if let LetterState::Placed { tile, .. } = self.letter(id).state {
                self.packing.deallocate(tile);
            }
            self.forget(id);
        }
    }

    fn placed(&self) -> impl Iterator<Item = MaskId> + '_ {
        self.letters.iter().enumerate().filter_map(|(index, slot)| {
            let placed = matches!(slot.as_ref()?.state, LetterState::Placed { .. });
            placed.then_some(MaskId(index as u32))
        })
    }

    fn forget(&mut self, id: MaskId) {
        if let Some(letter) = self.letters[id.0 as usize].take() {
            self.ids.remove(&letter.key);
            self.free.push(id);
        }
    }

    fn letter(&self, id: MaskId) -> &Letter {
        self.letters[id.0 as usize].as_ref().expect(KNOWN)
    }

    fn letter_mut(&mut self, id: MaskId) -> &mut Letter {
        self.letters[id.0 as usize].as_mut().expect(KNOWN)
    }
}

const KNOWN: &str = "an id is used only while its letter is known";

/// A free rectangle taken from a packing.
pub(super) struct Tile {
    id: AllocId,
    /// Its first texel.
    pub(super) origin: [u32; 2],
}

pub(super) fn new_packing(size: u32) -> AtlasAllocator {
    AtlasAllocator::new(size2(size as i32, size as i32))
}

pub(super) fn place(packing: &mut AtlasAllocator, size: [u32; 2]) -> Option<Tile> {
    let tile = packing.allocate(size2(size[0] as i32, size[1] as i32))?;
    Some(Tile {
        id: tile.id,
        origin: [tile.rectangle.min.x as u32, tile.rectangle.min.y as u32],
    })
}

#[cfg(test)]
#[path = "atlas_test.rs"]
mod tests;
