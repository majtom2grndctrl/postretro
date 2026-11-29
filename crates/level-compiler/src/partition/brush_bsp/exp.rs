// EXPERIMENT (portal-reduction study, not engine code): environment switches
// for the occluder tier's splitter choice. With none set the tier behaves as
// on main.

use std::sync::OnceLock;

pub(crate) struct Exp {
    /// `PR_EXP_COUNT=section`: count each occluding section as one unit
    /// (build attempt 1). Default: brushes that occlude alone only (main).
    pub count_sections: bool,
    /// `PR_EXP_SPLIT`: spanning weight (main: 8).
    pub split_penalty: f64,
    /// `PR_EXP_IMBALANCE`: balance weight (main: 1).
    pub imbalance: f64,
    /// `PR_EXP_CROSS`: slice credit weight (main: 64).
    pub cross_weight: f64,
    /// `PR_EXP_PEEL=1`: a plane whose slice through the region holds no open
    /// interior space splits before any scored plane.
    pub peel: bool,
    /// `PR_EXP_PEEL_MAX`: largest opening, m², a peeled plane may leave (0.01).
    pub peel_max_opening: f64,
    /// `PR_EXP_OPEN`: weight of the open (interior) fraction of the plane's
    /// slice, added to the score (main: 0).
    pub open_weight: f64,
    /// `PR_EXP_CAP_FIRST=1`: a region wider than the cell-size cap takes its
    /// cap line before any occluder plane, so occluder planes split only
    /// inside cap-sized blocks.
    pub cap_first: bool,
}

fn num(name: &str, default: f64) -> f64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

pub(crate) fn exp() -> &'static Exp {
    static EXP: OnceLock<Exp> = OnceLock::new();
    EXP.get_or_init(|| Exp {
        count_sections: std::env::var("PR_EXP_COUNT").is_ok_and(|v| v == "section"),
        split_penalty: num("PR_EXP_SPLIT", 8.0),
        imbalance: num("PR_EXP_IMBALANCE", 1.0),
        cross_weight: num("PR_EXP_CROSS", 64.0),
        peel: num("PR_EXP_PEEL", 0.0) != 0.0,
        peel_max_opening: num("PR_EXP_PEEL_MAX", 0.01),
        open_weight: num("PR_EXP_OPEN", 0.0),
        cap_first: num("PR_EXP_CAP_FIRST", 0.0) != 0.0,
    })
}
