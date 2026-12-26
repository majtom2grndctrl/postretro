// Reads a player's `arms` off a QuickJS descriptor.
// See: context/lib/scripting.md §1 (parser twins)

use super::super::*;
use super::strict_block::own_field_from_js;

pub(super) fn arms_from_js(
    components: &Object<'_>,
) -> Result<Option<ArmsDescriptor>, DescriptorError> {
    let value = own_field_from_js(components, ARMS_KEY, ARMS_BLOCK_DEPTH, inherited_arms)?;
    value.map(arms_from_value).transpose()
}
