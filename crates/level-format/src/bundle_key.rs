// The material bundle's content address: one recipe for the compiler, the CLI and the model loader.
// See: context/lib/build_pipeline.md §Baked texture mips

use crate::surface_class::SurfaceClass;

/// Epoch of what a see-through bundle bakes from its PNGs: the alpha-weighted
/// colour, the held coverage of the cut, the height sunk under holes. A change
/// to any of them bumps this, never `prm::STAGE_VERSION`, which would re-bake
/// every opaque sidecar too.
pub const SEE_THROUGH_FILTER_VERSION: u8 = 1;

/// Sibling suffixes in digest order after the diffuse: `_s`, `_n`, `_e`, `_h`,
/// `_p`, `_t`. Index `i` names input `i + 1` of [`BundleSources::tagged`].
pub const BUNDLE_SIBLING_SUFFIXES: [&str; 6] = ["_s", "_n", "_e", "_h", "_p", "_t"];

/// Raw source PNG bytes for every input a bundle can have, `None` where the
/// sibling is absent. Height, smoothness and tint are not wire slots: each
/// rides the specular slot, but each is a separately addressed input. `class`
/// is no input of its own: it picks the filters the same PNGs bake through.
#[derive(Clone, Copy, Debug, Default)]
pub struct BundleSources<'a> {
    pub diffuse: Option<&'a [u8]>,
    pub specular: Option<&'a [u8]>,
    pub normal: Option<&'a [u8]>,
    pub emissive: Option<&'a [u8]>,
    pub height: Option<&'a [u8]>,
    pub smoothness: Option<&'a [u8]>,
    pub tint: Option<&'a [u8]>,
    /// The class the texture's map name takes. A caller with no class table,
    /// as for a model, leaves it opaque. The shot and sight rules move no
    /// sidecar byte, so they have no way in here.
    pub class: SurfaceClass,
}

impl<'a> BundleSources<'a> {
    /// Every input with its digest tag, in digest order. Input `i` owns bit
    /// `i` of the hashing mask and tag byte `i`: diffuse 0x00, specular 0x01,
    /// normal 0x02, emissive 0x03, height 0x04, smoothness 0x05, tint 0x06.
    /// The order is append-only.
    fn tagged(&self) -> [(u8, Option<&'a [u8]>); 7] {
        [
            (0x00, self.diffuse),
            (0x01, self.specular),
            (0x02, self.normal),
            (0x03, self.emissive),
            (0x04, self.height),
            (0x05, self.smoothness),
            (0x06, self.tint),
        ]
    }
}

/// `opaque_key` for the class the bundle bakes as: itself when opaque, and a
/// digest over it, the class and the filter epoch when see-through. The prefix
/// keeps it apart from every opaque key: no PNG and no presence mask starts so.
fn key_for_class(class: SurfaceClass, opaque_key: [u8; 32]) -> [u8; 32] {
    let tag: u8 = match class {
        // A sky texture draws its own PNG wherever its sky cannot, as a wall does.
        SurfaceClass::Opaque | SurfaceClass::Sky => return opaque_key,
        SurfaceClass::Cutout => 1,
        SurfaceClass::Translucent => 2,
    };
    let mut h = blake3::Hasher::new();
    h.update(b"see-through bundle\0");
    h.update(&[tag, SEE_THROUGH_FILTER_VERSION]);
    h.update(&opaque_key);
    *h.finalize().as_bytes()
}

/// Content address for a complete texture bundle.
///
/// The digest is a leading presence mask followed by, for each present input
/// in fixed order, a one-byte tag and that input's raw PNG bytes. The mask
/// leads so two bundles whose concatenated payloads coincide still differ —
/// the tag bytes alone do not delimit the payloads.
///
/// **Height, smoothness and tint are append-only.** When one is `None`
/// nothing at all is folded in: neither a mask bit nor a tag byte. Every
/// bundle authored before a sibling existed therefore hashes to exactly the
/// byte string it hashed to before, which is what keeps `baked/materials/`
/// from rebaking wholesale. This is a required property, not an accident.
/// Two tests pin it: `absent_siblings_keep_the_pre_sibling_bundle_hash` here
/// replays the pre-surface-depth and pre-smoothness digests across every slot
/// combination, and the level compiler's
/// `bundle_without_smoothness_or_tint_is_a_cache_hit_and_is_not_rewritten`
/// proves sidecars written by older bakers survive a build byte-for-byte.
///
/// A see-through class wraps that digest ([`key_for_class`]); an opaque bundle
/// folds nothing for its class, so it too keeps its bytes.
pub fn bundle_hash_for(sources: &BundleSources) -> [u8; 32] {
    // Bits 4-6 of this *hashing* mask are not `PrmSlots` bits — height,
    // smoothness and tint are not wire slots, and `PrmSlots` bits 4-7 stay
    // reserved-and-rejected. Each bit is set only when its input is present,
    // so an absent input leaves the digest input byte-identical.
    let tagged = sources.tagged();
    let mask = tagged
        .iter()
        .enumerate()
        .filter(|(_, (_, bytes))| bytes.is_some())
        .fold(0u8, |mask, (bit, _)| mask | (1u8 << bit));
    let mut h = blake3::Hasher::new();
    h.update(&[mask]);
    for (tag, bytes) in tagged {
        if let Some(b) = bytes {
            h.update(&[tag]);
            h.update(b);
        }
    }
    key_for_class(sources.class, *h.finalize().as_bytes())
}

/// `.prm` filename stem for a bundle: the address every baker writes and
/// every loader opens.
///
/// Height, smoothness and tint participate exactly as they do in
/// [`bundle_hash_for`]: each counts toward the present-input tally and, alone,
/// gets its own tagged key. A bundle with none of them reaches the same arm —
/// and the same 32 bytes — it always did.
///
/// The class counts as it does there: two names over the same PNGs share a
/// sidecar only when they share a class.
pub fn filename_key_for(sources: &BundleSources) -> [u8; 32] {
    let mut present = sources
        .tagged()
        .into_iter()
        .filter_map(|(tag, bytes)| bytes.map(|bytes| (tag, bytes)));
    let opaque_key = match (present.next(), present.next()) {
        (None, _) => return [0u8; 32],
        // Diffuse-only keeps its historical key: world and model diffuse-only
        // materials share one sidecar, and model sidecars baked before models
        // read siblings stay hits.
        (Some((0x00, diffuse)), None) => *blake3::hash(diffuse).as_bytes(),
        // Any other single input still bakes a slot (height, smoothness or
        // tint alone bakes a specular slot with R = 0), so it needs an address
        // of its own rather than the all-absent zero key. The tag keeps two
        // single-input bundles apart when their bytes coincide.
        (Some((tag, bytes)), None) => {
            let mut h = blake3::Hasher::new();
            h.update(&[tag]);
            h.update(bytes);
            *h.finalize().as_bytes()
        }
        // Rich bundles need complete-content addressing so one material cannot
        // overwrite another that happens to share a diffuse. A diffuse plus a
        // height, smoothness or tint sibling is a *different* bundle from that
        // diffuse alone, so it correctly leaves the shared diffuse-only address.
        (Some(_), Some(_)) => return bundle_hash_for(sources),
    };
    key_for_class(sources.class, opaque_key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prm::cache_filename_for_key;

    const DIFFUSE: &[u8] = b"diffuse-png";
    /// One byte string fed to every sibling, so only tags and mask bits can
    /// keep their keys apart.
    const SHARED: &[u8] = b"shared-sibling-png";

    /// A bundle holding one input, picked by its digest order.
    fn single(input: u8, bytes: &[u8]) -> BundleSources<'_> {
        let mut sources = BundleSources::default();
        let field = match input {
            0 => &mut sources.diffuse,
            1 => &mut sources.specular,
            2 => &mut sources.normal,
            3 => &mut sources.emissive,
            4 => &mut sources.height,
            5 => &mut sources.smoothness,
            6 => &mut sources.tint,
            _ => unreachable!("seven bundle inputs"),
        };
        *field = Some(bytes);
        sources
    }

    fn tagged_key(tag: u8, bytes: &[u8]) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        h.update(&[tag]);
        h.update(bytes);
        *h.finalize().as_bytes()
    }

    #[test]
    fn smoothness_and_tint_fold_in_at_mask_bits_five_and_six() {
        let sources = BundleSources {
            diffuse: Some(DIFFUSE),
            smoothness: Some(b"p"),
            tint: Some(b"t"),
            ..Default::default()
        };
        let mut h = blake3::Hasher::new();
        h.update(&[0b110_0001]);
        h.update(&[0x00]);
        h.update(DIFFUSE);
        h.update(&[0x05]);
        h.update(b"p");
        h.update(&[0x06]);
        h.update(b"t");
        assert_eq!(bundle_hash_for(&sources), *h.finalize().as_bytes());
        assert_eq!(filename_key_for(&sources), bundle_hash_for(&sources));
    }

    #[test]
    fn smoothness_or_tint_alone_bakes_to_its_own_nonzero_tagged_key() {
        let smoothness = filename_key_for(&single(5, SHARED));
        let tint = filename_key_for(&single(6, SHARED));
        assert_ne!(
            smoothness, [0u8; 32],
            "a `_p`-only bundle is not 'no source PNG'"
        );
        assert_ne!(tint, [0u8; 32], "a `_t`-only bundle is not 'no source PNG'");
        assert_eq!(smoothness, tagged_key(0x05, SHARED));
        assert_eq!(tint, tagged_key(0x06, SHARED));
        assert_ne!(smoothness, tint, "`_p` and `_t` from the same bytes");

        // Every single-input key from the same bytes is distinct, so no
        // sibling-only bundle overwrites another's sidecar.
        let keys: Vec<[u8; 32]> = (0..7)
            .map(|input| filename_key_for(&single(input, SHARED)))
            .collect();
        for (i, a) in keys.iter().enumerate() {
            for b in &keys[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn smoothness_and_tint_move_a_diffuse_off_every_other_bundle_address() {
        let with = |smoothness, tint| BundleSources {
            diffuse: Some(DIFFUSE),
            smoothness,
            tint,
            ..Default::default()
        };
        let bundles = [
            ("diffuse", with(None, None)),
            ("diffuse + _p", with(Some(SHARED), None)),
            ("diffuse + _t", with(None, Some(SHARED))),
            ("diffuse + _p + _t", with(Some(SHARED), Some(SHARED))),
            ("_p", single(5, SHARED)),
            ("_t", single(6, SHARED)),
        ];
        assert_eq!(
            filename_key_for(&bundles[0].1),
            *blake3::hash(DIFFUSE).as_bytes(),
            "diffuse alone keeps the address model loading derives"
        );
        // Distinct keys are distinct `.prm` filenames: none overwrites another.
        let filenames: Vec<(&str, String)> = bundles
            .iter()
            .map(|(label, sources)| (*label, cache_filename_for_key(&filename_key_for(sources))))
            .collect();
        for (i, (label_a, a)) in filenames.iter().enumerate() {
            for (label_b, b) in &filenames[i + 1..] {
                assert_ne!(a, b, "{label_a} and {label_b} share a sidecar");
            }
        }
    }

    /// Two bundles whose specular and normal bytes swap places must yield a
    /// different hash because the per-slot prefix byte tags which slot the
    /// bytes belong to.
    #[test]
    fn bundle_hash_distinguishes_slot_assignment() {
        let a = bundle_hash_for(&BundleSources {
            specular: Some(b"alpha"),
            normal: Some(b"beta"),
            ..Default::default()
        });
        let b = bundle_hash_for(&BundleSources {
            specular: Some(b"beta"),
            normal: Some(b"alpha"),
            ..Default::default()
        });
        assert_ne!(a, b);
    }

    /// The pre-smoothness digest: a 5-bit mask over diffuse, specular, normal,
    /// emissive and height, then tags 0x00..0x04 — what the baker hashed
    /// before `_p` and `_t` existed. With height absent it is also the
    /// pre-surface-depth digest, bit for bit.
    fn pre_smoothness_bundle_hash(inputs: [Option<&[u8]>; 5]) -> [u8; 32] {
        let mut mask: u8 = 0;
        for (bit, input) in inputs.iter().enumerate() {
            if input.is_some() {
                mask |= 1u8 << bit;
            }
        }
        let mut h = blake3::Hasher::new();
        h.update(&[mask]);
        for (tag, input) in inputs.iter().enumerate() {
            if let Some(b) = input {
                h.update(&[tag as u8]);
                h.update(b);
            }
        }
        *h.finalize().as_bytes()
    }

    /// The five pre-smoothness inputs from a presence bitset, in digest order.
    fn pre_smoothness_inputs(bits: u8) -> [Option<&'static [u8]>; 5] {
        const BYTES: [&[u8]; 5] = [
            b"diffuse-png",
            b"specular-png",
            b"normal-png",
            b"emissive-png",
            b"height-png",
        ];
        std::array::from_fn(|i| (((bits >> i) & 1) != 0).then_some(BYTES[i]))
    }

    fn sources_from(inputs: [Option<&[u8]>; 5]) -> BundleSources<'_> {
        let [diffuse, specular, normal, emissive, height] = inputs;
        BundleSources {
            diffuse,
            specular,
            normal,
            emissive,
            height,
            smoothness: None,
            tint: None,
            class: SurfaceClass::Opaque,
        }
    }

    /// The bundle-hash inputs for a bundle without a sibling must be
    /// *exactly* what they were before that sibling existed. This replays the
    /// pre-surface-depth algorithm (4-bit mask, tags 0x00..0x03) for every
    /// height-less combination, and the pre-smoothness algorithm (5-bit mask,
    /// tags 0x00..0x04) for every combination without `_p` and `_t`.
    ///
    /// This is the no-rebake property: `baked/materials/` is content-addressed
    /// on these bytes, so a single changed byte here would silently invalidate
    /// and re-bake every `.prm` already on disk.
    #[test]
    fn absent_siblings_keep_the_pre_sibling_bundle_hash() {
        fn pre_height_bundle_hash(
            diffuse: Option<&[u8]>,
            specular: Option<&[u8]>,
            normal: Option<&[u8]>,
            emissive: Option<&[u8]>,
        ) -> [u8; 32] {
            let mut mask: u8 = 0;
            if diffuse.is_some() {
                mask |= 0b001;
            }
            if specular.is_some() {
                mask |= 0b010;
            }
            if normal.is_some() {
                mask |= 0b100;
            }
            if emissive.is_some() {
                mask |= 0b1000;
            }
            let mut h = blake3::Hasher::new();
            h.update(&[mask]);
            for (tag, bytes) in [
                (0x00u8, diffuse),
                (0x01, specular),
                (0x02, normal),
                (0x03, emissive),
            ] {
                if let Some(b) = bytes {
                    h.update(&[tag]);
                    h.update(b);
                }
            }
            *h.finalize().as_bytes()
        }

        for bits in 0u8..16 {
            let inputs = pre_smoothness_inputs(bits);
            let [diffuse, specular, normal, emissive, _] = inputs;
            assert_eq!(
                bundle_hash_for(&sources_from(inputs)),
                pre_height_bundle_hash(diffuse, specular, normal, emissive),
                "height-less bundle {bits:04b} must hash exactly as it did before \
                 the height sibling existed"
            );
        }
        for bits in 0u8..32 {
            let inputs = pre_smoothness_inputs(bits);
            assert_eq!(
                bundle_hash_for(&sources_from(inputs)),
                pre_smoothness_bundle_hash(inputs),
                "bundle {bits:05b} without `_p` or `_t` must hash exactly as it did \
                 before those siblings existed"
            );
        }
    }

    /// The same promise for the `.prm` filename stem: without a `_p` or `_t`
    /// sibling (and, before that, without height), every bundle keeps the
    /// address it already has on disk, so no existing sidecar is orphaned or
    /// rewritten.
    #[test]
    fn absent_siblings_keep_their_filename_key() {
        for bits in 0u8..32 {
            let inputs = pre_smoothness_inputs(bits);
            let expected = match bits.count_ones() {
                0 => [0u8; 32],
                // Diffuse-only keeps the bare content hash that model loading
                // derives at runtime — the one address that is not tagged.
                1 if bits == 1 => *blake3::hash(inputs[0].unwrap()).as_bytes(),
                1 => {
                    let tag = bits.trailing_zeros() as u8;
                    let mut h = blake3::Hasher::new();
                    h.update(&[tag]);
                    h.update(inputs[tag as usize].unwrap());
                    *h.finalize().as_bytes()
                }
                _ => pre_smoothness_bundle_hash(inputs),
            };
            assert_eq!(
                filename_key_for(&sources_from(inputs)),
                expected,
                "bundle {bits:05b} without `_p` or `_t`"
            );
        }
        // A present height, smoothness or tint sibling does move the address —
        // otherwise two different bundles would share one `.prm`.
        let base = BundleSources {
            diffuse: Some(b"diffuse-png"),
            specular: Some(b"specular-png"),
            ..Default::default()
        };
        for widened in [
            BundleSources {
                height: Some(b"sibling-png"),
                ..base
            },
            BundleSources {
                smoothness: Some(b"sibling-png"),
                ..base
            },
            BundleSources {
                tint: Some(b"sibling-png"),
                ..base
            },
        ] {
            assert_ne!(filename_key_for(&widened), filename_key_for(&base));
        }
    }

    /// Filename key falls back to specular when diffuse is missing, but the
    /// 0x01 prefix prevents a collision with a diffuse PNG whose bytes
    /// happen to equal the specular bytes.
    #[test]
    fn filename_key_specular_fallback_does_not_collide_with_diffuse() {
        let bytes: &[u8] = b"identical-payload";
        let diff_only = filename_key_for(&BundleSources {
            diffuse: Some(bytes),
            ..Default::default()
        });
        let spec_only = filename_key_for(&BundleSources {
            specular: Some(bytes),
            ..Default::default()
        });
        assert_ne!(diff_only, spec_only);
    }

    #[test]
    fn all_absent_key_is_zero() {
        for class in CLASSES {
            let absent = BundleSources {
                class,
                ..Default::default()
            };
            assert_eq!(filename_key_for(&absent), [0u8; 32], "{class:?}");
        }
    }

    const CLASSES: [SurfaceClass; 3] = [
        SurfaceClass::Opaque,
        SurfaceClass::Cutout,
        SurfaceClass::Translucent,
    ];

    /// One content bakes three ways, so it needs three addresses and three
    /// header hashes, whether or not a sibling sits beside the diffuse. That
    /// the opaque one is today's is what the tests above pin.
    #[test]
    fn each_class_gives_one_content_its_own_key_and_hash() {
        for height in [None, Some(SHARED)] {
            let of = |class| BundleSources {
                diffuse: Some(DIFFUSE),
                height,
                class,
                ..Default::default()
            };
            let keys = CLASSES.map(|class| filename_key_for(&of(class)));
            let hashes = CLASSES.map(|class| bundle_hash_for(&of(class)));
            for table in [keys, hashes] {
                assert_ne!(table[0], table[1]);
                assert_ne!(table[0], table[2]);
                assert_ne!(table[1], table[2]);
            }
        }
    }

    /// Pins the leading `slot_mask` byte and bit-index prefixes: a diffuse-only
    /// bundle of bytes `[0xAA, 0xBB]` must hash the byte stream
    /// `[0x01, 0x00, 0xAA, 0xBB]`. Any refactor that reorders those prefix
    /// bytes or drops the slot_mask byte would silently invalidate every
    /// existing `.prm` cache — this test catches that.
    #[test]
    fn bundle_hash_for_pins_wire_format() {
        // Computed offline: blake3([0x01, 0x00, 0xAA, 0xBB])
        let expected: [u8; 32] = [
            0x73, 0x7e, 0xb8, 0x89, 0x4d, 0xa5, 0x47, 0x24, 0x8d, 0xb5, 0xd4, 0x9e, 0xdb, 0xd5,
            0xd0, 0x01, 0x49, 0xe8, 0x68, 0xc3, 0x89, 0xd5, 0xa9, 0xcb, 0x57, 0xc8, 0xb2, 0x04,
            0x7c, 0xc1, 0x7b, 0xbe,
        ];
        let got = bundle_hash_for(&BundleSources {
            diffuse: Some(&[0xAAu8, 0xBB]),
            ..Default::default()
        });
        assert_eq!(got, expected);
    }
}
