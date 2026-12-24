//! `--help` for each read and edit verb. A read verb's text goes in `read`;
//! an edit verb's in its family's file, which `edit` wraps in what they all
//! share.
//!
//! See: context/lib/build_pipeline.md §Map editing

mod edit;
mod geometry;
mod keys;
mod new;
mod read;
mod rigid;
mod texture;

const SELECTION: &str = "\
SELECTION:
  One or more terms, each one shell word; an object matches when every term
  does. A descriptor names objects:
    label:<l>  name:<n>  region:<n>  worldspawn
    group#<id>  group#<id>/<name>  group[…]  layer#<id>  layer#default
    <class>@x,y,z  <class>[x,y,z..x,y,z]  brush[x,y,z..x,y,z]
    <brush>:+z  <brush>:(nx,ny,nz)  <any>~N
  Filters narrow:
    class:<glob>  kind:<entity|brush|face|group|layer>  key:<k>  key:<k>=<glob>
    texture:<glob>  link:<id>  in:<region name or descriptor>
    group:<name glob>  layer:<name glob>  bounds:x,y,z..x,y,z
    <group descriptor>/<term>   the term's objects inside that group
  A word equal to a descriptor the map prints selects that object before
  the grammar reads it. Globs take * and ?. label: takes none and names one
  exact label; key:label=<glob> matches many. Faces are selected by a face
  descriptor or kind:face; the face verbs also take a brush, brush entity,
  group or layer as the faces it holds. Run `postretro map --agent-guide`
  for the full guide.";

/// The help text for one verb.
pub(crate) fn verb(name: &str) -> String {
    edit::verb(name).unwrap_or_else(|| read::verb(name))
}
