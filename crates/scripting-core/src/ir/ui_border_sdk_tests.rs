// The 9-slice `border` prop authors the same descriptor, and refuses the same
// mistakes, in both SDK runtimes.
// See: context/lib/ui.md §1
use super::*;
use crate::ui::descriptor::Widget;

#[test]
fn border_props_match_in_both_sdk_runtimes_on_every_widget_that_takes_one() {
    let ts = quickjs_fixture_value(
        r#"
        import { HStack, Panel, VStack } from "postretro/ui";
        const border = { texture: "ui/frame", slice: [24, 24, 24, 24] as [number, number, number, number], tint: [1, 1, 1, 1] as [number, number, number, number] };
        const scaled = { ...border, scale: 0.5, drawCenter: false };
        JSON.stringify([
            Panel({ fill: [0, 0, 0, 1], border }),
            Panel({ fill: [0, 0, 0, 1], border: scaled }),
            VStack({ border: scaled }, []),
            HStack({ border: scaled }, []),
        ]);
    "#,
    );
    let luau = luau_fixture_value(
        r#"
        local Ui = require("postretro/ui")
        local border = { texture = "ui/frame", slice = { 24, 24, 24, 24 }, tint = { 1, 1, 1, 1 } }
        local scaled = { texture = "ui/frame", slice = { 24, 24, 24, 24 }, tint = { 1, 1, 1, 1 }, scale = 0.5, drawCenter = false }
        local none = { Ui.Spacer({ flexGrow = 1 }) }
        return {
            Ui.Panel({ fill = { 0, 0, 0, 1 }, border = border }),
            Ui.Panel({ fill = { 0, 0, 0, 1 }, border = scaled }),
            Ui.VStack({ border = scaled }, none).border,
            Ui.HStack({ border = scaled }, none).border,
        }
    "#,
    );
    let panels = |value: &serde_json::Value| -> Vec<Widget> {
        value.as_array().unwrap()[..2]
            .iter()
            .map(|panel| serde_json::from_value(panel.clone()).expect("a panel descriptor"))
            .collect()
    };
    assert_eq!(panels(&ts), panels(&luau));
    let Widget::Panel(scaled) = &panels(&ts)[1] else {
        panic!("a panel");
    };
    let scaled = scaled.border.clone().expect("a border");
    assert_eq!((scaled.scale, scaled.draw_center), (Some(0.5), false));
    for stack in [&ts[2]["border"], &ts[3]["border"], &luau[2], &luau[3]] {
        let border: crate::ui::descriptor::Border =
            serde_json::from_value(stack.clone()).expect("a border descriptor");
        assert_eq!(border, scaled);
    }
}

#[test]
fn presentation_templates_refuse_bad_border_numbers_in_both_sdk_runtimes() {
    // Raw stacks: the template validator is the only SDK check they meet.
    let ts = quickjs_fixture_value(
        r#"
        import { definePresentationTemplate } from "postretro/ui";
        const error = (extra: object): string => {
            const border = { texture: "ui/frame", slice: [8, 8, 8, 8], tint: [1, 1, 1, 1], ...extra };
            const root: any = { kind: "vstack", gap: 0, padding: 0, align: "start", border, children: [] };
            try {
                const template = definePresentationTemplate("template", {
                    root,
                    lifetimeMs: 100,
                    motion: { rise: 0, easing: "linear" },
                    fade: { startMs: 0 },
                    spawnScatter: { radius: 0 },
                });
                return `accepted ${(template.root as any).border.scale}`;
            } catch (e) { return (e as Error).message; }
        };
        JSON.stringify([
            error({ scale: 0.5 }),
            error({ slice: [8, -1, 8, 8] }),
            error({ scale: 0 }),
            error({ scale: Infinity }),
        ]);
    "#,
    );
    let luau = luau_fixture_value(
        r#"
        local Ui = require("postretro/ui")
        local function message(extra)
            local border: any = { texture = "ui/frame", slice = { 8, 8, 8, 8 }, tint = { 1, 1, 1, 1 } }
            for key, value in extra do border[key] = value end
            local root: any = { kind = "vstack", gap = 0, padding = 0, align = "start", border = border, children = {} }
            local ok, result = pcall(function()
                return Ui.definePresentationTemplate("template", {
                    root = root,
                    lifetimeMs = 100,
                    motion = { rise = 0, easing = "linear" },
                    fade = { startMs = 0 },
                    spawnScatter = { radius = 0 },
                })
            end)
            return if ok then `accepted {result.root.border.scale}` else tostring(result)
        end
        return {
            message({ scale = 0.5 }),
            message({ slice = { 8, -1, 8, 8 } }),
            message({ scale = 0 }),
            message({ scale = math.huge }),
        }
    "#,
    );
    let expected = [
        "accepted 0.5",
        "border.slice[",
        "border.scale",
        "border.scale",
    ];
    for messages in [&ts, &luau] {
        let messages = messages.as_array().unwrap();
        assert_eq!(messages.len(), expected.len());
        for (message, expected) in messages.iter().zip(expected) {
            let message = message.as_str().unwrap();
            assert!(
                message.contains(expected),
                "{message} should say {expected}"
            );
        }
    }
}

#[test]
fn bad_border_props_throw_naming_the_field_in_both_sdk_runtimes() {
    let ts = quickjs_fixture_value(
        r#"
        import { Panel, VStack } from "postretro/ui";
        const error = (extra: object, stack = false): string => {
            const border: any = { texture: "ui/frame", slice: [8, 8, 8, 8], tint: [1, 1, 1, 1], ...extra };
            try {
                stack ? VStack({ border }, []) : Panel({ fill: [0, 0, 0, 1], border });
                return "accepted";
            } catch (e) { return (e as Error).message; }
        };
        JSON.stringify([false, true].flatMap((stack) => [
            error({ slice: [8, -1, 8, 8] }, stack),
            error({ scale: 0 }, stack),
            error({ scale: "2" }, stack),
            error({ drawCenter: 1 }, stack),
        ]));
    "#,
    );
    let luau = luau_fixture_value(
        r#"
        local Ui = require("postretro/ui")
        local function message(extra, stack)
            local border: any = { texture = "ui/frame", slice = { 8, 8, 8, 8 }, tint = { 1, 1, 1, 1 } }
            for key, value in extra do border[key] = value end
            local ok, err = pcall(function()
                if stack then return Ui.VStack({ border = border }, {}) end
                return Ui.Panel({ fill = { 0, 0, 0, 1 }, border = border })
            end)
            return if ok then "accepted" else tostring(err)
        end
        local out = {}
        for _, stack in { false, true } do
            table.insert(out, message({ slice = { 8, -1, 8, 8 } }, stack))
            table.insert(out, message({ scale = 0 }, stack))
            table.insert(out, message({ scale = "2" }, stack))
            table.insert(out, message({ drawCenter = 1 }, stack))
        end
        return out
    "#,
    );
    let fields = [
        "border.slice",
        "`border.scale` must be greater than zero",
        "`border.scale` must be a finite number",
        "`border.drawCenter` must be a boolean",
    ];
    for messages in [&ts, &luau] {
        let messages = messages.as_array().unwrap();
        assert_eq!(messages.len(), 2 * fields.len());
        for (at, message) in messages.iter().enumerate() {
            let message = message.as_str().unwrap();
            let field = fields[at % fields.len()];
            assert!(message.contains(field), "{message} should name {field}");
        }
    }
}
