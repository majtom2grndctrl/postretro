//! `apply <map> <recipe>`: a flat text file of edit verbs, one a line, run
//! on one map as one write. Each line reads the map the lines before it
//! left; a refusal on any writes nothing.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

#[cfg(test)]
mod names_tests;
mod recipe;
#[cfg(test)]
mod recipe_tests;
#[cfg(test)]
mod tests;

use super::chain::{Chain, FromLine, How};
use super::opening::{Map, MapSource};
use super::{Seams, open, plan};
use crate::map::output::{Failure, Output};
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::{Refusal, usage};

pub(super) fn apply(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let [map, typed] = &args.positionals[..] else {
        return Err(usage(
            "apply needs a map and a recipe: a text file of edit verbs, one a line",
        ));
    };
    let recipe = recipe::read(typed, map)?;
    let (opened, opening) = open(map)?;
    let opening = opening.for_recipe();
    let mut chain = Chain::new(&opening);
    for line in &recipe {
        let number = line.number;
        let refuse = |refusal: Refusal| refusal.midway(number);
        let (step, made) = {
            let map = Map::of(MapSource::Standing(chain.standing()));
            let session = plan(&line.verb, &line.args, &map).map_err(refuse)?;
            let made = line.binds.as_ref().map(|_| session.made());
            let (step, _) = session.close().map_err(refuse)?;
            (step, made)
        };
        let binds = line.binds.as_deref().zip(made);
        if let Some((name, made)) = &binds
            && made.is_empty()
        {
            let message = format!(
                "`{name}` would hold nothing: `{}` added no object here; bind the line that \
                 makes one",
                line.verb
            );
            let refusal = Refusal::failure(Some(map.clone()), Failure::Refused(message));
            return Err(refuse(refusal));
        }
        chain.take(Some(FromLine { number, binds }), step);
    }
    chain.finish(&opened, &How::of(args), seams, None)
}
