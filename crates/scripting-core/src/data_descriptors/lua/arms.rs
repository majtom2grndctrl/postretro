// Reads a player's `arms` off a Luau descriptor.
// See: context/lib/scripting.md §1 (parser twins)

use super::super::*;
use super::strict_block::own_field_from_lua;

pub(super) fn arms_from_lua(components: &Table) -> Result<Option<ArmsDescriptor>, DescriptorError> {
    let value = own_field_from_lua(components, ARMS_KEY, ARMS_BLOCK_DEPTH, inherited_arms)?;
    value.map(arms_from_value).transpose()
}
