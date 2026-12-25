// The shadow atlas under pressure, without a GPU: a screen of texts drives it
// as `TextShadows` does, and a grid stands in for the texture.
// See: context/lib/ui.md §5

use std::collections::{HashMap, HashSet};

use glyphon::cosmic_text::{CacheKeyFlags, Weight, fontdb};

use super::*;

/// A letter of a test text: which glyph, and how large its image is. Its style
/// has blur 0 and no outline, so its tile is two texels larger each way.
type Glyph = (u16, [u32; 2]);

fn key(glyph: u16, blur: f32, outline: f32) -> MaskKey {
    let (letter, _, _) = CacheKey::new(
        fontdb::ID::dummy(),
        glyph,
        24.0,
        (0.3, 0.0),
        Weight::NORMAL,
        CacheKeyFlags::empty(),
    );
    MaskKey::new(letter, 0, blur, outline)
}

struct Screen {
    atlas: ShadowAtlas,
    /// Each text on screen and what it holds.
    texts: HashMap<&'static str, (Vec<Glyph>, Vec<MaskId>)>,
    /// Which mask each texel was last built for.
    texels: Vec<Option<MaskKey>>,
}

/// What one encode did.
struct Step {
    built: HashSet<u16>,
    disturbs: bool,
    /// Letters drawn without a shadow.
    bare: HashSet<u16>,
    effort: Effort,
}

impl Screen {
    fn new(size: u32) -> Self {
        Self {
            atlas: ShadowAtlas::new(size),
            texts: HashMap::new(),
            texels: vec![None; (size * size) as usize],
        }
    }

    /// Change the named texts, an empty one leaving the screen, and check what
    /// must hold after every encode.
    fn show(&mut self, changes: &[(&'static str, Vec<Glyph>)]) -> Step {
        let before = self.origins();
        let effort = self.atlas.effort;
        let mut released = Vec::new();
        let mut new = Vec::new();
        for (name, glyphs) in changes {
            let mut held = Vec::new();
            for &(glyph, size) in glyphs {
                let (id, is_new) = self.atlas.id(key(glyph, 0.0, 0.0));
                if is_new {
                    let ink = size[0] > 0;
                    let offset = [0, 0];
                    new.push((id, ink.then_some(LetterBox { offset, size })));
                }
                self.atlas.hold(id);
                held.push(id);
            }
            if let Some((_, old)) = self.texts.insert(name, (glyphs.clone(), held)) {
                released.extend(old);
            }
        }
        let settled = self.atlas.settle(&released, new);
        let mut built = HashSet::new();
        for (key, mask) in &settled.builds {
            assert!(built.insert(key.letter().glyph_id), "built twice");
            self.build(*key, mask);
        }
        self.assert_live_masks_are_whole();

        let after = self.origins();
        for glyph in &built {
            let stayed = before.get(glyph).is_some_and(|held| *held == after[glyph]);
            assert!(!stayed, "glyph {glyph} was built again in place");
        }
        let unchanged = |glyph: &u16| {
            self.texts.iter().any(|(name, (glyphs, _))| {
                changes.iter().all(|(changed, _)| changed != name)
                    && glyphs.iter().any(|(g, _)| g == glyph)
            })
        };
        let moved = after
            .iter()
            .any(|(glyph, origin)| unchanged(glyph) && before.get(glyph) != Some(origin));
        assert!(settled.disturbs_unchanged_spans || !moved, "not reported");
        let bare: HashSet<u16> = after
            .iter()
            .filter(|(_, origin)| origin.is_none())
            .map(|(&glyph, _)| glyph)
            .collect();
        assert_eq!(bare.len(), self.atlas.denied());
        let limit = self.atlas.size - 2;
        let oversized = |glyph: &u16| {
            let mut shown = self.texts.values().flat_map(|(glyphs, _)| glyphs);
            shown.any(|(g, size)| g == glyph && size.iter().any(|&n| n > limit))
        };
        if !bare.iter().all(oversized) {
            // Whoever stays keeps its mask where it was, or goes on without.
            for (glyph, origin) in &after {
                let kept = before.get(glyph).is_none_or(|held| held == origin);
                assert!(kept, "glyph {glyph} went from {:?}", before[glyph]);
            }
        }
        let now = self.atlas.effort;
        Step {
            built,
            disturbs: settled.disturbs_unchanged_spans,
            bare,
            effort: Effort {
                trials: now.trials - effort.trials,
                evictions: now.evictions - effort.evictions,
                repacks: now.repacks - effort.repacks,
            },
        }
    }

    fn build(&mut self, key: MaskKey, mask: &Mask) {
        let size = self.atlas.size;
        let [width, height] = mask.plan.tile_size(mask.letter.size);
        for y in mask.origin[1]..mask.origin[1] + height {
            for x in mask.origin[0]..mask.origin[0] + width {
                assert!(x < size && y < size, "a tile leaves the atlas");
                self.texels[(y * size + x) as usize] = Some(key);
            }
        }
    }

    /// Every texel of every live mask is the one its build wrote.
    fn assert_live_masks_are_whole(&self) {
        let size = self.atlas.size;
        for id in self.texts.values().flat_map(|(_, held)| held) {
            let Some(mask) = self.atlas.mask(*id) else {
                continue;
            };
            let key = self.atlas.letter(*id).key;
            let [width, height] = mask.plan.tile_size(mask.letter.size);
            for y in mask.origin[1]..mask.origin[1] + height {
                for x in mask.origin[0]..mask.origin[0] + width {
                    assert_eq!(self.texels[(y * size + x) as usize], Some(key));
                }
            }
        }
    }

    /// Where each letter with ink on screen has its mask.
    fn origins(&self) -> HashMap<u16, Option<[u32; 2]>> {
        self.texts
            .values()
            .flat_map(|(glyphs, held)| glyphs.iter().zip(held))
            .filter(|((_, size), _)| size[0] > 0)
            .map(|(&(glyph, _), &id)| (glyph, self.atlas.mask(id).map(|mask| mask.origin)))
            .collect()
    }

    /// Whether the letters on screen fit an empty atlas, those that never could
    /// aside: tallest first, and widest first.
    fn packs_afresh(&self) -> [bool; 2] {
        let live: HashMap<u16, [u32; 2]> = self
            .texts
            .values()
            .flat_map(|(glyphs, _)| glyphs)
            .filter(|(_, [width, _])| *width > 0)
            .map(|&(glyph, [width, height])| (glyph, [width + 2, height + 2]))
            .filter(|(_, size)| size.iter().all(|&n| n <= self.atlas.size))
            .collect();
        // By height and then width, and the other way round.
        [1, 0].map(|first| {
            let mut sizes: Vec<[u32; 2]> = live.values().copied().collect();
            sizes.sort_unstable_by_key(|size| Reverse([size[first], size[1 - first]]));
            let mut packing = new_packing(self.atlas.size);
            sizes
                .iter()
                .all(|&size| place(&mut packing, size).is_some())
        })
    }
}

/// `count` letters of one size, from glyph `first`.
fn letters(first: u16, count: u16, size: [u32; 2]) -> Vec<Glyph> {
    (first..first + count).map(|glyph| (glyph, size)).collect()
}

fn glyphs(letters: &[Glyph]) -> HashSet<u16> {
    letters.iter().map(|&(glyph, _)| glyph).collect()
}

/// Tiles of 32 by 32: sixteen fill a 128 atlas.
const QUARTER: [u32; 2] = [30, 30];

#[test]
fn atlas_size_takes_a_smaller_device_limit() {
    assert_eq!(ShadowAtlas::new(16_384).size(), 2048);
    assert_eq!(ShadowAtlas::new(1024).size(), 1024);
}

#[test]
fn a_key_ignores_the_quarter_pixel_and_moves_with_the_style() {
    let at = |x: f32| {
        let (letter, _, _) = CacheKey::new(
            fontdb::ID::dummy(),
            7,
            24.0,
            (x, 0.0),
            Weight::NORMAL,
            CacheKeyFlags::empty(),
        );
        MaskKey::new(letter, 0, 4.0, 1.0)
    };
    assert_eq!(at(0.0), at(0.75));
    assert_ne!(key(7, 4.0, 1.0), key(7, 4.5, 1.0));
    assert_ne!(key(7, 4.0, 1.0), key(7, 4.0, 1.5));
    assert_eq!(key(7, 4.0, 1.5), key(7, 4.0, 2.0));
}

#[test]
fn unused_masks_stay_until_the_room_is_needed_and_then_all_go() {
    let mut screen = Screen::new(128);
    let (menu, hud) = (letters(0, 10, QUARTER), letters(100, 4, QUARTER));
    screen.show(&[("menu", menu.clone()), ("hud", hud)]);
    let closed = screen.show(&[("menu", vec![])]);
    assert_eq!(closed.effort, Effort::default());
    let back = screen.show(&[("menu", menu.clone())]);
    assert!(back.built.is_empty(), "it lost nothing");

    screen.show(&[("menu", vec![])]);
    let other = screen.show(&[("other", letters(200, 4, QUARTER))]);
    assert_eq!((other.effort.evictions, other.effort.repacks), (1, 0));
    assert!(!other.disturbs, "no live mask moves");
    screen.show(&[("other", vec![])]);
    let back = screen.show(&[("menu", menu.clone())]);
    assert_eq!(back.built, glyphs(&menu), "it lost everything");
}

#[test]
fn live_masks_move_only_when_the_free_room_is_in_pieces() {
    let mut screen = Screen::new(128);
    let all = letters(0, 16, QUARTER);
    let odd: Vec<Glyph> = all.iter().copied().filter(|(g, _)| g % 2 == 1).collect();
    screen.show(&[("even", all.clone()), ("odd", odd.clone())]);
    screen.show(&[("even", vec![])]);
    // Half the atlas is free, in single tiles.
    let wide = letters(100, 2, [62, 30]);
    let step = screen.show(&[("wide", wide.clone())]);
    assert_eq!((step.effort.evictions, step.effort.repacks), (1, 1));
    assert!(step.disturbs);
    assert!(step.bare.is_empty());
    assert!(step.built.is_superset(&glyphs(&wide)));
    let settled = screen.show(&[]);
    assert_eq!(
        (settled.built.len(), settled.effort),
        (0, Effort::default())
    );
}

#[test]
fn a_shortage_holds_still_until_the_live_set_fits() {
    let mut screen = Screen::new(128);
    let first = letters(0, 12, QUARTER);
    screen.show(&[("first", first)]);
    let full = screen.show(&[("excess", letters(100, 8, QUARTER))]);
    assert_eq!(full.bare, (104..108).collect(), "in painter order");
    assert_eq!(full.effort.trials, 1);

    // The same letters in another order: the live set holds.
    let mut turned = letters(100, 8, QUARTER);
    for _ in 0..5 {
        turned.rotate_left(1);
        let step = screen.show(&[("excess", turned.clone())]);
        assert_eq!((step.built.len(), step.effort), (0, Effort::default()));
        assert_eq!(step.bare, full.bare);
    }

    // It changes and still does not fit: only what is new may build.
    let step = screen.show(&[("counter", letters(200, 1, QUARTER))]);
    assert!(step.built.is_empty() && step.bare.contains(&200));
    let step = screen.show(&[("counter", letters(300, 1, [6, 6]))]);
    assert!(step.built.is_empty() && step.bare.contains(&300));
    let step = screen.show(&[("first", letters(0, 11, QUARTER))]);
    assert!(step.built.is_empty(), "room for one, and no one new");
    let step = screen.show(&[("counter", letters(301, 1, QUARTER))]);
    assert_eq!(step.built, [301].into());

    let step = screen.show(&[("first", letters(0, 5, QUARTER))]);
    assert!(step.bare.is_empty() && step.disturbs);
    assert_eq!(step.built, full.bare, "exactly the missing ones return");
    assert_eq!(step.effort.repacks, 0);
}

/// It never fits, so the others fit without it.
#[test]
fn a_letter_larger_than_the_atlas_keeps_no_other_from_its_shadow() {
    let mut screen = Screen::new(128);
    let huge = vec![(500, [200, 20])];
    let step = screen.show(&[("huge", huge), ("text", letters(0, 12, QUARTER))]);
    assert_eq!(step.bare, [500].into());
    let step = screen.show(&[("more", letters(100, 8, QUARTER))]);
    assert_eq!(step.bare.len(), 5);
    let step = screen.show(&[("text", letters(0, 8, QUARTER))]);
    assert_eq!(step.bare, [500].into(), "the rest fit again");
    let step = screen.show(&[("counter", vec![(0, QUARTER)])]);
    assert_eq!(step.effort, Effort::default(), "and nothing waits");

    // Nor does it push out the masks of a text that may return.
    let mut screen = Screen::new(128);
    screen.show(&[("menu", letters(0, 4, QUARTER))]);
    screen.show(&[("text", letters(100, 12, QUARTER))]);
    screen.show(&[("excess", letters(200, 5, QUARTER))]);
    screen.show(&[("menu", vec![])]);
    let huge = screen.show(&[("huge", vec![(500, [200, 20])])]);
    assert!(huge.bare.len() > 1, "others lack room as well");
    assert_eq!(huge.effort.evictions, 0);

    // The largest letter that does fit takes the whole atlas.
    let mut screen = Screen::new(128);
    assert!(screen.show(&[("a", vec![(1, [126, 126])])]).bare.is_empty());
}

#[test]
fn a_letter_no_text_holds_is_forgotten_unless_it_has_a_mask() {
    let mut screen = Screen::new(64);
    // A counter with a space, at a new size every frame.
    for step in 0..500u16 {
        let glyph = 10 * step;
        screen.show(&[("counter", vec![(glyph, [0, 0]), (glyph + 1, [20, 20])])]);
        // Letters of a span that failed to prepare are never held.
        let (failed, _) = screen.atlas.id(key(glyph + 2, 0.0, 0.0));
        screen.atlas.settle(&[], [(failed, None)]);
    }
    let known = screen.atlas.ids.len();
    assert!(known <= 1 + 16, "{known} letters known");
    assert_eq!(known + screen.atlas.free.len(), screen.atlas.letters.len());
    assert!(screen.atlas.letters.len() <= 20);
}

/// Texts of random letters come, change and go around the atlas's limit.
/// `show` checks what must hold on every step.
#[test]
fn random_screens_lose_shadows_only_when_they_cannot_fit() {
    const NAMES: [&str; 6] = ["a", "b", "c", "d", "e", "f"];
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut random = |below: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % below
    };
    let mut screen = Screen::new(128);
    let (mut short, mut whole, mut repacks) = (0, 0, 0);
    let mut only_widest_first = 0;
    for step in 0..6000 {
        let mut changes = Vec::new();
        for name in NAMES {
            if random(4) != 0 {
                continue;
            }
            let count = random(9);
            let text = (0..count)
                .map(|_| {
                    let glyph = random(90) as u16;
                    let n = u32::from(glyph);
                    let size = match glyph {
                        0 => [0, 0],
                        1 => [140, 10],
                        _ => [4 + n * 7 % 23, 4 + n * 11 % 31],
                    };
                    (glyph, size)
                })
                .collect();
            changes.push((name, text));
        }
        let shown = screen.show(&changes);
        repacks += shown.effort.repacks;
        let bare = shown.bare.iter().filter(|&&glyph| glyph != 1).count();
        let packs = screen.packs_afresh();
        only_widest_first += usize::from(packs == [false, true]);
        if bare > 0 {
            short += 1;
            assert_eq!(packs, [false; 2], "step {step}: {bare} bare");
        } else {
            whole += 1;
        }
    }
    assert!(short > 100 && whole > 100, "{short} short, {whole} whole");
    assert!(repacks > 20, "{repacks} repacks");
    assert!(only_widest_first > 0, "tallest first always did");
}
