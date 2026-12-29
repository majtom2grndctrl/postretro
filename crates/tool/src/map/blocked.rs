//! Every reason a verb refuses or skips over a link or a lock, in one list.
//! Each message names the command that gets past it, or says that only the
//! author can: an agent has no editor. A test runs each way out it names.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

/// The reasons, each with the message it prints.
macro_rules! reasons {
    ($(#[$about:meta])* $reasons:ident: $($(#[$doc:meta])* $name:ident { $($field:ident),* } => $text:literal,)*) => {
        $(#[$about])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub(crate) enum $reasons {
            $($(#[$doc])* $name { $($field: String),* },)*
        }

        #[cfg(test)]
        impl $reasons {
            /// One of each reason, every field holding `field`.
            pub(crate) fn each(field: &str) -> Vec<Self> {
                vec![$(Self::$name { $($field: field.to_string()),* }),*]
            }
        }

        impl std::fmt::Display for $reasons {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                match self {
                    $(Self::$name { $($field),* } => write!(formatter, $text),)*
                }
            }
        }
    };
}

pub(crate) use reasons;

reasons! {
    /// What blocks an edit over a link or a lock.
    Blocked:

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
    /// A link inside a link, or around one. `inner` is the group inside.
    NestedLink { link, inner } =>
        "linked group `link:{link}` nests in another link or holds one; `unlink {inner}` first, \
         which leaves that group following only the group around it",
    /// Instances no motion carries onto each other. `odd` holds those unlike
    /// the rest.
    UnprovedLink { link, odd } =>
        "the instances of `link:{link}` are not proved copies of each other, so an edit cannot \
         reach each one alike; `unlink {odd}` first, which parts what differs and changes nothing \
         it holds",
    /// Turned instances that differ in nothing but hold a class whose place
    /// in them is unknown. `odd` holds all but one.
    UnknownClass { link, why, odd } =>
        "whether the instances of `link:{link}` are copies of each other hangs on a class the tool \
         does not know: {why}; declare it in an FGD that `[trenchbroom] definitions` in \
         `postretro.toml` lists, or `unlink {odd}` first, which parts copies that may be alike",
    /// An edit after which the instances would no longer be copies.
    PartsLink { link, copy } =>
        "the edit would leave the instances of `link:{link}` no longer copies of each other, and \
         TrenchBroom would unlink them; `unlink {copy}` first, and the edit lands there alone",
    /// `--with-refs` in one copy, where the same reference in another reaches
    /// something else.
    RewritesOneCopy { object, key, link, copy } =>
        "--with-refs would leave `{key}` of {object} unlike its copies on `link:{link}`, whose own \
         references reach something else; `unlink {copy}` first, which then no longer follows the \
         rest",
    /// Geometry in an instance no quarter turn or mirror reaches.
    OffAxes { link, turned } =>
        "`link:{link}` has instances turned against each other by no quarter turn or mirror along \
         the axes, and no exact geometry carries there; `unlink {turned}` first, which then no \
         longer follows the rest. Only the author can cut every instance alike",
    /// Geometry in an instance placed too loosely to carry it exactly.
    InexactLink { link, loose } =>
        "no exact motion carries the selected instance of `link:{link}` onto every other; `unlink \
         {loose}` first, which then no longer follows the rest. Only the author can cut every \
         instance alike",
    /// A copy that would hold a link inside a link.
    CopyNests { object, link, inner } =>
        "cloning {object} would nest another instance of `link:{link}` in a linked group; `unlink \
         {inner}` first",
    /// A linked copy of a group that holds groups on a link of their own.
    LinkedCopyNests { object, link, inner } =>
        "a linked copy of {object} would nest `link:{link}`, which other groups are on; `unlink \
         {inner}` first, or leave --linked out for a copy that follows nothing",
    /// A linked copy made inside an instance.
    LinkedCopyInside { object, around } =>
        "{object} sits in linked group {around}, where a linked copy of it would nest; without \
         --linked, clone adds one copy to every instance, and those follow each other",
    /// Brushes of an instance, taken out of it.
    LeavesInstance { object, link, copy } =>
        "{object} sits in linked group `link:{link}`; its brushes go only --into a group of the \
         same instance, so every instance can take its own. `unlink {copy}` first to change that \
         one alone",
    /// Brushes from outside a link, taken into it.
    EntersInstance { object, link, copy } =>
        "{object} sits outside linked group `link:{link}`, so the other instances have no copy of \
         it to take; `unlink {copy}` first to add it to that one alone",
    /// A point entity of a class whose box the tool does not know.
    UnknownPlace { object, undeclared, link, copy } =>
        "{object}: {undeclared}, so where TrenchBroom puts it in a turned instance of \
         `link:{link}` is unknown; `unlink {copy}` first to leave that instance out",
    /// A facing the tool cannot turn into another instance's frame.
    UnknownFacing { object, link, reason, copy } =>
        "{object}: in `link:{link}`: {reason}; `unlink {copy}` first to leave that instance out",
    /// A cut whose selection holds a brush and its copy.
    CutsBothCopies { object, copy, link } =>
        "the selection holds {object} and its copy {copy} in another instance of `{link}`; \
         select the brush in one instance, and the cut lands in each",
    /// A cutter that is a selected brush's copy.
    CutterIsCopy { cutter, copy, link } =>
        "the --cutter {cutter} is also selected: {copy} is its copy in another instance of \
         `{link}`; cut with a brush outside that link",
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
