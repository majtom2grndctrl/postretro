// Behavior IR substrate: the typed, serializable command-buffer node tree,
// its value model, and the `BakedIr` wire envelope.
// See: context/lib/scripting.md §11 (Typed Command Buffer / IR substrate)

// Authored behavior that depends on live state crosses the FFI as this IR tree.
// The VM drops; a Rust total evaluator binds named leaves to live state (the
// `BindingScope` seam in `scope`) and evaluates each tick. This module owns the
// node model + value type + envelope; `scope` owns the binding seam; `bind`
// owns the once-per-program type-check + name-resolution pass.

pub mod bind;
pub mod eval;
pub mod load;
pub mod scope;
#[cfg(test)]
pub mod test_scope;

use serde::{Deserialize, Serialize};

// The substrate's public surface. This plan ships the IR substrate with no
// behavior adopting it yet (the first adopter is plan 3, movement), so these
// re-exports have no in-crate consumer outside tests — `allow(unused_imports)`
// holds the API stable until an adopter lands rather than deleting it now.
#[allow(unused_imports)]
pub use bind::{BindError, BoundNode, BoundProgram, bind, bind_value};
#[allow(unused_imports)]
pub use eval::{IrEvalError, eval_and_write, eval_value, eval_value_checked};
#[allow(unused_imports)]
pub use load::load_baked_ir;
#[allow(unused_imports)]
pub use scope::{BindingScope, ENTITY_STATE_INPUT_PREFIX, ResolvedInput, ResolvedOutput};

/// Current IR wire-format version. Stamped into every [`BakedIr`] envelope.
///
/// The load-time version *check* (reject/ignore unsupported versions with a
/// warning, the adopter falls back to native behavior) lives in
/// `load::load_baked_ir`; this constant is the seam it validates against.
/// Bumping it requires a defined migration path, shared with the state-store
/// persist format (`state_persistence`).
pub const CURRENT_IR_VERSION: u32 = 1;

/// The two value types the evaluator computes over. Every node has a static
/// result type drawn from this set; `bind` type-checks against it once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrType {
    Number,
    Bool,
}

/// A runtime IR value. Two value types only: `number` (`f32`) and `boolean`.
///
/// `#[serde(untagged)]` makes this emit a *bare* JSON scalar — a number or a
/// bool, never an object. `Const { value }` therefore serializes as
/// `{ "op": "const", "value": 3.5 }` / `{ "op": "const", "value": true }`.
///
/// Under `untagged`, serde_json treats `Bool` and `Number` as disjoint: JSON
/// `true`/`false` never match the `Number` variant, and a bare numeric literal
/// never matches `Bool`, so variant ordering is not load-bearing here.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum IrValue {
    Bool(bool),
    Number(f32),
}

impl IrType {
    /// The type-correct zero for this type: `0.0` for a number, `false` for a
    /// boolean. Scopes fill value-less slots with it so `read` stays total
    /// (the eval contract) before any live refresh has run.
    pub fn zero(self) -> IrValue {
        match self {
            IrType::Number => IrValue::Number(0.0),
            IrType::Bool => IrValue::Bool(false),
        }
    }
}

impl IrValue {
    pub fn ir_type(self) -> IrType {
        match self {
            IrValue::Number(_) => IrType::Number,
            IrValue::Bool(_) => IrType::Bool,
        }
    }
}

/// A node in the authored behavior IR tree.
///
/// Closed vocabulary (cf. scripting.md §11): expressiveness comes from
/// composition, not from shipping code the engine runs. Every node is pure,
/// total, and bounded — no wall-clock, no RNG, no loops, no per-eval heap
/// allocation.
///
/// **Wire format (pinned — Task 3 byte-matches this):** internally-tagged on
/// `op` with snake_case tags, struct variants only. Internally-tagged serde
/// cannot represent a newtype variant carrying a primitive, so `Const` is a
/// struct variant carrying an untagged [`IrValue`] that emits a bare scalar.
///
/// | op | fields | result type |
/// |----|--------|-------------|
/// | `const` | `value` | the literal's type |
/// | `input` | `name`, optional `owner` | the bound source's projected type |
/// | `add`/`sub`/`mul`/`div` | `a`,`b`: number | number |
/// | `clamp` | `x`,`lo`,`hi`: number | number |
/// | `lerp` | `a`,`b`,`t`: number | number |
/// | `lt`/`le`/`gt`/`ge` | `a`,`b`: number | boolean |
/// | `eq`/`ne` | `a`,`b`: same T | boolean |
/// | `and`/`or` | `a`,`b`: boolean | boolean |
/// | `not` | `x`: boolean | boolean |
/// | `select` | `cond`: boolean; `a`,`b`: same T | T |
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum IrNode {
    Const {
        value: IrValue,
    },
    Input {
        name: String,
        /// An optional opaque owner token for an owner-addressed store read.
        ///
        /// Omission is deliberate: plain input leaves must retain their shipped
        /// wire form. The binding scope decides whether a supplied token has
        /// meaning in its current dispatch context.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
    },

    Add {
        a: Box<IrNode>,
        b: Box<IrNode>,
    },
    Sub {
        a: Box<IrNode>,
        b: Box<IrNode>,
    },
    Mul {
        a: Box<IrNode>,
        b: Box<IrNode>,
    },
    Div {
        a: Box<IrNode>,
        b: Box<IrNode>,
    },

    Clamp {
        x: Box<IrNode>,
        lo: Box<IrNode>,
        hi: Box<IrNode>,
    },
    Lerp {
        a: Box<IrNode>,
        b: Box<IrNode>,
        t: Box<IrNode>,
    },

    Lt {
        a: Box<IrNode>,
        b: Box<IrNode>,
    },
    Le {
        a: Box<IrNode>,
        b: Box<IrNode>,
    },
    Gt {
        a: Box<IrNode>,
        b: Box<IrNode>,
    },
    Ge {
        a: Box<IrNode>,
        b: Box<IrNode>,
    },

    Eq {
        a: Box<IrNode>,
        b: Box<IrNode>,
    },
    Ne {
        a: Box<IrNode>,
        b: Box<IrNode>,
    },
    And {
        a: Box<IrNode>,
        b: Box<IrNode>,
    },
    Or {
        a: Box<IrNode>,
        b: Box<IrNode>,
    },
    Not {
        x: Box<IrNode>,
    },

    Select {
        cond: Box<IrNode>,
        a: Box<IrNode>,
        b: Box<IrNode>,
    },
}

impl IrNode {
    /// Visit every input leaf `(name, owner)` in this tree, depth first. The
    /// exhaustive walk is intentionally colocated with the closed IR
    /// vocabulary: adding an opcode must update this match instead of
    /// silently omitting its inputs.
    pub fn for_each_input<'a>(&'a self, visit: &mut impl FnMut(&'a str, Option<&'a str>)) {
        match self {
            IrNode::Const { .. } => {}
            IrNode::Input { name, owner } => visit(name, owner.as_deref()),
            IrNode::Add { a, b }
            | IrNode::Sub { a, b }
            | IrNode::Mul { a, b }
            | IrNode::Div { a, b }
            | IrNode::Lt { a, b }
            | IrNode::Le { a, b }
            | IrNode::Gt { a, b }
            | IrNode::Ge { a, b }
            | IrNode::Eq { a, b }
            | IrNode::Ne { a, b }
            | IrNode::And { a, b }
            | IrNode::Or { a, b } => {
                a.for_each_input(visit);
                b.for_each_input(visit);
            }
            IrNode::Not { x } => x.for_each_input(visit),
            IrNode::Clamp { x, lo, hi } => {
                x.for_each_input(visit);
                lo.for_each_input(visit);
                hi.for_each_input(visit);
            }
            IrNode::Lerp { a, b, t } => {
                a.for_each_input(visit);
                b.for_each_input(visit);
                t.for_each_input(visit);
            }
            IrNode::Select { cond, a, b } => {
                cond.for_each_input(visit);
                a.for_each_input(visit);
                b.for_each_input(visit);
            }
        }
    }

    /// Collect the distinct ephemeral dispatch inputs referenced by this tree,
    /// preserving their first-seen order.
    pub fn dispatch_input_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        self.for_each_input(&mut |name, owner| {
            for input in std::iter::once(name).chain(owner) {
                if input.starts_with('@') && !names.iter().any(|known| known == input) {
                    names.push(input.to_string());
                }
            }
        });
        names
    }

    /// The distinct store slots this tree reads, in first-seen order: every
    /// input leaf that is not a dispatch input.
    pub fn slot_read_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        self.for_each_input(&mut |name, _| {
            if !name.starts_with('@') && !names.iter().any(|known| known == name) {
                names.push(name.to_string());
            }
        });
        names
    }
}

/// The IR wire envelope. Carries a version stamp, an optional named output, and
/// the program root.
///
/// `output` absent ⇒ a read-only (value-producing) buffer: bind resolves no
/// write handle and the adopter reads the root's value. `output` present ⇒ the
/// root's result type must match the output slot's projected type, and bind
/// resolves a write handle (subject to the scope granting one).
///
/// Wire shape: `{ "version": 1, "output"?: "player.shield", "root": <node> }`.
/// `output` is omitted from the wire form when `None`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BakedIr {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    pub root: IrNode,
}

#[cfg(test)]
mod wire_format_tests {
    use super::*;

    /// Round-trips a node through its JSON form and asserts both directions:
    /// the JSON deserializes to the expected node, and the node re-serializes
    /// to byte-identical JSON. `expected_json` must already be in serde_json's
    /// canonical compact form so the equality check is meaningful.
    fn assert_round_trip(node: &IrNode, expected_json: &str) {
        let serialized = serde_json::to_string(node).expect("node should serialize");
        assert_eq!(
            serialized, expected_json,
            "serialized form must pin exactly"
        );

        let deserialized: IrNode =
            serde_json::from_str(expected_json).expect("json should deserialize");
        assert_eq!(&deserialized, node, "deserialized node must match original");

        // Re-serialize the deserialized node to prove the round-trip is stable.
        let reserialized = serde_json::to_string(&deserialized).expect("re-serialize");
        assert_eq!(reserialized, expected_json);
    }

    #[test]
    fn const_number_emits_bare_scalar_value() {
        assert_round_trip(
            &IrNode::Const {
                value: IrValue::Number(3.5),
            },
            r#"{"op":"const","value":3.5}"#,
        );
    }

    #[test]
    fn const_bool_emits_bare_scalar_value() {
        assert_round_trip(
            &IrNode::Const {
                value: IrValue::Bool(true),
            },
            r#"{"op":"const","value":true}"#,
        );
    }

    #[test]
    fn input_carries_name() {
        assert_round_trip(
            &IrNode::Input {
                name: "speed".to_string(),
                owner: None,
            },
            r#"{"op":"input","name":"speed"}"#,
        );
    }

    #[test]
    fn dispatch_input_walk_is_exhaustive_nested_and_unique() {
        let node = IrNode::Select {
            cond: Box::new(IrNode::Input {
                name: "@rising".to_string(),
                owner: None,
            }),
            a: Box::new(IrNode::Add {
                a: Box::new(IrNode::Input {
                    name: "ambient.slot".to_string(),
                    owner: None,
                }),
                b: Box::new(IrNode::Input {
                    name: "@dt".to_string(),
                    owner: None,
                }),
            }),
            b: Box::new(IrNode::Input {
                name: "@rising".to_string(),
                owner: None,
            }),
        };

        assert_eq!(node.dispatch_input_names(), vec!["@rising", "@dt"]);
    }

    #[test]
    fn input_owner_is_optional_and_plain_wire_form_stays_byte_identical() {
        let legacy = r#"{"op":"input","name":"progression.xp"}"#;
        let parsed: IrNode = serde_json::from_str(legacy).expect("legacy leaf parses");
        assert_eq!(
            parsed,
            IrNode::Input {
                name: "progression.xp".to_string(),
                owner: None,
            }
        );
        assert_eq!(
            serde_json::to_string(&parsed).expect("legacy leaf reserializes"),
            legacy,
            "an unowned read retains its shipped wire bytes"
        );

        assert_round_trip(
            &IrNode::Input {
                name: "progression.xp".to_string(),
                owner: Some("@impact.source".to_string()),
            },
            r#"{"op":"input","name":"progression.xp","owner":"@impact.source"}"#,
        );
    }

    #[test]
    fn arithmetic_ops_round_trip_with_struct_variants() {
        let leaf = |v: f32| {
            Box::new(IrNode::Const {
                value: IrValue::Number(v),
            })
        };
        assert_round_trip(
            &IrNode::Add {
                a: leaf(1.0),
                b: leaf(2.0),
            },
            r#"{"op":"add","a":{"op":"const","value":1.0},"b":{"op":"const","value":2.0}}"#,
        );
        assert_round_trip(
            &IrNode::Sub {
                a: leaf(1.0),
                b: leaf(2.0),
            },
            r#"{"op":"sub","a":{"op":"const","value":1.0},"b":{"op":"const","value":2.0}}"#,
        );
        assert_round_trip(
            &IrNode::Mul {
                a: leaf(1.0),
                b: leaf(2.0),
            },
            r#"{"op":"mul","a":{"op":"const","value":1.0},"b":{"op":"const","value":2.0}}"#,
        );
        assert_round_trip(
            &IrNode::Div {
                a: leaf(1.0),
                b: leaf(2.0),
            },
            r#"{"op":"div","a":{"op":"const","value":1.0},"b":{"op":"const","value":2.0}}"#,
        );
    }

    #[test]
    fn comparison_ops_round_trip() {
        let leaf = |v: f32| {
            Box::new(IrNode::Const {
                value: IrValue::Number(v),
            })
        };
        for (node, json) in [
            (
                IrNode::Lt {
                    a: leaf(1.0),
                    b: leaf(2.0),
                },
                r#"{"op":"lt","a":{"op":"const","value":1.0},"b":{"op":"const","value":2.0}}"#,
            ),
            (
                IrNode::Le {
                    a: leaf(1.0),
                    b: leaf(2.0),
                },
                r#"{"op":"le","a":{"op":"const","value":1.0},"b":{"op":"const","value":2.0}}"#,
            ),
            (
                IrNode::Gt {
                    a: leaf(1.0),
                    b: leaf(2.0),
                },
                r#"{"op":"gt","a":{"op":"const","value":1.0},"b":{"op":"const","value":2.0}}"#,
            ),
            (
                IrNode::Ge {
                    a: leaf(1.0),
                    b: leaf(2.0),
                },
                r#"{"op":"ge","a":{"op":"const","value":1.0},"b":{"op":"const","value":2.0}}"#,
            ),
            (
                IrNode::Eq {
                    a: leaf(1.0),
                    b: leaf(2.0),
                },
                r#"{"op":"eq","a":{"op":"const","value":1.0},"b":{"op":"const","value":2.0}}"#,
            ),
            (
                IrNode::Ne {
                    a: leaf(1.0),
                    b: leaf(2.0),
                },
                r#"{"op":"ne","a":{"op":"const","value":1.0},"b":{"op":"const","value":2.0}}"#,
            ),
        ] {
            assert_round_trip(&node, json);
        }
    }

    #[test]
    fn ternary_ops_round_trip() {
        let num = |v: f32| {
            Box::new(IrNode::Const {
                value: IrValue::Number(v),
            })
        };
        assert_round_trip(
            &IrNode::Clamp {
                x: num(5.0),
                lo: num(0.0),
                hi: num(1.0),
            },
            r#"{"op":"clamp","x":{"op":"const","value":5.0},"lo":{"op":"const","value":0.0},"hi":{"op":"const","value":1.0}}"#,
        );
        assert_round_trip(
            &IrNode::Lerp {
                a: num(0.0),
                b: num(10.0),
                t: num(0.5),
            },
            r#"{"op":"lerp","a":{"op":"const","value":0.0},"b":{"op":"const","value":10.0},"t":{"op":"const","value":0.5}}"#,
        );
        assert_round_trip(
            &IrNode::Select {
                cond: Box::new(IrNode::Const {
                    value: IrValue::Bool(true),
                }),
                a: num(1.0),
                b: num(2.0),
            },
            r#"{"op":"select","cond":{"op":"const","value":true},"a":{"op":"const","value":1.0},"b":{"op":"const","value":2.0}}"#,
        );
    }

    #[test]
    fn not_round_trips_in_its_canonical_unary_shape() {
        assert_round_trip(
            &IrNode::Not {
                x: Box::new(IrNode::Const {
                    value: IrValue::Bool(false),
                }),
            },
            r#"{"op":"not","x":{"op":"const","value":false}}"#,
        );
    }

    #[test]
    fn boolean_ops_round_trip_in_their_canonical_shapes() {
        let boolean = |value| {
            Box::new(IrNode::Const {
                value: IrValue::Bool(value),
            })
        };
        for (node, json) in [
            (
                IrNode::And {
                    a: boolean(true),
                    b: boolean(false),
                },
                r#"{"op":"and","a":{"op":"const","value":true},"b":{"op":"const","value":false}}"#,
            ),
            (
                IrNode::Or {
                    a: boolean(false),
                    b: boolean(true),
                },
                r#"{"op":"or","a":{"op":"const","value":false},"b":{"op":"const","value":true}}"#,
            ),
        ] {
            assert_round_trip(&node, json);
        }
    }

    #[test]
    fn baked_ir_envelope_omits_absent_output() {
        let envelope = BakedIr {
            version: CURRENT_IR_VERSION,
            output: None,
            root: IrNode::Const {
                value: IrValue::Number(1.0),
            },
        };
        let json = serde_json::to_string(&envelope).expect("serialize envelope");
        assert_eq!(
            json, r#"{"version":1,"root":{"op":"const","value":1.0}}"#,
            "absent output must be omitted from the wire form"
        );

        let back: BakedIr = serde_json::from_str(&json).expect("deserialize envelope");
        assert_eq!(back, envelope);
    }

    #[test]
    fn baked_ir_envelope_carries_present_output() {
        let envelope = BakedIr {
            version: CURRENT_IR_VERSION,
            output: Some("player.shield".to_string()),
            root: IrNode::Input {
                name: "speed".to_string(),
                owner: None,
            },
        };
        let json = serde_json::to_string(&envelope).expect("serialize envelope");
        assert_eq!(
            json,
            r#"{"version":1,"output":"player.shield","root":{"op":"input","name":"speed"}}"#,
        );

        let back: BakedIr = serde_json::from_str(&json).expect("deserialize envelope");
        assert_eq!(back, envelope);
    }
}
