// What a strike's clip gets wrong. None of it fails load.
// See: context/lib/entity_model.md §Components (Weapon activations)

use postretro_foundation::{
    ActivationAction, AttackMoment, ResolvedMeleeMode, StrikeTimingRow, StrikeTimingSource,
    StrikeTimings, never_opens_before, whole_ms,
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
/// the next one has begun, which ends it: `swing` never hits there, or on its
/// last pass alone, at attack speed 1. A span opens its window at once, and a charge puts its swing
/// off past the moment.
pub(super) fn warn_windows_cut(
    owner: &str,
    swing: &ResolvedMeleeMode<'_>,
    moments: &[AttackMoment<'_>],
    models: &HitZoneStore,
) {
    let opens = swing.strike.window_or_start().start_ms;
    if swing.charges {
        return;
    }
    for moment in moments.iter().filter(|moment| moment.span_ms.is_none()) {
        let AttackMoment { event, clip, .. } = moment;
        let (next, follows, hits) = match (moment.next, moment.next_pass) {
            (Some(next), _) => (next, "the attack's next event", "never hits"),
            (None, Some(next)) => (
                next,
                "the next pass's first event",
                "hits only on the last pass",
            ),
            (None, None) => continue,
        };
        if !never_opens_before(opens, next) {
            continue;
        }
        warn_once(
            models,
            &format!(
                "`{owner}`, clip `{clip}`: the strike's `window` opens {opens} ms after event \
                 `{event}`, but {follows} comes {next} ms after it and starts the strike anew, so \
                 `{event}` {hits}",
                next = whole_ms(next),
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
            "its weapon has no viewmodel with such a clip, so `swingMs` and `window` time the strike".to_string(),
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
