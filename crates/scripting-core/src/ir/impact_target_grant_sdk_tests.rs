// The mend row in both SDK runtimes: a target-addressed health grant gated on
// the friendly-fire row's damage scale lowers to one wire.
// See: context/lib/scripting.md §2 (Allegiance in policies)
use super::*;

#[test]
fn target_grant_health_and_damage_scale_lower_identically_across_runtimes() {
    const TYPESCRIPT_FIXTURE: &str = r#"
        import { defineImpactEvent, when } from "postretro";
        const mending = defineImpactEvent("mending", { tag: "drone" }, (impact) => [
          when(impact.damageScale.eq(0), [impact.target.grantHealth(impact.raw)]),
        ]);
        JSON.stringify((mending as unknown as { policy: unknown[] }).policy);
    "#;
    const LUAU_FIXTURE: &str = r#"
        local Postretro = require("postretro")
        local mending = Postretro.defineImpactEvent("mending", { tag = "drone" }, function(impact)
          return {
            Postretro.when(impact.damageScale:eq(0), { impact.target:grantHealth(impact.raw) }),
          }
        end)
        return mending.policy
    "#;

    let typescript = quickjs_fixture_value(TYPESCRIPT_FIXTURE);
    let luau = luau_fixture_value(LUAU_FIXTURE);
    assert_eq!(
        serde_json::to_vec(&typescript).expect("serialize TypeScript wire"),
        serde_json::to_vec(&luau).expect("serialize Luau wire"),
        "the mend row must lower byte-identically"
    );

    let group = &typescript[0];
    assert_eq!(
        group["when"]["a"],
        serde_json::json!({ "op": "input", "name": "@impact.damageScale" }),
        "{group}"
    );
    assert_eq!(
        group["do"][0],
        serde_json::json!({
            "primitive": "grantHealth",
            "target": "@impact.target",
            "args": { "amount": { "op": "input", "name": "@impact.raw" } },
        })
    );
}
