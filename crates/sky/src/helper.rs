// Checking the helpers on a layer's `glow` and `visible`: what decides each texel.
// See: context/lib/resource_management.md §4.8

use postretro_level_format::sky::{MAX_SKY_HELPERS, bounds};
use serde_json::Value;

use crate::descriptor::{
    BlinkHelper, DrivenByHelper, HelperDescriptor, OrderPlace, StreakHelper, TransitionDescriptor,
};
use crate::fields::{Fields, Read, shown};
use crate::layer::{Notes, control, image_name};
use crate::warning::Fault;

/// The shortest a blink's loop may be: the flash limit nothing turns off.
const SHORTEST_BLINK_SECONDS: f32 = 0.5;
/// A streak's order maps are counted in a byte.
const MOST_STREAK_MAPS: usize = u8::MAX as usize;

/// One helper or a list of them.
pub(crate) fn helpers(
    fields: &Fields<'_>,
    property: &str,
    layer: (&str, &str),
    notes: &mut Notes,
) -> Read<Vec<HelperDescriptor>> {
    let path = fields.path(property);
    let listed = match fields.get(property) {
        None => return Ok(Vec::new()),
        Some(Value::Array(list)) => list.as_slice(),
        Some(one) => std::slice::from_ref(one),
    };
    if listed.len() > MAX_SKY_HELPERS {
        return Err(Fault::at(
            path,
            format!(
                "it holds {} helpers; a property takes up to {MAX_SKY_HELPERS}",
                listed.len()
            ),
        ));
    }
    let read = |(at, value): (usize, &Value)| {
        let path = match listed.len() {
            1 => path.clone(),
            _ => format!("{path}[{at}]"),
        };
        helper(&Fields::new(value, &path)?, property, layer, notes)
    };
    listed.iter().enumerate().map(read).collect()
}

fn helper(
    fields: &Fields<'_>,
    property: &str,
    (sky, label): (&str, &str),
    notes: &mut Notes,
) -> Read<HelperDescriptor> {
    let place = || {
        Ok(OrderPlace {
            span: fields.optional("span", bounds::LENGTH)?,
            facing: fields.optional("facing", bounds::FINITE)?.unwrap_or(0.0),
        })
    };
    let one_order = || {
        let order = fields.get("order");
        order
            .map(|order| image_name(order, &fields.path("order")))
            .transpose()
    };
    let refuse = |problem: &str| Err(Fault::at(fields.here(), problem));
    let (helper, own) = match (fields.tag("bind"), property) {
        (Some("drivenBy"), _) => {
            let helper = HelperDescriptor::DrivenBy(DrivenByHelper {
                control: control(fields, notes)?,
                transition: transition(fields)?,
                order: one_order()?,
                place: place()?,
            });
            (helper, ["control", "transition"].as_slice())
        }
        (Some("streak"), "glow") => {
            let helper = HelperDescriptor::Streak(StreakHelper {
                control: control(fields, notes)?,
                width: fields.number("width", bounds::WIDTH)?,
                color: match fields.get("color") {
                    Some(_) => fields.triple("color", bounds::AT_LEAST_ZERO)?,
                    None => [1.0; 3],
                },
                order: streak_orders(fields)?,
                place: place()?,
            });
            (helper, ["control", "width", "color"].as_slice())
        }
        (Some("streak"), _) => {
            return refuse("a streak lights texels, so it goes on `glow` alone");
        }
        (Some("blink"), _) => {
            let mut seconds = fields.number("seconds", bounds::AT_LEAST_ZERO)?;
            if seconds < SHORTEST_BLINK_SECONDS {
                let short = Fault::at(
                    fields.path("seconds"),
                    format!("a blink of {seconds} seconds flashes too fast"),
                );
                let outcome = format!("it is raised to {SHORTEST_BLINK_SECONDS}");
                notes.note(short.warn(sky, Some(label), &outcome));
                seconds = SHORTEST_BLINK_SECONDS;
            }
            let helper = HelperDescriptor::Blink(BlinkHelper {
                seconds,
                share: fields.optional("share", bounds::SHARE)?.unwrap_or(0.8),
                order: one_order()?,
                place: place()?,
            });
            (helper, ["seconds", "share"].as_slice())
        }
        (Some("drivenNumber"), _) => {
            return refuse(
                "drivenBy with `from` and `to` moves a number; this takes \
                 drivenBy(control, { order, transition })",
            );
        }
        _ => return refuse("it is not drivenBy, streak or blink"),
    };
    let known = [["bind", "order", "span", "facing"].as_slice(), own].concat();
    notes.strangers(sky, Some(label), fields.strangers(&known));
    Ok(helper)
}

fn transition(fields: &Fields<'_>) -> Read<TransitionDescriptor> {
    let Some(value) = fields.get("transition") else {
        return Ok(TransitionDescriptor::Cut);
    };
    match value.as_str() {
        Some("stutter") => Ok(TransitionDescriptor::Stutter),
        Some("fade") => Ok(TransitionDescriptor::Fade),
        Some("cut") => Ok(TransitionDescriptor::Cut),
        _ => Err(Fault::at(
            fields.path("transition"),
            format!("{} is not \"stutter\", \"fade\" or \"cut\"", shown(value)),
        )),
    }
}

/// A streak's map, or its list of them.
fn streak_orders(fields: &Fields<'_>) -> Read<Vec<String>> {
    let path = fields.path("order");
    let listed = match fields.need("order")? {
        Value::Array(list) => list.as_slice(),
        one => std::slice::from_ref(one),
    };
    if !(1..=MOST_STREAK_MAPS).contains(&listed.len()) {
        return Err(Fault::at(
            path,
            format!(
                "it lists {} order maps; a streak takes 1 to {MOST_STREAK_MAPS}",
                listed.len()
            ),
        ));
    }
    listed
        .iter()
        .map(|order| image_name(order, &path))
        .collect()
}
