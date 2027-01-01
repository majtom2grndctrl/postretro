// Committing a mod's carried resource vocabulary (`defineResource`): the
// registry copy and data-registry copy every grant and item consumer reads.
// See: context/lib/items.md §1 · context/lib/scripting.md §2, §5

use std::sync::Arc;

use postretro_foundation::resources::ResourceVocabulary;

use crate::ctx::ScriptCtx;

/// Install `vocabulary` as the committed resource table on both registries.
pub fn commit_resource_vocabulary(ctx: &ScriptCtx, vocabulary: ResourceVocabulary) {
    let vocabulary = Arc::new(vocabulary);
    ctx.registry
        .borrow_mut()
        .set_resource_vocabulary(Arc::clone(&vocabulary));
    ctx.data_registry.borrow_mut().resources = vocabulary;
}
