// What a strike's clip gets wrong. None of it fails load.
// See: context/lib/entity_model.md §Components (Weapon activations)

use postretro_foundation::{
    ActivationAction, AttackMoment, StrikeDescriptor, StrikeTimingRow, StrikeTimingSource,
    StrikeTimings,
};

use crate::scripting_systems::hit_zones::HitZoneStore;

/// Warn about each problem once a level. The message names everything the
/// problem depends on, so it is its own key: a reload that leaves it alone stays
/// quiet, and one that makes another warns.
pub(super) fn warn_clip_problems(table: &StrikeTimings, models: &HitZoneStore) {
    for row in table.rows() {
        let Some((clip, problem)) = row.clip.as_deref().zip(problem(row)) else {
            continue;
        };
        let mode = row
            .mode
            .as_deref()
            .map_or(String::new(), |mode| format!(" mode `{mode}`"));
        let action = match row.lane.action() {
            ActivationAction::Primary => "primary",
            ActivationAction::Secondary => "secondary",
        };
        let message = format!(
            "`{}`{mode} {action} strike {} (`{}`), clip `{clip}`: {problem}",
            row.owner, row.step, row.strike
        );
        warn_once(models, &message);
    }
}

/// Warn about each moment of attack `owner` whose window would open only once
/// the next one has begun, which ends it: `strike` never hits there. A span
/// opens its window at once.
pub(super) fn warn_windows_cut(
    owner: &str,
    strike: Option<&StrikeDescriptor>,
    moments: &[AttackMoment<'_>],
    models: &HitZoneStore,
) {
    let opens = strike
        .and_then(|strike| strike.window)
        .map_or(0, |window| window.start_ms);
    if opens == 0 {
        return;
    }
    for moment in moments.iter().filter(|moment| moment.span_ms.is_none()) {
        let Some(next) = moment.next_ms.filter(|next| *next <= opens) else {
            continue;
        };
        let AttackMoment { event, clip, .. } = moment;
        warn_once(
            models,
            &format!(
                "`{owner}`, clip `{clip}`: the strike's `window` opens {opens} ms after event \
                 `{event}`, but the attack's next event follows it by {next} ms and starts the \
                 strike anew, so `{event}` never hits"
            ),
        );
    }
}

fn warn_once(models: &HitZoneStore, message: &str) {
    if models.mark_strike_timing_warning(message) {
        log::warn!("[Strikes] {message}");
    }
}

fn problem(row: &StrikeTimingRow) -> Option<String> {
    match row.source {
        StrikeTimingSource::Ms => None,
        StrikeTimingSource::MsClipMissing => Some(
            "its viewmodel has no such clip, so `swingMs` and `window` time the strike".to_string(),
        ),
        StrikeTimingSource::MsClipLacksHit => Some(
            "the clip has no `hit` span, so `swingMs` and `window` time the strike; with neither, \
             it lasts the clip's length and hits as it starts"
                .to_string(),
        ),
        StrikeTimingSource::Clip => {
            let (opens, closes) = row.timing.chain_ms?;
            let (_, end) = row.timing.window_ms;
            if end > closes {
                Some(format!(
                    "its `hit` span ends at {end} ms, after the chain closes at {closes} ms, so \
                     no strike can follow it"
                ))
            } else if end > opens {
                Some(format!(
                    "its `hit` span ends at {end} ms, after the chain opens at {opens} ms, so the \
                     next strike waits for the span's end"
                ))
            } else {
                None
            }
        }
    }
}
