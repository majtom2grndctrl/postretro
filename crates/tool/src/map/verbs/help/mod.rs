//! `--help` for each read and edit verb. A read verb's text goes in `read`;
//! an edit verb's in its family's file, which `edit` wraps in what they all
//! share.
//!
//! See: context/lib/build_pipeline.md §Map editing

mod apply;
mod containers;
mod edit;
mod geometry;
mod keys;
mod merge;
mod new;
mod read;
mod rigid;
mod texture;
mod update;

const SELECTION: &str = "\
SELECTION:
  One or more terms, each one shell word. Descriptors name objects, and
  several select all they name; one that names nothing leaves nothing
  selected:
    label:<l>  name:<n>  region:<n>  worldspawn
    group#<id>  group#<id>/<name>  group[…]  layer#<id>  layer#default
    <class>@x,y,z  <class>[x,y,z..x,y,z]  brush[x,y,z..x,y,z]
    <brush>:+z  <brush>:(nx,ny,nz)  <any>~N
  Filters narrow: an object matches when every one does:
    class:<glob>  kind:<entity|brush|face|group|layer>  key:<k>  key:<k>=<glob>
    texture:<glob>  normal:<+x|-x|+y|-y|+z|-z>   faces that way
    in:<region name or descriptor>  bounds:x,y,z..x,y,z
    group:<name glob>  layer:<name glob>  link:<id>   the groups or layers
    members:<name glob>   what a matching group or layer holds, at any depth
    <group descriptor>/<term>   the term's objects inside that group
    not:<filter>   leaves out what the filter matches; write it beside a
    term that selects. A plain name in it that the map lacks refuses
  in: and bounds: match no group or layer, unless group:, layer:, link:,
  kind:group or kind:layer stands beside them: then one that holds a
  matching object matches.
  A word equal to a descriptor the map prints selects that object before
  the grammar reads it. Globs take * and ?. label: takes none and names one
  exact label; key:label=<glob> matches many. Faces are selected by a face
  descriptor, kind:face or normal:; the face verbs also take a brush, brush
  entity, group or layer as the faces it holds. Run
  `postretro map --agent-guide` for the full guide.";

/// The help text for one verb.
pub(crate) fn verb(name: &str) -> String {
    edit::verb(name).unwrap_or_else(|| read::verb(name))
}
