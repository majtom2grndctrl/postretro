// CPU interpreter for the pure scalar helpers in fog_volume.wgsl. Evaluates a
// helper from the shader source itself, through naga's IR, so the tests that
// call it fail when the shader's arithmetic changes. Arithmetic is exact IEEE
// f32, as Rust computes it.

use super::FOG_SHADER_SOURCE;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Value {
    F32(f32),
    U32(u32),
    Bool(bool),
    Struct(Vec<Value>),
}

impl Value {
    pub(super) fn f32(&self) -> f32 {
        match self {
            Value::F32(value) => *value,
            other => panic!("expected f32, got {other:?}"),
        }
    }

    pub(super) fn bool(&self) -> bool {
        match self {
            Value::Bool(value) => *value,
            other => panic!("expected bool, got {other:?}"),
        }
    }
}

fn fog_module() -> &'static naga::Module {
    static MODULE: std::sync::OnceLock<naga::Module> = std::sync::OnceLock::new();
    MODULE.get_or_init(|| {
        naga::front::wgsl::parse_str(FOG_SHADER_SOURCE).expect("fog shader must parse")
    })
}

fn literal(literal: naga::Literal) -> Value {
    match literal {
        naga::Literal::F32(value) => Value::F32(value),
        naga::Literal::U32(value) => Value::U32(value),
        naga::Literal::Bool(value) => Value::Bool(value),
        other => panic!("unsupported literal {other:?}"),
    }
}

pub(super) fn global_constant(name: &str) -> f32 {
    let module = fog_module();
    let (_, constant) = module
        .constants
        .iter()
        .find(|(_, constant)| constant.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("fog shader must declare `{name}`"));
    match module.global_expressions[constant.init] {
        naga::Expression::Literal(naga::Literal::F32(value)) => value,
        naga::Expression::Literal(naga::Literal::U32(value)) => value as f32,
        ref other => panic!("`{name}` must be a numeric literal, got {other:?}"),
    }
}

/// One call of a shader function. Supports exactly the pure scalar subset
/// the lattice helpers are written in and panics on anything else, so a
/// helper that grows a `var`, branch or loop fails here by name.
struct Call<'a> {
    function: &'a naga::Function,
    arguments: Vec<Value>,
    call_results: std::collections::HashMap<naga::Handle<naga::Expression>, Value>,
}

impl Call<'_> {
    fn eval(&self, handle: naga::Handle<naga::Expression>) -> Value {
        use naga::{BinaryOperator as Op, Expression as E, MathFunction as M};
        let module = fog_module();
        match self.function.expressions[handle] {
            E::Literal(value) => literal(value),
            E::Constant(constant) => {
                match module.global_expressions[module.constants[constant].init] {
                    E::Literal(value) => literal(value),
                    ref other => panic!("unsupported constant initialiser {other:?}"),
                }
            }
            E::FunctionArgument(index) => self.arguments[index as usize].clone(),
            E::CallResult(_) => self.call_results[&handle].clone(),
            E::Compose { ref components, .. } => {
                Value::Struct(components.iter().map(|&c| self.eval(c)).collect())
            }
            E::AccessIndex { base, index } => match self.eval(base) {
                Value::Struct(members) => members[index as usize].clone(),
                other => panic!("member access on {other:?}"),
            },
            E::As {
                expr,
                kind: naga::ScalarKind::Float,
                convert: Some(4),
            } => match self.eval(expr) {
                Value::U32(value) => Value::F32(value as f32),
                Value::F32(value) => Value::F32(value),
                other => panic!("unsupported f32 conversion from {other:?}"),
            },
            E::Select {
                condition,
                accept,
                reject,
            } => {
                if self.eval(condition).bool() {
                    self.eval(accept)
                } else {
                    self.eval(reject)
                }
            }
            E::Binary { op, left, right } => {
                let (l, r) = (self.eval(left).f32(), self.eval(right).f32());
                match op {
                    Op::Add => Value::F32(l + r),
                    Op::Subtract => Value::F32(l - r),
                    Op::Multiply => Value::F32(l * r),
                    Op::Divide => Value::F32(l / r),
                    Op::Less => Value::Bool(l < r),
                    Op::LessEqual => Value::Bool(l <= r),
                    Op::Greater => Value::Bool(l > r),
                    Op::GreaterEqual => Value::Bool(l >= r),
                    other => panic!("unsupported binary operator {other:?}"),
                }
            }
            E::Math {
                fun,
                arg,
                arg1,
                arg2,
                ..
            } => {
                let a = self.eval(arg).f32();
                let b = arg1.map(|h| self.eval(h).f32());
                let c = arg2.map(|h| self.eval(h).f32());
                Value::F32(match (fun, b, c) {
                    (M::Floor, None, None) => a.floor(),
                    (M::Ceil, None, None) => a.ceil(),
                    (M::Saturate, None, None) => a.clamp(0.0, 1.0),
                    (M::Min, Some(b), None) => a.min(b),
                    (M::Max, Some(b), None) => a.max(b),
                    // WGSL clamp is min(max(e, low), high).
                    (M::Clamp, Some(low), Some(high)) => a.max(low).min(high),
                    other => panic!("unsupported math call {other:?}"),
                })
            }
            ref other => panic!("unsupported expression {other:?}"),
        }
    }
}

fn call_handle(function: naga::Handle<naga::Function>, arguments: Vec<Value>) -> Value {
    let function = &fog_module().functions[function];
    let mut call = Call {
        function,
        arguments,
        call_results: std::collections::HashMap::new(),
    };
    for statement in function.body.iter() {
        match *statement {
            // Every supported expression is pure, so evaluation is lazy.
            naga::Statement::Emit(_) => {}
            naga::Statement::Call {
                function: callee,
                ref arguments,
                result,
            } => {
                let arguments = arguments.iter().map(|&a| call.eval(a)).collect();
                let value = call_handle(callee, arguments);
                call.call_results
                    .insert(result.expect("helper calls return a value"), value);
            }
            naga::Statement::Return { value } => {
                return call.eval(value.expect("helpers return a value"));
            }
            ref other => panic!(
                "`{}` uses an unsupported statement: {other:?}",
                function.name.as_deref().unwrap_or("?"),
            ),
        }
    }
    panic!("shader helper ended without returning");
}

pub(super) fn call_shader(name: &str, arguments: Vec<Value>) -> Value {
    let (handle, _) = fog_module()
        .functions
        .iter()
        .find(|(_, function)| function.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("fog shader must define `{name}`"));
    call_handle(handle, arguments)
}

pub(super) fn floats(values: &[f32]) -> Vec<Value> {
    values.iter().copied().map(Value::F32).collect()
}
