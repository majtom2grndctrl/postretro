//! Every reason a verb refuses or skips over a link or a lock, in one list.
//! Each message names the command that gets past it, or says that only the
//! author can: an agent has no editor. A test runs each way out it names.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

/// The reasons, each with the message it prints.
macro_rules! reasons {
    ($($(#[$doc:meta])* $name:ident { $($field:ident),* } => $text:literal,)*) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub(crate) enum Blocked {
            $($(#[$doc])* $name { $($field: String),* },)*
        }

        impl std::fmt::Display for Blocked {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self {
                    $(Self::$name { $($field),* } => write!(formatter, $text),)*
                }
            }
        }
    };
}

reasons! {
    /// An edit to a locked region's own entity or brush.
    LockedRegion { object, region } =>
        "{object} belongs to locked region `{region}`; no flag edits a locked region's own \
         entities or brushes, only the author can",
    /// An object that is in a locked region, or that the edit would put
    /// there. `hit` names the region.
    InsideLock { object, stands, hit } =>
        "{object} {stands} {hit}; pass --force-lock only when the author asks for it",
    /// A brush added to a locked region's own entity.
    IntoLockedRegion { object, region } =>
        "{object} belongs to locked region `{region}`; no flag adds a brush to a locked region's \
         own entities, only the author can",
    /// A copy would lock more of the map than the author did.
    CopiesLockedRegion { object, region } =>
        "cloning {object} would copy locked region `{region}`; no flag copies a locked region, \
         only the author can",
    /// A region renamed or added under a locked region's name.
    TakesLockedName { name } =>
        "a map_region cannot take the name `{name}`: that names a locked region; give it another",
    /// A link inside a link, or around one.
    NestedLink { link } =>
        "linked group `link:{link}` nests in another link or holds one; edit it in TrenchBroom",
    /// Instances no motion carries onto each other.
    UnprovedLink { link } =>
        "the instances of `link:{link}` are not proved copies of each other, so an edit cannot \
         reach each one alike; edit them in TrenchBroom",
    /// An edit after which the instances would no longer be copies.
    PartsLink { link } =>
        "the edit would leave the instances of `link:{link}` no longer copies of each other; \
         TrenchBroom would unlink them",
    /// Geometry in an instance no quarter turn or mirror reaches.
    OffAxes { link } =>
        "an instance of `link:{link}` is turned against the selected one by no quarter turn or \
         mirror along the axes, and no exact geometry carries there; make this edit in \
         TrenchBroom",
    /// Geometry in an instance placed too loosely to carry it exactly.
    InexactLink { link } =>
        "no exact motion carries the selected instance of `link:{link}` onto every other; its \
         copies are not exact, so make this edit in TrenchBroom",
    /// A copy that would hold a link inside a link.
    CopyNests { object, link } =>
        "cloning {object} would nest another instance of `link:{link}` in a linked group; clone \
         it in TrenchBroom",
    /// Brushes of an instance, taken out of it.
    LeavesInstance { object, link } =>
        "{object} sits in linked group `link:{link}`; its brushes go only --into a group of the \
         same instance, so every instance can take its own",
    /// Brushes from outside a link, taken into it.
    EntersInstance { object, link } =>
        "{object} sits outside linked group `link:{link}`, so the other instances have no copy of \
         it to take; add it in TrenchBroom",
    /// A point entity of a class whose box the tool does not know.
    UnknownPlace { object, classname, link } =>
        "{object}: class `{classname}` is not in the engine FGD, so where TrenchBroom puts it in \
         a turned instance of `link:{link}` is unknown",
    /// A facing the tool cannot turn into another instance's frame.
    UnknownFacing { object, link, reason } =>
        "{object}: in `link:{link}`: {reason}",
    /// A cut whose selection holds a brush and its copy.
    CutsBothCopies { object, copy, link } =>
        "the selection holds {object} and its copy {copy} in another instance of `{link}`; \
         select the brush in one instance, and the cut lands in each",
    /// A cutter that is a selected brush's copy.
    CutterIsCopy { cutter, copy, link } =>
        "the --cutter {cutter} is also selected: {copy} is its copy in another instance of \
         `{link}`",
    /// An object taken out of an instance alone, or grouped inside it.
    InsideInstance { object, copy, link } =>
        "{object} is inside {copy}, a copy linked by `link:{link}`, and the change would part it \
         from the other copies; name {copy} to change it whole, or `unlink {copy}` first to change \
         that one alone",
    /// An object or a new group put into an instance.
    IntoInstance { target, copy, link } =>
        "--into {target} adds to {copy}, a copy linked by `link:{link}`, and the other copies \
         would lack it; `unlink {copy}` first to change that one alone",
}
