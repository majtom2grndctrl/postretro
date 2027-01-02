// The expressions UI widgets carry: checked against the store as a tree loads,
// then evaluated once a frame into the slot snapshot the UI resolves against.
// See: context/lib/ui.md §3

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;

use crate::ctx::ScriptCtx;
use crate::data_descriptors::RegisteredUiTree;
use crate::ir::scope::{BindingScope, ResolvedInput, ResolvedOutput};
use crate::ir::{
    BakedIr, BindError, BoundProgram, CURRENT_IR_VERSION, IrNode, IrType, IrValue, bind, eval_value,
};
use crate::ir_scopes::{StoreHandle, StoreScope};
use crate::slot_table::{SlotType, SlotValue};

use super::descriptor::{AnchoredTree, BarMax, Disabled, Predicate, UiExpression, Widget};

/// The prop an expression stands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExpressionField {
    VisibleWhen,
    Selected,
    Checked,
    Bind,
    Max,
    Disabled,
    ValueText { case: usize, condition: usize },
}

impl fmt::Display for ExpressionField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExpressionField::VisibleWhen => f.write_str("visibleWhen"),
            ExpressionField::Selected => f.write_str("selected"),
            ExpressionField::Checked => f.write_str("checked"),
            ExpressionField::Bind => f.write_str("bind"),
            ExpressionField::Max => f.write_str("max"),
            ExpressionField::Disabled => f.write_str("disabled"),
            ExpressionField::ValueText { case, condition } => {
                write!(f, "valueText[{case}].when[{condition}]")
            }
        }
    }
}

/// Visit the expressions `widget` itself carries, each with the type its prop
/// needs: a condition is a Bool, a value a Number.
fn visit_widget_expressions<'a>(
    widget: &'a Widget,
    visit: &mut impl FnMut(ExpressionField, IrType, &'a UiExpression),
) {
    let condition = |predicate: Option<&'a Predicate>| predicate?.source.expression();
    if let Some(expression) = condition(widget.visible_when()) {
        visit(ExpressionField::VisibleWhen, IrType::Bool, expression);
    }
    match widget {
        Widget::Text(text) => {
            let bind = text.bind.as_ref();
            if let Some(expression) = bind.and_then(|bind| bind.source.expression()) {
                visit(ExpressionField::Bind, IrType::Number, expression);
            }
        }
        Widget::Bar(bar) => {
            if let Some(expression) = bar.bind.source.expression() {
                visit(ExpressionField::Bind, IrType::Number, expression);
            }
            if let BarMax::Expression(expression) = &bar.max {
                visit(ExpressionField::Max, IrType::Number, expression);
            }
        }
        Widget::Button(button) => {
            for (field, predicate) in [
                (ExpressionField::Selected, &button.selected),
                (ExpressionField::Checked, &button.checked),
                (ExpressionField::Bind, &button.bind),
            ] {
                if let Some(expression) = condition(predicate.as_ref()) {
                    visit(field, IrType::Bool, expression);
                }
            }
            for (case, text) in button.value_text.iter().enumerate() {
                for (condition, predicate) in text.when.iter().enumerate() {
                    if let Some(expression) = predicate.source.expression() {
                        let field = ExpressionField::ValueText { case, condition };
                        visit(field, IrType::Bool, expression);
                    }
                }
            }
            if let Disabled::When(expression) = &button.disabled {
                visit(ExpressionField::Disabled, IrType::Bool, expression);
            }
        }
        Widget::Slider(slider) => {
            if let Disabled::When(expression) = &slider.disabled {
                visit(ExpressionField::Disabled, IrType::Bool, expression);
            }
        }
        _ => {}
    }
}

/// Visit every widget of `root` with its path from the tree (`root.children[1]`).
pub(super) fn visit_widgets<'a>(root: &'a Widget, visit: &mut impl FnMut(&str, &'a Widget)) {
    fn walk<'a>(widget: &'a Widget, path: &str, visit: &mut impl FnMut(&str, &'a Widget)) {
        visit(path, widget);
        for (index, child) in widget.children().iter().enumerate() {
            walk(child, &format!("{path}.children[{index}]"), visit);
        }
    }
    walk(root, "root", visit);
}

/// How a load error names a widget: its kind, its id where it has one, and its
/// place in the tree.
pub(super) fn widget_label(path: &str, widget: &Widget) -> String {
    match widget.id() {
        Some(id) => format!("{} `{id}` ({path})", widget.kind()),
        None => format!("{} at {path}", widget.kind()),
    }
}

/// Drop each tree with an expression that cannot be read, logging one error per
/// tree that names every widget at fault. Unlike a plain bind, which reads absent
/// under a warning, such a prop has no value to show.
pub fn retain_trees_with_bound_expressions(
    trees: Vec<RegisteredUiTree>,
    ctx: &ScriptCtx,
) -> Vec<RegisteredUiTree> {
    trees
        .into_iter()
        .filter(|registered| {
            let faults = expression_faults(&registered.tree, ctx);
            if !faults.is_empty() {
                log::error!(
                    "[UI] tree `{}` not loaded: {}",
                    registered.name,
                    faults.join("; ")
                );
            }
            faults.is_empty()
        })
        .collect()
}

fn expression_faults(tree: &AnchoredTree, ctx: &ScriptCtx) -> Vec<String> {
    let scope = UiExpressionScope::new(ctx.clone());
    let mut faults = Vec::new();
    visit_widgets(&tree.root, &mut |path, widget| {
        visit_widget_expressions(widget, &mut |field, wanted, expression| {
            if let Err(reason) = bind_expression(expression.node(), wanted, &scope) {
                faults.push(format!("{}.{field}: {reason}", widget_label(path, widget)));
            }
        });
    });
    faults
}

fn bind_expression(
    node: &IrNode,
    wanted: IrType,
    scope: &UiExpressionScope,
) -> Result<BoundExpression, String> {
    let baked = BakedIr {
        version: CURRENT_IR_VERSION,
        output: None,
        root: node.clone(),
    };
    scope.recording.borrow_mut().clear();
    let program = bind(&baked, scope).map_err(|error| match error {
        BindError::UnknownInput { name } => scope.unreadable_reason(&name),
        other => other.to_string(),
    })?;
    if program.root_type != wanted {
        return Err(format!(
            "needs a {} expression, but this one is a {}",
            type_name(wanted),
            type_name(program.root_type)
        ));
    }
    Ok(BoundExpression {
        program,
        inputs: scope.recording.take(),
    })
}

fn type_name(ir_type: IrType) -> &'static str {
    match ir_type {
        IrType::Number => "Number",
        IrType::Bool => "Bool",
    }
}

/// Reads the slot snapshot the UI draws from, so an expression and a plain bind
/// on one frame agree: a per-player slot, a mod's per-owner one included, holds
/// this machine's own player's value there. A snapshot without a value is told
/// apart from zero, where a crossing's [`StoreScope`] reads 0.
struct UiExpressionScope {
    store: StoreScope,
    ctx: ScriptCtx,
    inputs: RefCell<Vec<StoreHandle>>,
    /// The inputs of the expression being bound.
    recording: RefCell<Vec<usize>>,
    /// This frame's value of each input; `None` while the slot holds none.
    values: RefCell<Vec<Option<IrValue>>>,
}

impl UiExpressionScope {
    fn new(ctx: ScriptCtx) -> Self {
        Self {
            store: StoreScope::script(ctx.clone()),
            ctx,
            inputs: RefCell::default(),
            recording: RefCell::default(),
            values: RefCell::default(),
        }
    }

    fn sample(&self, slots: &HashMap<String, SlotValue>) {
        let mut values = self.values.borrow_mut();
        values.clear();
        values.extend(self.inputs.borrow().iter().map(|input| input.sample(slots)));
    }

    fn has_every_value(&self, inputs: &[usize]) -> bool {
        let values = self.values.borrow();
        inputs
            .iter()
            .all(|index| values.get(*index).is_some_and(Option::is_some))
    }

    fn unreadable_reason(&self, name: &str) -> String {
        let table = self.ctx.slot_table.borrow();
        let kind = table.get(name).map(|record| match record.schema.slot_type {
            SlotType::String => "String",
            SlotType::Enum { .. } => "Enum",
            SlotType::Array => "Array",
            SlotType::Number => "Number",
            SlotType::Boolean => "Boolean",
        });
        match kind {
            Some(kind @ ("String" | "Enum" | "Array")) => format!(
                "slot `{name}` is a {kind} slot; an expression reads Number and Boolean slots"
            ),
            // The slot exists and has a readable type, so what failed is the
            // owner it was addressed to.
            Some(_) => format!(
                "slot `{name}` is read for a named player; a widget reads only its own player's"
            ),
            None => format!("unknown slot `{name}`"),
        }
    }
}

impl BindingScope for UiExpressionScope {
    type InputHandle = usize;
    type OutputHandle = ();

    fn resolve_input(&self, name: &str) -> Option<ResolvedInput<usize>> {
        let resolved = self
            .store
            .resolve_input(name)
            .or_else(|| self.store.resolve_owner_input(name))?;
        let mut inputs = self.inputs.borrow_mut();
        let known = inputs.iter().position(|input| input.name() == name);
        let index = known.unwrap_or_else(|| {
            inputs.push(resolved.handle);
            inputs.len() - 1
        });
        self.recording.borrow_mut().push(index);
        Some(ResolvedInput {
            handle: index,
            ir_type: resolved.ir_type,
        })
    }

    fn resolve_output(&self, _name: &str) -> Option<ResolvedOutput<()>> {
        None
    }

    fn read(&self, handle: &usize) -> IrValue {
        // Only an expression whose inputs all hold a value is evaluated.
        let fallback = || self.inputs.borrow()[*handle].ir_type().zero();
        let value = self.values.borrow().get(*handle).copied().flatten();
        value.unwrap_or_else(fallback)
    }

    fn write(&mut self, _handle: &(), _value: IrValue) {}
}

struct BoundExpression {
    program: BoundProgram<UiExpressionScope>,
    inputs: Vec<usize>,
}

/// Evaluates the frame's widget expressions beside the slot snapshot.
pub struct UiExpressionEvaluator {
    scope: UiExpressionScope,
    /// By result key. One that does not bind is never kept, so a slot that
    /// appears later, as an `occupancy` family's does, is picked up.
    bound: HashMap<String, BoundExpression>,
}

impl UiExpressionEvaluator {
    pub fn new(ctx: ScriptCtx) -> Self {
        Self {
            scope: UiExpressionScope::new(ctx),
            bound: HashMap::new(),
        }
    }

    /// Forget every bound program: a reload may have changed a slot's type.
    pub fn forget_bindings(&mut self) {
        self.bound.clear();
        self.scope.inputs.borrow_mut().clear();
    }

    /// Write each expression's value into `slots` under its
    /// [`UiExpression::result_key`]. One that reads a slot with no value yet
    /// leaves no entry, so a condition reads false and a value shows as an unset
    /// bind does.
    pub fn evaluate<'a>(
        &mut self,
        trees: impl IntoIterator<Item = &'a AnchoredTree>,
        slots: &mut HashMap<String, SlotValue>,
    ) {
        let mut expressions = Vec::new();
        for tree in trees {
            collect_expressions(&tree.root, &mut expressions);
        }
        if expressions.is_empty() {
            return;
        }
        for (wanted, expression) in &expressions {
            if !self.bound.contains_key(expression.result_key())
                && let Ok(bound) = bind_expression(expression.node(), *wanted, &self.scope)
            {
                self.bound
                    .insert(expression.result_key().to_string(), bound);
            }
        }
        self.scope.sample(slots);
        for (_, expression) in expressions {
            let key = expression.result_key();
            if slots.contains_key(key) {
                continue;
            }
            let Some(bound) = self.bound.get(key) else {
                continue;
            };
            if !self.scope.has_every_value(&bound.inputs) {
                continue;
            }
            let value = match eval_value(&bound.program, &self.scope) {
                IrValue::Number(value) => SlotValue::Number(value),
                IrValue::Bool(value) => SlotValue::Boolean(value),
            };
            slots.insert(key.to_string(), value);
        }
    }
}

fn collect_expressions<'a>(widget: &'a Widget, out: &mut Vec<(IrType, &'a UiExpression)>) {
    visit_widget_expressions(widget, &mut |_, wanted, expression| {
        out.push((wanted, expression));
    });
    for child in widget.children() {
        collect_expressions(child, out);
    }
}
